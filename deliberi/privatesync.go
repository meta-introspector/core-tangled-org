package deliberi

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"slices"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	deldb "tangled.org/core/deliberi/db"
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

// keeps deliberi's copy of the private repos the mirror holds, and feeds their writes to the ingester
type privateSync struct {
	ing    *Ingester
	mirror spaceMirror
	logger *slog.Logger
}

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
	return s.ing.commit(prune, func(x deldb.Execer) error { return deldb.SaveWatermark(x, space.String(), tip) })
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
	return s.ing.commit(func(x deldb.Execer) error { return deldb.LapsePrivateRepo(x, space.String()) }, nil)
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
	return s.ing.applyPrivate(ctx, e, position)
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
