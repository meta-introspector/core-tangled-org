package deliberi

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	deldb "tangled.org/core/deliberi/db"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/jetstream"
	"tangled.org/core/sets"
)

// the part of the mirror client the sync reads through
type spaceMirror interface {
	KnotOf(ctx context.Context, repo syntax.DID) (syntax.DID, error)
	Tip(ctx context.Context, knot, repo syntax.DID) (string, error)
	Collections(ctx context.Context, knot, repo syntax.DID) ([]string, error)
	Records(ctx context.Context, knot, repo syntax.DID, collection, cursor string) (recordsPage, error)
	Record(ctx context.Context, knot, repo syntax.DID, collection, rkey string) (mirrorRecord, error)
	Ops(ctx context.Context, knot, repo syntax.DID, since, cursor string) (*org_tangled.SpaceListRepoOps_Output, error)
	PrivateRepos(ctx context.Context, cursor string) (*org_tangled.TempRepoListPrivateRepos_Output, error)
}

// where the owner's declaration of a repo lives
type declarations interface {
	Declaration(ctx context.Context, owner syntax.DID, slug string) (syntax.DID, error)
}

// keeps deliberi's copy of the private repos the mirror holds, and feeds their writes to the ingester
type privateSync struct {
	ing    *Ingester
	mirror spaceMirror
	pocket declarations
	logger *slog.Logger
	now    func() time.Time

	notices <-chan delxrpc.SpaceNotice
	// spaces to fill, and the ones that failed to be tried again on the tick
	dirty, failed sets.Set[syntax.DID]

	mu sync.Mutex
	// lookups of a declaration that wasn't there, to back off from it
	missed map[claimKey]int
}

// a rename is a new lookup, so it backs off from a minute
type claimKey struct {
	space       syntax.DID
	owner, slug string
}

func newPrivateSync(ing *Ingester, mirror spaceMirror, pocket declarations) *privateSync {
	return &privateSync{
		ing: ing, mirror: mirror, pocket: pocket, logger: ing.logger, now: time.Now,
		dirty: sets.New[syntax.DID](), failed: sets.New[syntax.DID](), missed: map[claimKey]int{},
	}
}

const tickEvery = time.Minute

func (s *privateSync) Run(ctx context.Context) {
	s.recall(ctx, true)
	ticker := time.NewTicker(tickEvery)
	defer ticker.Stop()
	for {
		s.work(ctx)
		select {
		case n := <-s.notices:
			s.handle(n)
		case <-ticker.C:
			s.tick(ctx)
		case <-ctx.Done():
			return
		}
	}
}

// the mirror's notices only name spaces, and a write that is missed heals at the next one
func (s *privateSync) handle(n delxrpc.SpaceNotice) {
	for _, space := range n.Spaces {
		var err error
		switch n.Kind {
		case delxrpc.SpaceChanged:
			s.dirty.Insert(space)
		case delxrpc.SpaceLapsed:
			s.dirty.Remove(space)
			err = s.lapse(space)
		case delxrpc.SpaceDeleted:
			s.dirty.Remove(space)
			err = s.wipe(space)
		}
		if err != nil {
			s.logger.Warn("handling a notice about a private repo", "err", err, "repoDid", space)
		}
	}
}

// each dirty space is filled once, and one that fails waits for the tick
func (s *privateSync) work(ctx context.Context) {
	todo := slices.Collect(s.dirty.All())
	s.dirty.Clear()
	for _, space := range todo {
		if ctx.Err() != nil {
			return
		}
		if err := s.fill(ctx, space); err != nil {
			s.logger.Warn("filling a private repo", "err", err, "repoDid", space)
			s.failed.Insert(space)
		}
	}
}

func (s *privateSync) tick(ctx context.Context) {
	s.recall(ctx, false)
	s.checkClaims(ctx)
	for space := range s.failed.All() {
		s.dirty.Insert(space)
	}
	s.failed.Clear()
}

// reads what the mirror holds. a repo it doesn't hold any more is dropped, and markDirty says
// whether the others are filled now, as they are at boot
func (s *privateSync) recall(ctx context.Context, markDirty bool) {
	held := sets.New[syntax.DID]()
	for cursor := ""; ; {
		page, err := s.mirror.PrivateRepos(ctx, cursor)
		if err != nil {
			// a part of the list would drop the rest of the repos
			s.logger.Warn("listing the mirror's private repos", "err", err)
			return
		}
		for _, view := range page.Spaces {
			did, err := syntax.ParseDID(view.Uri)
			if err == nil && !s.expired(view) {
				held.Insert(did)
			}
		}
		if page.Cursor == nil || *page.Cursor == "" {
			break
		}
		cursor = *page.Cursor
	}

	known, err := deldb.ListHeld(s.ing.db)
	if err != nil {
		s.logger.Warn("listing the held private repos", "err", err)
		return
	}
	for _, space := range known {
		did, err := syntax.ParseDID(space)
		if err == nil && !held.Contains(did) {
			s.drop(ctx, did)
		}
	}
	if markDirty {
		for space := range held.All() {
			s.dirty.Insert(space)
		}
	}
}

// an expiry that can't be read doesn't lapse anything
func (s *privateSync) expired(view *org_tangled.SpaceListSpaces_SpaceView) bool {
	if view.ExpiresAt == nil {
		return false
	}
	at, err := time.Parse(time.RFC3339, *view.ExpiresAt)
	return err == nil && !at.After(s.now())
}

// the mirror stopped holding the repo. a delete the knot told the mirror about is not re-sent to us
// once the mirror has dropped it, so a repo whose did document is gone is a delete, and anything
// else a lapse
func (s *privateSync) drop(ctx context.Context, space syntax.DID) {
	_, err := s.mirror.KnotOf(ctx, space)
	if errors.Is(err, identity.ErrDIDNotFound) {
		err = s.wipe(space)
	} else {
		err = s.lapse(space)
	}
	if err != nil {
		s.logger.Warn("dropping a private repo", "err", err, "repoDid", space)
	}
}

const (
	// a claim lookup is a read from pocket, so the lookups in flight are bounded
	claimLookups     = 16
	claimBackoffBase = time.Minute
	claimBackoffMax  = time.Hour
)

// what a private repo's records are read from, membership first
var spaceCollections = []string{repoManifestNSID, collaboratorNSID, ticketNSID, patchNSID, commentNSID}

// a commit event as hydrant would send it, for a write the mirror told us about
func spaceEvent(space syntax.DID, rev, operation, collection, rkey, cid string, record json.RawMessage, live bool) (*jetstream.Event, error) {
	tid, err := syntax.ParseTID(rev)
	if err != nil {
		return nil, fmt.Errorf("rev %q of %s: %w", rev, space, err)
	}
	return &jetstream.Event{
		Did:    space.String(),
		TimeUS: tid.Time().UnixMicro(),
		Kind:   jetstream.EventKindCommit,
		Commit: &jetstream.Commit{
			Rev:        rev,
			Operation:  operation,
			Collection: collection,
			RKey:       rkey,
			Record:     record,
			CID:        cid,
			Live:       &live,
		},
	}, nil
}

// builds the repo from what the mirror lists now, silently: nothing in it is news
func (s *privateSync) bootstrap(ctx context.Context, space syntax.DID) error {
	knot, err := s.mirror.KnotOf(ctx, space)
	if err != nil {
		return err
	}
	// the tip comes first, so a write that lands during the listing is pulled afterwards
	tip, err := s.mirror.Tip(ctx, knot, space)
	if err != nil {
		return fmt.Errorf("asking for the tip of %s: %w", space, err)
	}
	held, err := s.mirror.Collections(ctx, knot, space)
	if err != nil {
		return fmt.Errorf("describing %s: %w", space, err)
	}
	if err := deldb.MarkPrivate(s.ing.db, space.String()); err != nil {
		return err
	}
	// a failed attempt leaves what it listed, and listing again only adds: whoever left or was
	// deleted since would stay a member or a record
	if err := s.lapse(space); err != nil {
		return err
	}
	listed := sets.New[string]()
	for _, collection := range spaceCollections {
		if !slices.Contains(held, collection) {
			continue
		}
		if err := s.list(ctx, knot, space, collection, tip, listed); err != nil {
			return err
		}
	}
	// the repo was listed to the end, so what it no longer has can go. a half-listed one
	// would take members' notices with it, so a failure above never gets here
	prune := func(x deldb.Execer) error {
		// no owner means no manifest was listed, and nobody would count as a member
		if deldb.GetRepoOwner(x, space.String()) != "" {
			if err := deldb.PruneNonMembers(x, space.String()); err != nil {
				return err
			}
		}
		return deldb.PruneGone(x, space.String(), listed)
	}
	err = s.ing.commit(prune, func(x deldb.Execer) error { return deldb.SaveWatermark(x, space.String(), tip) })
	if err != nil {
		return err
	}
	s.claim(ctx, space)
	return nil
}

// brings the copy of a space up to date: the first time and after a gap the oplog can't cover it
// is a bootstrap, any other is the ops since the watermark
func (s *privateSync) fill(ctx context.Context, space syntax.DID) error {
	mark, err := deldb.GetWatermark(s.ing.db, space.String())
	if err != nil {
		return err
	}
	if mark == "" {
		return s.bootstrap(ctx, space)
	}
	err = s.pull(ctx, space, mark)
	switch {
	case errors.Is(err, errSpaceNotFound):
		return s.lapse(space)
	case errors.Is(err, errSinceTooOld):
		// what was deleted in the gap would stay if the copy were only added to
		if err := s.lapse(space); err != nil {
			return err
		}
		return s.bootstrap(ctx, space)
	}
	return err
}

// the copy goes and the notifications stay, for whoever comes back with the lease
func (s *privateSync) lapse(space syntax.DID) error {
	return s.forget(space, deldb.LapsePrivateRepo)
}

// everything about the repo goes
func (s *privateSync) wipe(space syntax.DID) error {
	return s.forget(space, deldb.WipePrivateRepo)
}

// only a private repo is ever forgotten: a notice names any did, and a public repo's records are
// not the mirror's to take back
func (s *privateSync) forget(space syntax.DID, forget func(deldb.Execer, string) error) error {
	private, err := deldb.IsPrivate(s.ing.db, space.String())
	if err != nil || !private {
		return err
	}
	return s.ing.commit(func(x deldb.Execer) error { return forget(x, space.String()) }, nil)
}

func (s *privateSync) pull(ctx context.Context, space syntax.DID, since string) error {
	knot, err := s.mirror.KnotOf(ctx, space)
	if err != nil {
		return err
	}
	for cursor := ""; ; {
		page, err := s.mirror.Ops(ctx, knot, space, since, cursor)
		if err != nil {
			return fmt.Errorf("listing the ops of %s since %s: %w", space, since, err)
		}
		for _, op := range page.Ops {
			if err := s.apply(ctx, knot, space, op); err != nil {
				return err
			}
		}
		if page.Cursor == nil || *page.Cursor == "" {
			return nil
		}
		cursor = *page.Cursor
	}
}

// an op names a record and the mirror hands over its current value, so an op whose record is gone
// again is skipped: a later op in the log deletes it
func (s *privateSync) apply(ctx context.Context, knot, space syntax.DID, op *org_tangled.SpaceListRepoOps_OpEntry) error {
	position := func(x deldb.Execer) error { return deldb.SaveWatermark(x, space.String(), op.Rev) }
	if !slices.Contains(spaceCollections, op.Collection) {
		return s.ing.commit(nil, position)
	}

	var record mirrorRecord
	if op.Action != jetstream.CommitOperationDelete {
		var err error
		record, err = s.mirror.Record(ctx, knot, space, op.Collection, op.Rkey)
		if errors.Is(err, errRecordNotFound) {
			return s.ing.commit(nil, position)
		}
		if err != nil {
			return fmt.Errorf("reading %s/%s of %s: %w", op.Collection, op.Rkey, space, err)
		}
	}
	e, err := spaceEvent(space, op.Rev, op.Action, op.Collection, op.Rkey, record.Cid, record.Value, true)
	if err != nil {
		return err
	}
	if err := s.ing.applyPrivate(ctx, e, position); err != nil {
		return err
	}
	// a rename or a new owner needs a new declaration
	if op.Collection == repoManifestNSID {
		s.claim(ctx, space)
	}
	return nil
}

// a space only notifies while its owner's declaration in pocket names it
// this is a read of the owner's own record, never made for a stranger's request
func (s *privateSync) claim(ctx context.Context, space syntax.DID) {
	claimed, err := deldb.IsClaimed(s.ing.db, space.String())
	if err == nil && !claimed {
		err = s.checkClaim(ctx, space)
	}
	if err != nil {
		s.logger.Warn("checking the claim on a private repo", "err", err, "repoDid", space)
	}
}

// pocket not having it is an answer: back off, and a failing pocket is asked again on the next tick
func (s *privateSync) checkClaim(ctx context.Context, space syntax.DID) error {
	owner, name := deldb.GetRepoOwner(s.ing.db, space.String()), deldb.GetRepoName(s.ing.db, space.String())
	ownerDid, err := syntax.ParseDID(owner)
	if err != nil {
		return nil
	}
	slug := strings.ToLower(name)
	// pocket would answer a name that can't be a record key with an error, so it would be asked every tick
	if _, err := syntax.ParseRecordKey(slug); err != nil {
		return deldb.DeferClaim(s.ing.db, space.String(), s.now().Add(claimBackoffMax))
	}
	key := claimKey{space, owner, slug}
	declared, err := s.pocket.Declaration(ctx, ownerDid, slug)
	if err != nil && !errors.Is(err, errRecordNotFound) {
		return err
	}
	if err != nil || declared != space {
		s.mu.Lock()
		s.missed[key]++
		wait := min(claimBackoffBase<<min(s.missed[key]-1, 6), claimBackoffMax)
		s.mu.Unlock()
		return deldb.DeferClaim(s.ing.db, space.String(), s.now().Add(wait))
	}
	s.mu.Lock()
	delete(s.missed, key)
	s.mu.Unlock()
	return deldb.SaveClaim(s.ing.db, space.String(), owner, slug)
}

// the claims that are due: new, renamed, or not found the last time and past their backoff
func (s *privateSync) checkClaims(ctx context.Context) {
	due, err := deldb.ListClaimsDue(s.ing.db, s.now())
	if err != nil {
		s.logger.Warn("listing claims to check", "err", err)
		return
	}
	var wg sync.WaitGroup
	gate := make(chan struct{}, claimLookups)
	for _, space := range due {
		did, err := syntax.ParseDID(space)
		if err != nil {
			continue
		}
		gate <- struct{}{}
		wg.Add(1)
		go func() {
			defer func() { <-gate; wg.Done() }()
			if err := s.checkClaim(ctx, did); err != nil {
				s.logger.Warn("checking the claim on a private repo", "err", err, "repoDid", did)
			}
		}()
	}
	wg.Wait()
}

func (s *privateSync) list(ctx context.Context, knot, space syntax.DID, collection, tip string, listed sets.Set[string]) error {
	for cursor := ""; ; {
		page, err := s.mirror.Records(ctx, knot, space, collection, cursor)
		if err != nil {
			return fmt.Errorf("listing %s of %s: %w", collection, space, err)
		}
		for _, rec := range page.Records {
			uri, err := syntax.ParseATURI(rec.Uri)
			if err != nil {
				return fmt.Errorf("listing %s of %s: %w", collection, space, err)
			}
			listed.Insert(rec.Uri)
			e, err := spaceEvent(space, tip, jetstream.CommitOperationCreate, collection, uri.RecordKey().String(), rec.Cid, rec.Value, false)
			if err != nil {
				return err
			}
			if err := s.ing.applyPrivate(ctx, e, nil); err != nil {
				return err
			}
		}
		if page.Cursor == "" {
			return nil
		}
		cursor = page.Cursor
	}
}
