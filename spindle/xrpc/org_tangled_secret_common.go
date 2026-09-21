package xrpc

import (
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/rbac"
	xrpcerr "tangled.org/core/xrpc/errors"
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
	actor, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusUnauthorized)
		return "", "", false
	}
	repoDid, xerr, ok := x.resolveKnownRepoDid(repo)
	if !ok {
		writeKnownRepoError(w, xerr)
		return "", "", false
	}
	allowed, err := x.Enforcer.IsSettingsAllowed(actor.String(), rbac.ThisServer, repoDid.String())
	if err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return "", "", false
	}
	if !allowed {
		writeError(w, xrpcerr.AccessControlError(actor.String()), http.StatusUnauthorized)
		return "", "", false
	}
	return actor, repoDid, true
}
