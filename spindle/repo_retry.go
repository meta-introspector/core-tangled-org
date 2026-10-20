package spindle

import (
	"context"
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
)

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
	r.mu.Lock()
	defer r.mu.Unlock()
	prior, err := d.RepoRetryAttempts(did)
	if err != nil {
		return false, err
	}
	attempts := prior + 1
	if attempts > repoRetryAttempts {
		return false, d.DeleteRepoRetry(did)
	}
	due := r.clock().Add(min(repoRetryBase<<(attempts-1), repoRetryMax))
	return true, d.PutRepoRetry(did, attempts, due)
}

func (r *repoRetries) clear(d *db.DB, did syntax.DID) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	return d.DeleteRepoRetry(did)
}

func (s *Spindle) retryFailedRepos(ctx context.Context) {
	ticker := time.NewTicker(repoRetryTick)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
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
	case err != nil:
		s.l.Error("saving a repo retry", "repo", did, "err", err)
	case !retained:
		s.l.Error("giving up on refreshing a repo", "repo", did)
	}
}
