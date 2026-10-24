package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiApprovePipeline(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeRepoRequestError(w, e)
	}

	actorDid, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		fail(xrpcerr.MissingActorDidError)
		return
	}

	var input org_tangled.CiApprovePipeline_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		fail(invalidRequest(err))
		return
	}
	if input.Pipeline == "" {
		fail(invalidRequest(fmt.Errorf("pipeline is required")))
		return
	}

	repoDid, xerr, ok := x.resolveOwnedRepo(r, input.Repo)
	if !ok {
		fail(xerr)
		return
	}
	pipelineId := models.PipelineId(input.Pipeline)
	// the actor is only authorized against input.Repo, so the pipeline has to belong to it
	p, err := x.Db.GetPipeline(r.Context(), pipelineId)
	if errors.Is(err, sql.ErrNoRows) {
		writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("PipelineNotFound"), xrpcerr.WithError(err)), http.StatusNotFound)
		return
	}
	if err != nil {
		fail(xrpcerr.GenericError(fmt.Errorf("failed to get pipeline: %w", err)))
		return
	}
	if p.RepoDID != repoDid.String() {
		fail(xrpcerr.AccessControlError(actorDid.String()))
		return
	}

	err = x.Trigger.ApprovePipeline(r.Context(), repoDid, pipelineId)
	switch {
	case errors.Is(err, db.ErrNotBlocked):
		writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("PipelineNotBlocked"), xrpcerr.WithError(err)), http.StatusBadRequest)
		return
	case errors.Is(err, db.ErrOwnerPaused):
		writeOwnerPaused(w)
		return
	case errors.Is(err, db.ErrBannedSubject):
		fail(xrpcerr.NewXrpcError(xrpcerr.WithTag("AccessControl"), xrpcerr.WithMessage("This repo is banned on this spindle.")))
		return
	case err != nil:
		fail(xrpcerr.GenericError(fmt.Errorf("failed to approve pipeline: %w", err)))
		return
	}
	l.InfoContext(r.Context(), "pipeline approved", "pipeline", pipelineId, "actor", actorDid)
	w.WriteHeader(http.StatusOK)
}
