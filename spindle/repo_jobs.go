package spindle

import (
	"context"
	"errors"
	"sync"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/spindle/knotclient"
)

const repoJobWorkers = 16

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

// a record for a repo whose refresh is still marked would be dropped as unserved, so it waits behind
// that refresh for now. this goes once pull records are jobs too
func (s *Spindle) settleMark(ctx context.Context, did syntax.DID) {
	if _, marked, err := s.db.RepoRetryRow(did); err == nil && marked {
		if err := s.RefreshRepo(ctx, did); err != nil && ctx.Err() == nil {
			s.l.Warn("refreshing a repo before its pull record failed", "repo", did, "err", err)
		}
	}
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
}

func (s *Spindle) runRepoJob(ctx context.Context, did syntax.DID) {
	err := s.RefreshRepo(ctx, did)
	switch {
	case err == nil || ctx.Err() != nil:
	case errors.Is(err, knotclient.ErrNoKnot):
		// a did with no knot won't grow one by waiting
		if err := s.retries.clear(s.db, did); err != nil {
			s.l.Error("clearing a repo retry", "repo", did, "err", err)
		}
	default:
		s.l.Warn("refreshing a repo failed", "repo", did, "err", err)
		s.failRepoRefresh(did)
	}
}
