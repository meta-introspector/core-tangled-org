package xrpc

import (
	"context"
	"errors"
	"net/http"
	"path"
	"slices"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/websocket"
	"tangled.org/core/spindle/observability"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

// browsers can't set websocket headers and urls end up in logs. the token rides in the subprotocol
const TokenProtocol = "tangled.token"

// no repo has this did, refused reads ask about it to get an unknown repo's answer
const unknownRepo = "did:web:invalid"

type privateReaderKey struct{}

// pipeline ids are guessable tids. private repos need a read token the knot minted for this repo and method
func (x *Xrpc) privateReads(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Cache-Control", "private, no-store")
		repo, err := syntax.ParseDID(r.URL.Query().Get("repo"))
		if err != nil {
			next.ServeHTTP(w, r)
			return
		}
		privacy, err := x.Db.RepoPrivacy(r.Context(), repo)
		if err != nil {
			x.Logger.ErrorContext(r.Context(), "checking whether a repo is private", "repo", repo, "err", err)
			writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
			return
		}
		observability.SetRequestVisibility(r.Context(), observability.VisibilityFromPrivate(privacy))
		if privacy == nil || !*privacy {
			next.ServeHTTP(w, r)
			return
		}

		if actor, err := x.repoReadController(r, repo); err != nil {
			// any error of our own here would show the repo is private
			r = r.Clone(r.Context())
			q := r.URL.Query()
			q.Set("repo", unknownRepo)
			r.URL.RawQuery = q.Encode()
		} else {
			r = r.WithContext(context.WithValue(r.Context(), privateReaderKey{}, actor))
		}
		next.ServeHTTP(w, r)
	})
}

func (x *Xrpc) canReadPrivateHistory(r *http.Request, repo syntax.DID) bool {
	ctx := r.Context()
	actor, verified := ctx.Value(privateReaderKey{}).(syntax.DID)
	if !verified {
		// once the repo is public anyone can mint its read token, so it proves nothing about membership
		actor, _ = x.repoReadController(r, repo)
	}
	if actor == "" {
		return false
	}
	stored, err := x.Db.GetRepoByDid(repo)
	if err != nil {
		return false
	}
	allowed, err := x.privateMember(ctx, actor, stored)
	return err == nil && allowed
}

func (x *Xrpc) repoReadController(r *http.Request, repo syntax.DID) (syntax.DID, error) {
	token := tokenOf(r)
	if claimed, ok := serviceauth.ClaimedIssuer(token); !ok || claimed != repo || x.ServiceAuth == nil {
		return "", errors.New("no read token for this repo")
	}
	lxm, err := syntax.ParseNSID(path.Base(r.URL.Path))
	if err != nil {
		return "", err
	}
	issuer, controller, err := x.ServiceAuth.VerifyHeldController(r.Context(), token, lxm)
	if err != nil {
		return "", err
	}
	if issuer != repo {
		return "", errors.New("token is for another repo")
	}
	return controller, nil
}

func tokenOf(r *http.Request) string {
	if token, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer "); ok && token != "" {
		return token
	}
	offered := websocket.Subprotocols(r)
	if i := slices.Index(offered, TokenProtocol); i >= 0 && i+1 < len(offered) {
		return offered[i+1]
	}
	return ""
}
