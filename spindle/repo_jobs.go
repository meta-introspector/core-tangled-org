package spindle

import (
	"context"
	"errors"
	"slices"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/tapc"
)

const (
	// when the config doesn't say, which is only a test config
	defaultRepoJobWorkers = 64
	// what one repo may have marked at once, a repo that isn't served has only a pending refresh to go on
	recordMarksPerRepo         = 1000
	recordMarksPerUnservedRepo = 20
)

type jobState uint8

const (
	jobQueued jobState = iota + 1
	jobRunning
	// kicked while running, so it goes once more when it finishes
	jobAgain
)

type queuedJob struct {
	did  syntax.DID
	knot string
}

// one job per repo at a time, so kicks for a repo that is queued or running pile into one more run
// instead of a queue of them, and a hung repo only ever holds its own worker.
//
// the pool is shared fairly between knots, but only when that matters: a knot may use every worker
// while no other knot has jobs waiting, and once others do each one gets an equal slice, so a knot
// that is slow or hostile can't starve the rest and a big healthy one isn't throttled on an idle pool
type repoJobs struct {
	mu    sync.Mutex
	state map[syntax.DID]jobState
	queue []queuedJob
	wake  chan struct{}

	// both are set by configure, without them every job counts as one knot's and nothing is limited
	pool   int
	knotOf func(syntax.DID) string

	queued  map[string]int
	running map[string]int
	// the knot each running job was counted under, so finishing gives back the same one
	runningKnot map[syntax.DID]string
}

func (j *repoJobs) configure(pool int, knotOf func(syntax.DID) string) {
	j.mu.Lock()
	defer j.mu.Unlock()
	j.pool, j.knotOf = pool, knotOf
}

func (j *repoJobs) wakeLocked() chan struct{} {
	if j.wake == nil {
		j.wake = make(chan struct{}, 1)
		j.state = map[syntax.DID]jobState{}
		j.queued = map[string]int{}
		j.running = map[string]int{}
		j.runningKnot = map[syntax.DID]string{}
	}
	return j.wake
}

func nudge(wake chan struct{}) {
	select {
	case wake <- struct{}{}:
	default:
	}
}

func (j *repoJobs) enqueueLocked(did syntax.DID, knot string) {
	j.state[did] = jobQueued
	j.queue = append(j.queue, queuedJob{did, knot})
	j.queued[knot]++
}

func (j *repoJobs) kick(did syntax.DID) {
	j.mu.Lock()
	wake := j.wakeLocked()
	switch j.state[did] {
	case jobRunning:
		j.state[did] = jobAgain
		fallthrough
	case jobQueued, jobAgain:
		j.mu.Unlock()
		return
	}
	knotOf := j.knotOf
	j.mu.Unlock()

	// the knot comes from the db, which isn't read under the lock
	knot := ""
	if knotOf != nil {
		knot = knotOf(did)
	}
	j.mu.Lock()
	defer j.mu.Unlock()
	switch j.state[did] {
	case 0:
		j.enqueueLocked(did, knot)
		nudge(wake)
	case jobRunning:
		j.state[did] = jobAgain
	}
}

// how many jobs a knot may run now: the whole pool unless other knots have jobs waiting, then an equal
// slice of it. repos that aren't served yet share a smaller one inside that
func (j *repoJobs) limitLocked(knot string) int {
	limit := j.pool
	if others := len(j.queued) - 1; others > 0 {
		limit = max(2, j.pool/(others+1))
	}
	if knot == "" {
		limit = max(2, limit/2)
	}
	return limit
}

func (j *repoJobs) pickLocked() int {
	for i, q := range j.queue {
		if j.pool == 0 || j.running[q.knot] < j.limitLocked(q.knot) {
			return i
		}
	}
	return -1
}

func (j *repoJobs) next(ctx context.Context) (syntax.DID, bool) {
	for {
		j.mu.Lock()
		wake := j.wakeLocked()
		if i := j.pickLocked(); i >= 0 {
			q := j.queue[i]
			j.queue = slices.Delete(j.queue, i, i+1)
			if j.queued[q.knot]--; j.queued[q.knot] <= 0 {
				delete(j.queued, q.knot)
			}
			j.state[q.did] = jobRunning
			j.running[q.knot]++
			j.runningKnot[q.did] = q.knot
			if len(j.queue) > 0 {
				nudge(wake)
			}
			j.mu.Unlock()
			return q.did, true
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
	wake := j.wakeLocked()
	knot := j.runningKnot[did]
	delete(j.runningKnot, did)
	if j.running[knot]--; j.running[knot] <= 0 {
		delete(j.running, knot)
	}
	// a slot is free, a job that was waiting for one may be able to go now
	defer nudge(wake)
	if j.state[did] != jobAgain {
		delete(j.state, did)
		return
	}
	j.enqueueLocked(did, knot)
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
	perRepo := recordMarksPerRepo
	if repo == nil {
		if _, pending, err := s.db.RepoRetryRow(rec.Did); err != nil || !pending {
			return err
		}
		perRepo = recordMarksPerUnservedRepo
	}
	r := db.RecordRetry{RepoDid: rec.Did, Collection: rec.Collection.String(), Rkey: rec.Rkey.String()}
	if err := s.db.MarkRecordDirty(r, s.retries.clock(), perRepo); err != nil {
		return err
	}
	s.retries.jobs.kick(rec.Did)
	return nil
}

// a fresh claim is due at once and a failed one waits out its backoff
func (s *Spindle) runDueWipe(ctx context.Context, did syntax.DID) {
	w, err := s.db.GetWipe(did)
	if err != nil || w.Due.After(s.retries.clock()) {
		return
	}
	if err := s.runWipe(ctx, did); err != nil && ctx.Err() == nil {
		s.l.Warn("finishing a wipe failed, it will be retried", "repo", did, "err", err)
	}
}

// everything with work due goes to the repo jobs, which is the only place any of it runs
func (s *Spindle) kickDueRepos() {
	now := s.retries.clock()
	for _, due := range []struct {
		what string
		read func() ([]syntax.DID, error)
	}{
		{"wipes", func() ([]syntax.DID, error) { return s.db.DueWipes(now) }},
		{"repo retries", func() ([]syntax.DID, error) { return s.db.DueRepoRetries(now) }},
		{"record marks", func() ([]syntax.DID, error) { return s.db.DueRecordMarkRepos(now) }},
		{"pull events", func() ([]syntax.DID, error) { return s.db.DuePullEventRepos(now) }},
	} {
		dids, err := due.read()
		if err != nil {
			s.l.Error("reading what is due", "what", due.what, "err", err)
			continue
		}
		for _, did := range dids {
			s.retries.jobs.kick(did)
		}
	}
}

// what one job may spend. a knot that answers slowly could otherwise keep a worker for as long as
// it likes, and the pool is every repo's
var repoJobBudget = 5 * time.Minute

// the most record marks one job works through before the repo goes to the back of the queue
const recordMarksPerJob = 200

var errRepoJobBudget = errors.New("the repo job ran out of time")

// a repo's job refreshes it if it is marked, then works through its record marks
func (s *Spindle) runRepoJob(ctx context.Context, did syntax.DID) {
	// the pull events of a repo run here too, so one job per repo is all that orders them
	defer s.runDuePullEvents(ctx, did)
	// a repo being wiped is not refreshed, its job finishes the wipe once that is due
	if wiping, err := s.db.WipeExists(did); err != nil {
		s.l.Error("reading a wipe", "repo", did, "err", err)
		return
	} else if wiping {
		s.runDueWipe(ctx, did)
		return
	}
	jobCtx, cancel := context.WithTimeoutCause(ctx, repoJobBudget, errRepoJobBudget)
	defer cancel()
	s.refreshAndRunMarks(jobCtx, did)
	// out of time is a failure of the repo, or it comes back every tick and holds a worker again
	if ctx.Err() == nil && errors.Is(context.Cause(jobCtx), errRepoJobBudget) {
		s.l.Warn("a repo job ran out of time, backing the repo off", "repo", did)
		s.failRepoRefresh(did)
	}
}

// only repos that are served have a knot to count against, the rest share one bucket
func (s *Spindle) jobKnot(did syntax.DID) string {
	repo, err := s.servedRepo(did)
	if err != nil || repo == nil {
		return ""
	}
	return repo.Knot
}

func (s *Spindle) refreshAndRunMarks(ctx context.Context, did syntax.DID) {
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
	for worked := 0; ctx.Err() == nil; {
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
			// a repo with a long list goes to the back of the queue instead of keeping its worker
			if worked++; worked > recordMarksPerJob {
				s.retries.jobs.kick(did)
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
