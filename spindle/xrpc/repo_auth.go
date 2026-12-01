package xrpc

import (
	"errors"
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/internal/repoaccess"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

func repoDidOf(raw string) (syntax.DID, xrpcerr.XrpcError, bool) {
	did, err := syntax.ParseDID(raw)
	if err != nil {
		return "", invalidRequest(fmt.Errorf("invalid repo DID %q: %w", raw, err)), false
	}
	return did, xrpcerr.XrpcError{}, true
}

func writeRepoRequestError(w http.ResponseWriter, e xrpcerr.XrpcError) {
	status := http.StatusInternalServerError
	switch e.Tag {
	case "InvalidRequest":
		status = http.StatusBadRequest
	case "RepoNotFound", "PipelineNotFound":
		status = http.StatusNotFound
	case "MissingActorDid":
		status = http.StatusUnauthorized
	case "AccessControl":
		status = http.StatusForbidden
	}
	writeError(w, e, status)
}

func writeAuthorityUnavailable(w http.ResponseWriter) {
	writeError(w, xrpcerr.XrpcError{Tag: "AuthorityUnavailable", Message: "repo authority temporarily unavailable"}, http.StatusServiceUnavailable)
}

func writeRepoAccessError(w http.ResponseWriter, err error) bool {
	switch {
	case errors.Is(err, repoaccess.ErrPublicUnavailable):
		writeAuthorityUnavailable(w)
	case errors.Is(err, repoaccess.ErrRefused):
		writeError(w, xrpcerr.RepoNotFoundError, http.StatusNotFound)
	case errors.Is(err, repoaccess.ErrPublicDenied):
		writeError(w, xrpcerr.XrpcError{Tag: "AccessControl", Message: "access denied"}, http.StatusForbidden)
	default:
		return false
	}
	return true
}

func requestPrincipal(r *http.Request) repoaccess.Principal {
	return repoaccess.VerifiedPrincipal(serviceauth.VerifiedFromContext(r.Context()))
}

func (x *Xrpc) pushGrant(w http.ResponseWriter, r *http.Request, raw string, method syntax.NSID) (repoaccess.PushGrant, bool) {
	did, xerr, ok := repoDidOf(raw)
	if !ok {
		writeRepoRequestError(w, xerr)
		return repoaccess.PushGrant{}, false
	}
	g, err := x.Access.Push(r.Context(), did, requestPrincipal(r), method)
	if err != nil {
		writeRepoAccessError(w, err)
		return repoaccess.PushGrant{}, false
	}
	return g, true
}

func (x *Xrpc) settingsGrant(w http.ResponseWriter, r *http.Request, raw string, method syntax.NSID) (repoaccess.SettingsGrant, bool) {
	did, xerr, ok := repoDidOf(raw)
	if !ok {
		writeRepoRequestError(w, xerr)
		return repoaccess.SettingsGrant{}, false
	}
	g, err := x.Access.Settings(r.Context(), did, requestPrincipal(r), method)
	if err != nil {
		writeRepoAccessError(w, err)
		return repoaccess.SettingsGrant{}, false
	}
	return g, true
}
