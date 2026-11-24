package xrpc

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/observability"
	xrpcerr "tangled.org/core/xrpc/errors"
)

type principalPath string

const (
	repoTokenPath principalPath = "repo-token"
	userTokenPath principalPath = "user-token"
)

type repoCheck func(ctx context.Context, actor, repo syntax.DID) (bool, error)

func (x *Xrpc) pushCheck(_ context.Context, actor, repo syntax.DID) (bool, error) {
	return x.Enforcer.IsPushAllowed(actor.String(), rbac.ThisServer, repo.String())
}

func (x *Xrpc) settingsCheck(_ context.Context, actor, repo syntax.DID) (bool, error) {
	return x.Enforcer.IsSettingsAllowed(actor.String(), rbac.ThisServer, repo.String())
}

func repoDidOf(raw string) (syntax.DID, xrpcerr.XrpcError, bool) {
	did, err := syntax.ParseDID(raw)
	if err != nil {
		return "", invalidRequest(fmt.Errorf("invalid repo DID %q: %w", raw, err)), false
	}
	return did, xrpcerr.XrpcError{}, true
}

func (x *Xrpc) authorizeRepoPrincipal(r *http.Request, repoDid syntax.DID, check repoCheck) (xrpcerr.XrpcError, bool) {
	actor, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		x.Logger.WarnContext(r.Context(), "No actor in its context: this request is rejected.", "repo", repoDid)
		return xrpcerr.MissingActorDidError, false
	}

	path := userTokenPath
	if actor == repoDid {
		path = repoTokenPath
	}

	repo, err := x.lookupRepo(r.Context(), repoDid)
	visibility := observability.RepoVisibility(r.Context(), x.Db, repoDid)
	if err != nil {
		if visibility == observability.VisibilityPrivate {
			observability.SetRequestVisibility(r.Context(), visibility)
		}
		return x.lookupRefusal(r, path, actor, repoDid, err), false
	}
	observability.SetRequestVisibility(r.Context(), visibility)

	if actor == repoDid {
		ban, err := x.Db.IsBanned(repoDid, repo.Owner)
		if err != nil {
			x.Logger.ErrorContext(r.Context(), "This request is rejected: ban lookup failed.", "authPath", path, "actor", actor, "repo", repoDid, "err", err)
			return xrpcerr.GenericError(err), false
		}
		if ban != nil {
			x.Logger.WarnContext(r.Context(), "This repo is banned on this spindle: repo token rejected.", "authPath", path, "actor", actor, "repo", repoDid)
			return xrpcerr.NewXrpcError(xrpcerr.WithTag("AccessControl"), xrpcerr.WithMessage("This repo is banned on this spindle.")), false
		}
	} else if allowed, err := check(r.Context(), actor, repoDid); err != nil {
		x.Logger.ErrorContext(r.Context(), "User token rejected: the access check failed.", "authPath", path, "actor", actor, "repo", repoDid, "err", err)
		return xrpcerr.GenericError(err), false
	} else if !allowed {
		x.Logger.WarnContext(r.Context(), "User token rejected: this actor has no access.", "authPath", path, "actor", actor, "repo", repoDid)
		private, err := x.Db.IsRepoPrivate(repoDid)
		if err != nil {
			return xrpcerr.GenericError(err), false
		}
		if private {
			return x.lookupRefusal(r, path, actor, repoDid, x.asIfMissing(r.Context(), repoDid)), false
		}
		return xrpcerr.AccessControlError(actor.String()), false
	}
	x.Logger.InfoContext(r.Context(), "Repo request authorized.", "authPath", path, "actor", actor, "repo", repoDid)
	return xrpcerr.XrpcError{}, true
}

func (x *Xrpc) lookupRefusal(r *http.Request, path principalPath, actor, repoDid syntax.DID, err error) xrpcerr.XrpcError {
	switch {
	case errors.Is(err, sql.ErrNoRows):
		x.Logger.WarnContext(r.Context(), "This repo isn't enrolled on this spindle: request rejected.", "authPath", path, "actor", actor, "repo", repoDid)
		return xrpcerr.RepoNotFoundError
	case errors.Is(err, errLookupBusy):
		x.Logger.WarnContext(r.Context(), "Too many unknown repos are being looked up: request rejected.", "authPath", path, "actor", actor, "repo", repoDid)
		return xrpcerr.XrpcError{Tag: "Busy", Message: err.Error()}
	default:
		x.Logger.ErrorContext(r.Context(), "Enrollment lookup failed; rejecting this request.", "authPath", path, "actor", actor, "repo", repoDid, "err", err)
		return xrpcerr.GenericError(err)
	}
}

func repoRequestStatus(xerr xrpcerr.XrpcError) int {
	status := http.StatusInternalServerError
	switch xerr.Tag {
	case "InvalidRequest":
		status = http.StatusBadRequest
	case "RepoNotFound", "PipelineNotFound":
		status = http.StatusNotFound
	case "MissingActorDid":
		status = http.StatusUnauthorized
	case "AccessControl":
		status = http.StatusForbidden
	case "Busy":
		status = http.StatusServiceUnavailable
	}
	return status
}

func writeRepoRequestError(w http.ResponseWriter, xerr xrpcerr.XrpcError) {
	writeError(w, xerr, repoRequestStatus(xerr))
}
