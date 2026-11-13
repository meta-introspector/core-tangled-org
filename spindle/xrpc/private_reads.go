package xrpc

import (
	"errors"
	"net/http"
	"path"
	"slices"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/websocket"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

// browsers can't set websocket headers and urls end up in logs. the token rides in the subprotocol
const TokenProtocol = "tangled.token"

// no repo has this did, refused reads ask about it to get an unknown repo's answer
const unknownRepo = "did:web:invalid"

// pipeline ids are guessable tids. private repos need a read token the knot minted for this repo and method
func (x *Xrpc) privateReads(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		repo, err := syntax.ParseDID(r.URL.Query().Get("repo"))
		if err != nil {
			next.ServeHTTP(w, r)
			return
		}
		private, err := x.Db.IsRepoPrivate(repo)
		if err != nil {
			x.Logger.ErrorContext(r.Context(), "checking whether a repo is private", "repo", repo, "err", err)
			writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
			return
		}
		if !private {
			next.ServeHTTP(w, r)
			return
		}

		err = x.verifyReader(r, repo)
		if errors.Is(err, serviceauth.ErrIssuerUnreachable) {
			writeError(w, xrpcerr.GenericError(err), http.StatusServiceUnavailable)
			return
		}
		if err != nil {
			// any error of our own here would show the repo is private
			r = r.Clone(r.Context())
			q := r.URL.Query()
			q.Set("repo", unknownRepo)
			r.URL.RawQuery = q.Encode()
		}
		next.ServeHTTP(w, r)
	})
}

// claimed issuer first, or an unresolvable issuer gets a 503 that shows the repo exists
func (x *Xrpc) verifyReader(r *http.Request, repo syntax.DID) error {
	token := tokenOf(r)
	if claimed, ok := serviceauth.ClaimedIssuer(token); !ok || claimed != repo || x.ServiceAuth == nil {
		return errors.New("no read token for this repo")
	}
	lxm, err := syntax.ParseNSID(path.Base(r.URL.Path))
	if err != nil {
		return err
	}
	issuer, err := x.ServiceAuth.Verify(r.Context(), token, lxm)
	if err == nil && issuer != repo {
		return errors.New("token is for another repo")
	}
	return err
}

func tokenOf(r *http.Request) string {
	if token := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer "); token != "" {
		return token
	}
	offered := websocket.Subprotocols(r)
	if i := slices.Index(offered, TokenProtocol); i >= 0 && i+1 < len(offered) {
		return offered[i+1]
	}
	return ""
}
