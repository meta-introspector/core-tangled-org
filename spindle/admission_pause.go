package spindle

import (
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/db"
)

// an owner who is no longer admitted keeps their repos, secrets and history, but nothing new
// starts for them and what already runs finishes. a ban isn't this, the enqueue refuses it
func (s *Spindle) ownerPaused(repoDid syntax.DID) (bool, error) {
	repo, err := s.servedRepo(repoDid)
	if err != nil || repo == nil {
		return false, err
	}
	if ban, err := s.db.IsBanned(repoDid, repo.Owner); err != nil || ban != nil {
		return false, err
	}
	enrolled, err := db.Enrolls(s.db, &s.cfg.Server, repo.Owner)
	return !enrolled, err
}
