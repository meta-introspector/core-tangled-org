package xrpc

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/hashicorp/golang-lru/v2/expirable"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

const (
	unknownRepoTTL = time.Minute
	// anyone can ask for a fake repo, so the map needs a cap
	unknownRepoMax = 4096
)

type RepoRefresher interface {
	RefreshRepo(ctx context.Context, repoDid syntax.DID) error
}

// without this, every bogus did makes spindle ask a knot
func (x *Xrpc) unknownRepos() *expirable.LRU[syntax.DID, struct{}] {
	x.unknownOnce.Do(func() {
		x.unknown = expirable.NewLRU[syntax.DID, struct{}](unknownRepoMax, nil, unknownRepoTTL)
	})
	return x.unknown
}

// the web can create a repo before its event reaches us, so ask the knot
func (x *Xrpc) lookupRepo(ctx context.Context, repoDid syntax.DID) (*db.Repo, error) {
	repo, err := x.Db.GetRepoByDid(repoDid)
	if !errors.Is(err, sql.ErrNoRows) || x.Repos == nil {
		return repo, err
	}
	if _, ok := x.unknownRepos().Get(repoDid); ok {
		return nil, sql.ErrNoRows
	}
	if err := x.Repos.RefreshRepo(ctx, repoDid); err != nil {
		if !errors.Is(err, knotclient.ErrNoKnot) {
			return nil, fmt.Errorf("reading %s from its knot: %w", repoDid, err)
		}
		x.Logger.WarnContext(ctx, "an unknown repo has no knot", "repo", repoDid, "err", err)
	}
	repo, err = x.Db.GetRepoByDid(repoDid)
	if errors.Is(err, sql.ErrNoRows) {
		x.unknownRepos().Add(repoDid, struct{}{})
	}
	return repo, err
}
