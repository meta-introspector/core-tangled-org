package deliberi

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"runtime/debug"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	deldb "tangled.org/core/deliberi/db"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/jetstream"
	"tangled.org/core/sets"
)

type spaceMirror interface {
	KnotOf(ctx context.Context, repo syntax.DID) (syntax.DID, error)
	RepoGone(ctx context.Context, repo syntax.DID) (bool, error)
	Tip(ctx context.Context, knot, repo syntax.DID) (string, error)
	Collections(ctx context.Context, knot, repo syntax.DID) ([]string, error)
	Records(ctx context.Context, knot, repo syntax.DID, collection, cursor string) (recordsPage, error)
	Record(ctx context.Context, knot, repo syntax.DID, cid string) (json.RawMessage, error)
	Ops(ctx context.Context, knot, repo syntax.DID, since, cursor string) (*org_tangled.SpaceListRepoOps_Output, error)
	PrivateRepos(ctx context.Context, cursor string) (*org_tangled.TempRepoListPrivateRepos_Output, error)
}

type declarations interface {
	Declaration(ctx context.Context, owner syntax.DID, slug string) (syntax.DID, error)
}

type privateSync struct {
	ing            *Ingester
	mirror         spaceMirror
	pocket         declarations
	accountDeleted func(context.Context, string) (bool, error)
	logger         *slog.Logger
	now            func() time.Time

	registerNotify     func(context.Context) (bool, error)
	registrationFailed bool
	notifyToken        string

	notices       <-chan delxrpc.SpaceNotice
	lastResync    time.Time
	looked        map[syntax.DID]time.Time
	dirty, failed sets.Set[syntax.DID]
	failures      map[syntax.DID]failure

	mu     sync.Mutex
	missed map[claimKey]int
}

type failure struct {
	count int
	retry time.Time
}

// keyed by owner and slug to reset backoff on rename
type claimKey struct {
	space       syntax.DID
	owner, slug string
}

func newPrivateSync(ing *Ingester, mirror spaceMirror, pocket declarations) *privateSync {
	return &privateSync{
		ing: ing, mirror: mirror, pocket: pocket, logger: ing.logger, now: time.Now,
		dirty: sets.New[syntax.DID](), failed: sets.New[syntax.DID](), missed: map[claimKey]int{}, looked: map[syntax.DID]time.Time{},
		failures: map[syntax.DID]failure{},
	}
}

const (
	tickEvery    = time.Minute
	resyncEvery  = time.Hour
	goneRecheck  = time.Hour
	fillBudget   = 128 << 20
	fillDeadline = 10 * time.Minute
)

func (s *privateSync) Run(ctx context.Context) {
	s.register(ctx)
	s.recall(ctx)
	ticker := time.NewTicker(tickEvery)
	defer ticker.Stop()
	for {
		s.work(ctx)
		select {
		case n := <-s.notices:
			s.handle(n)
			s.drain()
		case <-ticker.C:
			s.tick(ctx)
		case <-ctx.Done():
			return
		}
	}
}

func (s *privateSync) drain() {
	for {
		select {
		case n := <-s.notices:
			s.handle(n)
		default:
			return
		}
	}
}

func (s *privateSync) handle(n delxrpc.SpaceNotice) {
	for _, space := range n.Spaces {
		s.forgive(space)
		var err error
		switch n.Kind {
		case delxrpc.SpaceChanged:
			s.dirty.Insert(space)
		case delxrpc.SpaceLapsed:
			err = s.lapse(space)
		case delxrpc.SpaceDeleted:
			err = s.wipe(space)
		}
		if err != nil {
			s.logger.Warn("handling a notice about a private repo", "err", err, "repoDid", space)
		}
	}
}

func (s *privateSync) work(ctx context.Context) {
	todo := slices.Collect(s.dirty.All())
	s.dirty.Clear()
	for _, space := range todo {
		if ctx.Err() != nil {
			return
		}
		if err := s.fillOne(ctx, space); err != nil {
			s.logger.Warn("filling a private repo", "err", err, "repoDid", space)
			s.failed.Insert(space)
			count := s.failures[space].count + 1
			s.failures[space] = failure{count, s.now().Add(backoff(count))}
		} else {
			s.forgive(space)
		}
	}
}

// the sync goroutine has no recover of its own, so a panic here would kill deliberi
func (s *privateSync) fillOne(ctx context.Context, space syntax.DID) (err error) {
	ctx, cancel := context.WithTimeout(withBudget(ctx, fillBudget), fillDeadline)
	defer cancel()
	defer func() {
		if p := recover(); p != nil {
			err = fmt.Errorf("panicked: %v\n%s", p, debug.Stack())
		}
	}()
	return s.fill(ctx, space)
}

func (s *privateSync) register(ctx context.Context) bool {
	if s.registerNotify == nil {
		return false
	}
	created, err := s.registerNotify(ctx)
	if err != nil {
		s.registrationFailed = true
		s.logger.Warn("registering for private repo notices", "err", err)
		return false
	}
	// the mirror may have registered us before the response was lost
	catchUp := created || s.registrationFailed
	s.registrationFailed = false
	return catchUp
}

func (s *privateSync) tick(ctx context.Context) {
	if s.register(ctx) {
		// keep the catch-up pending if the first listing fails
		s.lastResync = time.Time{}
	}
	s.recall(ctx)
	s.checkClaims(ctx)
	for space := range s.failed.All() {
		if !s.now().Before(s.failures[space].retry) {
			s.dirty.Insert(space)
			s.failed.Remove(space)
		}
	}
}

func (s *privateSync) forgive(space syntax.DID) {
	s.failed.Remove(space)
	delete(s.failures, space)
}

func (s *privateSync) recall(ctx context.Context) {
	held := sets.New[syntax.DID]()
	for cursor := ""; ; {
		page, err := s.mirror.PrivateRepos(ctx, cursor)
		if err != nil {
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

	known, err := deldb.ListPrivate(s.ing.db)
	if err != nil {
		s.logger.Warn("listing the private repos", "err", err)
		return
	}
	for _, repo := range known {
		did, err := syntax.ParseDID(repo.Did)
		if err != nil || held.Contains(did) {
			continue
		}
		if !repo.Held && s.now().Sub(s.looked[did]) < goneRecheck {
			continue
		}
		s.looked[did] = s.now()
		s.drop(ctx, did, repo.Held)
	}
	if now := s.now(); s.lastResync.IsZero() || now.Sub(s.lastResync) >= resyncEvery {
		for space := range held.All() {
			s.dirty.Insert(space)
		}
		s.lastResync = now
	}
}

func (s *privateSync) expired(view *org_tangled.SpaceListSpaces_SpaceView) bool {
	if view.ExpiresAt == nil {
		return false
	}
	at, err := time.Parse(time.RFC3339, *view.ExpiresAt)
	return err == nil && !at.After(s.now())
}

// mirror stops forwarding deletes after dropping a repo
func (s *privateSync) drop(ctx context.Context, space syntax.DID, held bool) {
	s.forgive(space)
	gone, err := s.mirror.RepoGone(ctx, space)
	if err != nil {
		s.logger.Warn("looking for the did document of a dropped private repo", "err", err, "repoDid", space)
	}
	switch {
	case gone:
		err = s.wipe(space)
	case held:
		err = s.lapse(space)
	default:
		return
	}
	if err != nil {
		s.logger.Warn("dropping a private repo", "err", err, "repoDid", space)
	}
}

const (
	claimLookups = 16
	backoffBase  = time.Minute
	backoffMax   = time.Hour
)

func backoff(misses int) time.Duration {
	return min(backoffBase<<min(misses-1, 6), backoffMax)
}

var spaceCollections = []string{repoManifestNSID, collaboratorNSID, ticketNSID, patchNSID, commentNSID}

var notifyingCollections = []string{ticketNSID, patchNSID, commentNSID}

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

func (s *privateSync) bootstrap(ctx context.Context, space syntax.DID) (*org_tangled.SpaceListRepoOps_Output, error) {
	knot, err := s.mirror.KnotOf(ctx, space)
	if err != nil {
		return nil, err
	}
	// read tip before listing to catch writes that land mid-bootstrap
	tip, err := s.mirror.Tip(ctx, knot, space)
	if err != nil {
		return nil, fmt.Errorf("asking for the tip of %s: %w", space, err)
	}
	held, err := s.mirror.Collections(ctx, knot, space)
	if err != nil {
		return nil, fmt.Errorf("describing %s: %w", space, err)
	}
	if err := deldb.MarkPrivate(s.ing.db, space.String()); err != nil {
		return nil, err
	}
	// clear partial state from any failed bootstrap before re-listing
	if err := s.lapse(space); err != nil {
		return nil, err
	}
	listed := sets.New[string]()
	for _, collection := range spaceCollections {
		if !slices.Contains(held, collection) {
			continue
		}
		if err := s.list(ctx, knot, space, collection, tip, listed); err != nil {
			return nil, err
		}
	}
	fresh, page, err := s.createdSince(ctx, knot, space, tip)
	if err != nil {
		return nil, err
	}
	prune := func(x deldb.Execer) error {
		if deldb.GetRepoOwner(x, space.String()) != "" {
			if err := deldb.PruneNonMembers(x, space.String()); err != nil {
				return err
			}
		}
		if err := deldb.PruneGone(x, space.String(), listed); err != nil {
			return err
		}
		return deldb.ForgetRecords(x, fresh)
	}
	err = s.ing.commit(prune, func(x deldb.Execer) error { return deldb.SaveWatermark(x, space.String(), tip) })
	if err != nil {
		return nil, err
	}
	s.claim(ctx, space)
	return page, nil
}

func (s *privateSync) fill(ctx context.Context, space syntax.DID) error {
	if published, err := deldb.IsPublished(s.ing.db, space.String()); err != nil || published {
		return err
	}
	rebuilt := false
	for {
		mark, err := deldb.GetWatermark(s.ing.db, space.String())
		if err != nil {
			return err
		}
		var page *org_tangled.SpaceListRepoOps_Output
		if mark == "" {
			page, err = s.bootstrap(ctx, space)
			if errors.Is(err, errSpaceNotFound) {
				return s.lapse(space)
			} else if err != nil {
				return err
			}
			rebuilt = true
			if mark, err = deldb.GetWatermark(s.ing.db, space.String()); err != nil {
				return err
			}
		}
		err = s.pull(ctx, space, mark, page)
		switch {
		case errors.Is(err, errSpaceNotFound):
			return s.lapse(space)
		case errors.Is(err, errSinceTooOld) && !rebuilt:
			if err := s.lapse(space); err != nil {
				return err
			}
			continue
		}
		return err
	}
}

func (s *privateSync) lapse(space syntax.DID) error {
	return s.forget(space, deldb.LapsePrivateRepo)
}

func (s *privateSync) wipe(space syntax.DID) error {
	return s.forget(space, deldb.WipePrivateRepo)
}

func (s *privateSync) forget(space syntax.DID, forget func(deldb.Execer, string) error) error {
	s.dirty.Remove(space)
	s.failed.Remove(space)
	s.mu.Lock()
	for key := range s.missed {
		if key.space == space {
			delete(s.missed, key)
		}
	}
	s.mu.Unlock()
	private, err := deldb.IsPrivate(s.ing.db, space.String())
	if err != nil || !private {
		return err
	}
	return s.ing.commit(func(x deldb.Execer) error { return forget(x, space.String()) }, nil)
}

func (s *privateSync) pull(ctx context.Context, space syntax.DID, since string, page *org_tangled.SpaceListRepoOps_Output) error {
	knot, err := s.mirror.KnotOf(ctx, space)
	if err != nil {
		return err
	}
	// check the claim once per pull before any notifying op because apply reads the live manifest
	var manifest, checked bool
	check := func() {
		if manifest && !checked {
			checked = true
			s.claim(ctx, space)
		}
	}
	for cursor := ""; ; {
		if page == nil {
			page, err = s.ops(ctx, knot, space, since, cursor)
			if err != nil {
				return fmt.Errorf("listing the ops of %s since %s: %w", space, since, err)
			}
		}
		for n, op := range page.Ops {
			// listRepoOps skips the since rev and returns whole commits
			last := n == len(page.Ops)-1 || page.Ops[n+1].Rev != op.Rev
			if slices.Contains(notifyingCollections, op.Collection) {
				check()
			}
			if err := s.apply(ctx, knot, space, op, last); err != nil {
				return err
			}
			manifest = manifest || op.Collection == repoManifestNSID
		}
		if page.Cursor == nil || *page.Cursor == "" {
			check()
			return nil
		}
		cursor = *page.Cursor
		page = nil
	}
}

func (s *privateSync) apply(ctx context.Context, knot, space syntax.DID, op *org_tangled.SpaceListRepoOps_OpEntry, last bool) error {
	var position writer
	if last {
		position = func(x deldb.Execer) error { return deldb.SaveWatermark(x, space.String(), op.Rev) }
	}
	if !slices.Contains(spaceCollections, op.Collection) {
		return s.ing.commit(nil, position)
	}

	var cid string
	var value json.RawMessage
	if op.Action != jetstream.CommitOperationDelete {
		if op.Cid == nil {
			return fmt.Errorf("missing cid for %s/%s of %s", op.Collection, op.Rkey, space)
		}
		cid = *op.Cid
		var err error
		value, err = s.mirror.Record(ctx, knot, space, cid)
		if errors.Is(err, errRecordNotFound) {
			return s.ing.commit(nil, position)
		}
		if err != nil {
			return fmt.Errorf("reading %s/%s of %s: %w", op.Collection, op.Rkey, space, err)
		}
	}
	e, err := spaceEvent(space, op.Rev, op.Action, op.Collection, op.Rkey, cid, value, true)
	if err != nil {
		return err
	}
	return s.ing.applyPrivate(ctx, e, position)
}

// manifests can spoof owner. pocket must list this space before notifying
func (s *privateSync) claim(ctx context.Context, space syntax.DID) {
	claimed, err := deldb.IsClaimed(s.ing.db, space.String())
	if err == nil && !claimed {
		err = s.checkClaim(ctx, space)
	}
	if err != nil {
		s.logger.Warn("checking the claim on a private repo", "err", err, "repoDid", space)
	}
}

func (s *privateSync) checkClaim(ctx context.Context, space syntax.DID) error {
	owner, name := deldb.GetRepoOwner(s.ing.db, space.String()), deldb.GetRepoName(s.ing.db, space.String())
	ownerDid, err := syntax.ParseDID(owner)
	if err != nil {
		return nil
	}
	slug := strings.ToLower(name)
	if _, err := syntax.ParseRecordKey(slug); err != nil {
		return deldb.DeferClaim(s.ing.db, space.String(), s.now().Add(backoffMax))
	}
	key := claimKey{space, owner, slug}
	declared, err := s.pocket.Declaration(ctx, ownerDid, slug)
	if err != nil && !errors.Is(err, errRecordNotFound) {
		return err
	}
	if err != nil || declared != space {
		s.mu.Lock()
		s.missed[key]++
		wait := backoff(s.missed[key])
		s.mu.Unlock()
		return deldb.DeferClaim(s.ing.db, space.String(), s.now().Add(wait))
	}
	// pocket keeps a declaration after its account is deleted, so check the account too
	if s.accountDeleted != nil {
		deleted, err := s.accountDeleted(ctx, owner)
		if err != nil {
			return err
		}
		if deleted {
			return deldb.DeferClaim(s.ing.db, space.String(), s.now().Add(backoffMax))
		}
	}
	s.mu.Lock()
	delete(s.missed, key)
	s.mu.Unlock()
	return deldb.SaveClaim(s.ing.db, space.String(), owner, slug)
}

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

// the listing saw creates made after tip without notifying, so forget them and let the pull notify
func (s *privateSync) createdSince(ctx context.Context, knot, space syntax.DID, tip string) ([]string, *org_tangled.SpaceListRepoOps_Output, error) {
	var uris []string
	for cursor := ""; ; {
		page, err := s.ops(ctx, knot, space, tip, cursor)
		if err != nil {
			return nil, nil, fmt.Errorf("listing the ops of %s since its tip: %w", space, err)
		}
		for _, op := range page.Ops {
			if op.Action == jetstream.CommitOperationCreate && slices.Contains(notifyingCollections, op.Collection) {
				uris = append(uris, "at://"+space.String()+"/"+op.Collection+"/"+op.Rkey)
			}
		}
		if page.Cursor == nil || *page.Cursor == "" {
			// keep one page for replay rather than holding all the ops for a busy repo
			if cursor != "" {
				page = nil
			}
			return uris, page, nil
		}
		cursor = *page.Cursor
	}
}

// a knot can send `{"ops":[null]}`, which decodes to a nil op
func (s *privateSync) ops(ctx context.Context, knot, space syntax.DID, since, cursor string) (*org_tangled.SpaceListRepoOps_Output, error) {
	page, err := s.mirror.Ops(ctx, knot, space, since, cursor)
	if err != nil {
		return nil, err
	}
	if slices.Contains(page.Ops, nil) {
		return nil, errors.New("the knot listed a null op")
	}
	return page, nil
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
