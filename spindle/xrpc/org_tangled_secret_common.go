package xrpc

import (
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	maxSecretKeyLen   = 50
	maxSecretValueLen = 4096
)

func validateOrgSecretKey(key string) error {
	if len(key) < 1 || len(key) > maxSecretKeyLen {
		return fmt.Errorf("secret key length must be between 1 and %d", maxSecretKeyLen)
	}
	return nil
}

func (x *Xrpc) authorizeOrgSecretRepo(w http.ResponseWriter, r *http.Request, repo string) (syntax.DID, syntax.DID, bool) {
	repoDid, xerr, ok := repoDidOf(repo)
	if !ok {
		writeRepoRequestError(w, xerr)
		return "", "", false
	}
	if xerr, ok := x.authorizeRepoPrincipal(r, repoDid, x.secretsCheck); !ok {
		writeRepoRequestError(w, xerr)
		return "", "", false
	}
	attribution, ok := serviceauth.Attribution(r, repoDid)
	if !ok {
		writeRepoRequestError(w, xrpcerr.MissingActorDidError)
		return "", "", false
	}
	return attribution, repoDid, true
}
