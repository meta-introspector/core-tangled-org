package xrpc

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/observability"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiDeclareRepo(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	actorDid, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		writeError(w, xrpcerr.MissingActorDidError, http.StatusUnauthorized)
		return
	}
	var input org_tangled.CiDeclareRepo_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
		return
	}
	repoDid, err := syntax.ParseDID(input.Repo)
	if err != nil {
		writeError(w, invalidRequest(fmt.Errorf("repo: %w", err)), http.StatusBadRequest)
		return
	}

	err = x.Declarer.DeclareRepo(r.Context(), actorDid, repoDid)
	if err == nil {
		observability.SetRequestVisibility(r.Context(), observability.RepoVisibility(r.Context(), x.Db, repoDid))
	}
	switch {
	case errors.Is(err, knotclient.ErrNotFound), errors.Is(err, knotclient.ErrNoKnot), errors.Is(err, identity.ErrDIDNotFound):
		writeError(w, xrpcerr.RepoNotFoundError, http.StatusNotFound)
	case errors.Is(err, ErrOtherSpindle):
		writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("OtherSpindle"), xrpcerr.WithError(err)), http.StatusBadRequest)
	case err != nil:
		l.ErrorContext(r.Context(), "declaring a repo", "repo", repoDid, "actor", actorDid, "err", err)
		writeError(w, xrpcerr.GenericError(fmt.Errorf("declaring %s: %w", repoDid, err)), http.StatusInternalServerError)
	default:
		l.InfoContext(r.Context(), "repo declared", "repo", repoDid, "owner", actorDid)
		w.WriteHeader(http.StatusOK)
	}
}
