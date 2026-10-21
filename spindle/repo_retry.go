package spindle

import (
	"context"
	"errors"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/db"
)

const (
	repoRetryBase     = 30 * time.Second
	repoRetryMax      = time.Hour
	repoRetryAttempts = 12
	repoRetryTick     = 10 * time.Second
	repoRetryCap      = 5000
)

var errRetryTableFull = errors.New("repo retry table is full")

// the jetstream cursor moves past a failed event, so this has to live in the db
type repoRetries struct {
	mu  sync.Mutex
	now func() time.Time
}

func (r *repoRetries) clock() time.Time {
	if r.now != nil {
		return r.now()
	}
	return time.Now()
}

func (r *repoRetries) fail(d *db.DB, did syntax.DID) (bool, error) {
	return r.failWith(
		func() (int, error) {
			attempts, err := d.RepoRetryAttempts(did)
			if err != nil || attempts > 0 {
				return attempts, err
			}
			// made-up dids cost nothing to send, so a new one only gets in while there's room
			rows, err := d.CountRepoRetries()
			if err == nil && rows >= repoRetryCap {
				err = errRetryTableFull
			}
			return 0, err
		},
		func(attempts int, due time.Time) error { return d.PutRepoRetry(did, attempts, due) },
		func() error { return d.DeleteRepoRetry(did) },
	)
}

// counts one more failure in whichever store the callbacks reach, false once it's out of tries
func (r *repoRetries) failWith(prior func() (int, error), put func(attempts int, due time.Time) error, drop func() error) (bool, error) {
	r.mu.Lock()
	defer r.mu.Unlock()
	n, err := prior()
	if err != nil {
		return false, err
	}
	attempts, due, retained := r.next(n)
	if !retained {
		return false, drop()
	}
	return true, put(attempts, due)
}

func (r *repoRetries) next(prior int) (attempts int, due time.Time, retained bool) {
	attempts = prior + 1
	if attempts > repoRetryAttempts {
		return attempts, time.Time{}, false
	}
	return attempts, r.clock().Add(min(repoRetryBase<<(attempts-1), repoRetryMax)), true
}

func (r *repoRetries) clear(d *db.DB, did syntax.DID) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	return d.DeleteRepoRetry(did)
}

func (s *Spindle) retryFailedRepos(ctx context.Context) {
	ticker := time.NewTicker(repoRetryTick)
	defer ticker.Stop()
	// a crash can leave pull events that were never tried, so they don't wait for the first tick
	s.retryPulls(ctx)
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
		s.retryPulls(ctx)
		due, err := s.db.DueRepoRetries(s.retries.clock())
		if err != nil {
			s.l.Error("reading the repo retries", "err", err)
			continue
		}
		for _, did := range due {
			if err := s.RefreshRepo(ctx, did); err != nil && ctx.Err() == nil {
				s.l.Warn("retrying a repo refresh failed", "repo", did, "err", err)
				s.failRepoRefresh(did)
			}
		}
	}
}

func (s *Spindle) failRepoRefresh(did syntax.DID) {
	retained, err := s.retries.fail(s.db, did)
	switch {
	case errors.Is(err, errRetryTableFull):
		s.l.Warn("repo retry table is full, not retrying this refresh", "repo", did)
	case err != nil:
		s.l.Error("saving a repo retry", "repo", did, "err", err)
	case !retained:
		s.l.Error("giving up on refreshing a repo", "repo", did)
	}
}
