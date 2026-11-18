package xrpc

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/http"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/hashicorp/golang-lru/v2/expirable"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	xrpcerr "tangled.org/core/xrpc/errors"
)

const (
	unknownRepoTTL = time.Minute
	// anyone can ask for a fake repo, so the map needs a cap
	unknownRepoMax = 4096
	// each unknown did costs a knot read and a pds read
	lookupSlots = 2
)

var errLookupBusy = errors.New("too many unknown repos being looked up")

type RepoRefresher interface {
	RefreshRepo(ctx context.Context, repoDid syntax.DID) error
}

// without this, every bogus did makes spindle ask a knot
func (x *Xrpc) unknownRepos() *expirable.LRU[syntax.DID, struct{}] {
	x.initLookups()
	return x.unknown
}

func (x *Xrpc) initLookups() {
	x.unknownOnce.Do(func() {
		x.unknown = expirable.NewLRU[syntax.DID, struct{}](unknownRepoMax, nil, unknownRepoTTL)
		x.lookups = make(chan struct{}, lookupSlots)
	})
}

// the web can create a repo before its event reaches us, so ask the knot
func (x *Xrpc) lookupRepo(ctx context.Context, repoDid syntax.DID) (*db.Repo, error) {
	repo, err := x.Db.GetRepoByDid(repoDid)
	if !errors.Is(err, sql.ErrNoRows) || x.Repos == nil {
		return repo, err
	}
	if err := x.askKnot(ctx, repoDid); err != nil {
		return nil, err
	}
	repo, err = x.Db.GetRepoByDid(repoDid)
	if errors.Is(err, sql.ErrNoRows) {
		x.unknownRepos().Add(repoDid, struct{}{})
	}
	return repo, err
}

func (x *Xrpc) askKnot(ctx context.Context, repoDid syntax.DID) error {
	if _, ok := x.unknownRepos().Get(repoDid); ok {
		return sql.ErrNoRows
	}
	select {
	case x.lookups <- struct{}{}:
		defer func() { <-x.lookups }()
	default:
		return errLookupBusy
	}
	if err := x.Repos.RefreshRepo(ctx, repoDid); err != nil {
		if !errors.Is(err, knotclient.ErrNoKnot) {
			return fmt.Errorf("reading %s from its knot: %w", repoDid, err)
		}
		x.Logger.WarnContext(ctx, "an unknown repo has no knot", "repo", repoDid, "err", err)
	}
	return nil
}

// hits the knot and unknown cache like a missing repo to match 503s and lookup timing
func (x *Xrpc) asIfMissing(ctx context.Context, repoDid syntax.DID) error {
	if x.Repos == nil {
		return sql.ErrNoRows
	}
	if err := x.askKnot(ctx, repoDid); err != nil {
		return err
	}
	x.unknownRepos().Add(repoDid, struct{}{})
	return sql.ErrNoRows
}

func (x *Xrpc) resolveOwnedRepo(r *http.Request, repoDidStr string) (syntax.DID, xrpcerr.XrpcError, bool) {
	repoDid, xerr, ok := repoDidOf(repoDidStr)
	if !ok {
		return "", xerr, false
	}

	if xerr, ok := x.authorizeRepoPrincipal(r, repoDid, x.pushCheck); !ok {
		return "", xerr, false
	}

	return repoDid, xrpcerr.XrpcError{}, true
}

func writeKnownRepoError(w http.ResponseWriter, xerr xrpcerr.XrpcError) {
	status := http.StatusInternalServerError
	switch xerr.Tag {
	case "InvalidRequest":
		status = http.StatusBadRequest
	case "RepoNotFound":
		status = http.StatusNotFound
	}
	writeError(w, xerr, status)
}

func (x *Xrpc) resolveKnownRepoDid(repoDidStr string) (syntax.DID, xrpcerr.XrpcError, bool) {
	repoDid, xerr, ok := repoDidOf(repoDidStr)
	if !ok {
		return "", xerr, false
	}

	if _, err := x.Db.GetRepoByDid(repoDid); err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return "", xrpcerr.RepoNotFoundError, false
		}
		return "", xrpcerr.GenericError(err), false
	}

	return repoDid, xrpcerr.XrpcError{}, true
}
