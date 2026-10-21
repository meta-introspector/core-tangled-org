package spindle

import (
	"context"
	"errors"
	"slices"
	"sync"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/tapc"
)

const (
	repoJobWorkers = 16
	recordMarkCap  = 20000
)

type jobState uint8

const (
	jobQueued jobState = iota + 1
	jobRunning
	// kicked while running, so it goes once more when it finishes
	jobAgain
)

// one job per repo at a time, so kicks for a repo that is queued or running pile into one more run
// instead of a queue of them, and a hung repo only ever holds its own worker
type repoJobs struct {
	mu    sync.Mutex
	state map[syntax.DID]jobState
	queue []syntax.DID
	wake  chan struct{}
}

func (j *repoJobs) wakeLocked() chan struct{} {
	if j.wake == nil {
		j.wake = make(chan struct{}, 1)
		j.state = map[syntax.DID]jobState{}
	}
	return j.wake
}

func nudge(wake chan struct{}) {
	select {
	case wake <- struct{}{}:
	default:
	}
}

func (j *repoJobs) kick(did syntax.DID) {
	j.mu.Lock()
	wake := j.wakeLocked()
	switch j.state[did] {
	case 0:
		j.state[did] = jobQueued
		j.queue = append(j.queue, did)
		nudge(wake)
	case jobRunning:
		j.state[did] = jobAgain
	}
	j.mu.Unlock()
}

func (j *repoJobs) next(ctx context.Context) (syntax.DID, bool) {
	for {
		j.mu.Lock()
		wake := j.wakeLocked()
		if len(j.queue) > 0 {
			did := j.queue[0]
			j.queue = j.queue[1:]
			j.state[did] = jobRunning
			if len(j.queue) > 0 {
				nudge(wake)
			}
			j.mu.Unlock()
			return did, true
		}
		j.mu.Unlock()
		select {
		case <-wake:
		case <-ctx.Done():
			return "", false
		}
	}
}

func (j *repoJobs) finish(did syntax.DID) {
	j.mu.Lock()
	defer j.mu.Unlock()
	if j.state[did] != jobAgain {
		delete(j.state, did)
		return
	}
	j.state[did] = jobQueued
	j.queue = append(j.queue, did)
	nudge(j.wakeLocked())
}

func (j *repoJobs) work(ctx context.Context, run func(context.Context, syntax.DID)) {
	for {
		did, ok := j.next(ctx)
		if !ok {
			return
		}
		// a job that panics must not take its worker or the process with it, its marks stay for the next run
		_ = recovered("repo job", func() error { run(ctx, did); return nil })
		j.finish(did)
	}
}

type markOnlyKey struct{}

// handlers under it only write the repo's mark, a job does the knot and pds reads later
func withMarkOnly(ctx context.Context) context.Context {
	return context.WithValue(ctx, markOnlyKey{}, true)
}

func markOnly(ctx context.Context) bool {
	return ctx.Value(markOnlyKey{}) != nil
}

// db work only, so the jetstream shards can call it
func (s *Spindle) markRepo(repoDid syntax.DID) error {
	known, err := s.knowsRepo(repoDid)
	if err != nil {
		return err
	}
	marked, err := s.db.MarkRepoDirty(repoDid, s.retries.clock(), known, repoRetryCap)
	if err != nil {
		return err
	}
	if !marked {
		s.l.Warn("repo retry table is full, dropping the mark of an unknown repo", "repo", repoDid)
		return nil
	}
	s.retries.jobs.kick(repoDid)
	return nil
}

// db work only. a record for a repo whose refresh is still marked waits for that refresh, one for
// a repo spindle doesn't know at all is dropped
func (s *Spindle) markRecord(rec *tapc.RecordEventData) error {
	repo, err := s.servedRepo(rec.Did)
	if err != nil {
		return err
	}
	if repo == nil {
		if _, pending, err := s.db.RepoRetryRow(rec.Did); err != nil || !pending {
			return err
		}
	}
	r := db.RecordRetry{RepoDid: rec.Did, Collection: rec.Collection.String(), Rkey: rec.Rkey.String()}
	marked, err := s.db.MarkRecordDirty(r, s.retries.clock(), recordMarkCap)
	if err != nil {
		return err
	}
	if !marked {
		s.l.Warn("record mark table is full, dropping a pull record event", "repo", rec.Did, "rkey", rec.Rkey)
		return nil
	}
	s.retries.jobs.kick(rec.Did)
	return nil
}

func (s *Spindle) kickDueRepos() {
	due, err := s.db.DueRepoRetries(s.retries.clock())
	if err != nil {
		s.l.Error("reading the repo retries", "err", err)
		return
	}
	for _, did := range due {
		s.retries.jobs.kick(did)
	}
	records, err := s.db.DueRecordRetries(s.retries.clock())
	if err != nil {
		s.l.Error("reading the record retries", "err", err)
		return
	}
	// a repo that is backing off waits for its own retry, so its records don't skip that
	seen := map[syntax.DID]struct{}{}
	for _, r := range records {
		if _, ok := seen[r.RepoDid]; ok {
			continue
		}
		seen[r.RepoDid] = struct{}{}
		if _, backingOff, err := s.db.RepoRetryRow(r.RepoDid); err == nil && !backingOff {
			s.retries.jobs.kick(r.RepoDid)
		}
	}
}

// a repo's job refreshes it if it is marked, then works through its record marks
func (s *Spindle) runRepoJob(ctx context.Context, did syntax.DID) {
	// the pull events of a repo run here too, so one job per repo is all that orders them
	defer s.runDuePullEvents(ctx, did)
	marked, due, err := s.db.RepoRetryDue(did, s.retries.clock())
	if err != nil {
		s.l.Error("reading a repo retry", "repo", did, "err", err)
		return
	}
	// anything can kick a repo, a failing one still waits out its backoff
	if marked && !due {
		return
	}
	if marked {
		covered := s.collaboratorMarks(did)
		switch s.refreshForJob(ctx, did) {
		case refreshFailed:
			return
		case refreshSynced:
			// the full sync read every collaborator, so their marks have nothing left to say
			for _, m := range covered {
				if err := s.db.ClearRecordRetryAt(m.RecordRetry, m.Epoch); err != nil {
					s.l.Error("clearing a record mark", "repo", did, "rkey", m.Rkey, "err", err)
				}
			}
		}
	}
	s.runRecordMarks(ctx, did)
}

type refreshResult int

const (
	refreshSynced refreshResult = iota
	// the repo is served but its collaborators are too many to sync whole
	refreshTooLong
	// nothing to sync, the repo has no knot
	refreshNoKnot
	// the repo's records wait for its retry
	refreshFailed
)

func (s *Spindle) collaboratorMarks(did syntax.DID) []db.RecordMark {
	marks, err := s.db.DueRecordMarksOf(did, s.retries.clock())
	if err != nil {
		s.l.Error("reading the record marks", "repo", did, "err", err)
		return nil
	}
	return slices.DeleteFunc(marks, func(m db.RecordMark) bool { return m.Collection != org_tangled.GraphCollaboratorNSID })
}

func (s *Spindle) refreshForJob(ctx context.Context, did syntax.DID) refreshResult {
	epoch, _ := s.db.RepoRetryEpoch(did)
	err := s.RefreshRepo(ctx, did)
	switch {
	case err == nil:
		return refreshSynced
	case ctx.Err() != nil:
		return refreshFailed
	case errors.Is(err, knotclient.ErrNoKnot):
		// a did with no knot won't grow one by waiting
		if err := s.retries.clear(s.db, did); err != nil {
			s.l.Error("clearing a repo retry", "repo", did, "err", err)
		}
		return refreshNoKnot
	case errors.Is(err, knotclient.ErrTooManyRecords):
		// retrying can't shorten the list, the collaborator marks change it one record at a time
		if err := s.retries.clearAt(s.db, did, epoch); err != nil {
			s.l.Error("clearing a repo retry", "repo", did, "err", err)
		}
		return refreshTooLong
	}
	s.l.Warn("refreshing a repo failed", "repo", did, "err", err)
	s.failRepoRefresh(did)
	return refreshFailed
}

func (s *Spindle) runRecordMarks(ctx context.Context, did syntax.DID) {
	for ctx.Err() == nil {
		marks, err := s.db.DueRecordMarksOf(did, s.retries.clock())
		if err != nil {
			s.l.Error("reading the record marks", "repo", did, "err", err)
			return
		}
		if len(marks) == 0 {
			return
		}
		failed := false
		for _, m := range marks {
			if ctx.Err() != nil {
				return
			}
			if !s.runRecordMark(ctx, m) {
				failed = true
			}
		}
		// a failed record is backed off, so the next pass would only find the others again
		if failed {
			return
		}
	}
}

func (s *Spindle) runRecordMark(ctx context.Context, m db.RecordMark) bool {
	if m.Collection == org_tangled.GraphCollaboratorNSID {
		return s.applyCollaboratorMark(ctx, m)
	}
	rec := &tapc.RecordEventData{Did: m.RepoDid, Collection: syntax.NSID(m.Collection), Rkey: syntax.RecordKey(m.Rkey), Action: tapc.RecordUpdateAction, Live: true}
	if err := s.processEvent(ctx, tapc.Event{Type: tapc.EvtRecord, Record: rec}); err != nil {
		if ctx.Err() == nil {
			s.l.Warn("applying a pull request record failed", "repo", m.RepoDid, "collection", m.Collection, "rkey", m.Rkey, "err", err)
		}
		return false
	}
	// a repo that stopped being served returns early, before the handler clears it
	if err := s.db.ClearRecordRetryAt(m.RecordRetry, m.Epoch); err != nil {
		s.l.Error("clearing a record mark", "repo", m.RepoDid, "rkey", m.Rkey, "err", err)
		return false
	}
	return true
}
