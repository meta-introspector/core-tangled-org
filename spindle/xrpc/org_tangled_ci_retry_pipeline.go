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
	"tangled.org/core/xrpc/serviceauth"
)

func (x *Xrpc) handleOrgTangledCiRetryPipeline(w http.ResponseWriter, r *http.Request) {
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

	var input org_tangled.CiRetryPipeline_Input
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
	attribution, ok := serviceauth.Attribution(r, repoDid)
	if !ok {
		fail(xrpcerr.MissingActorDidError)
		return
	}

	retryId, err := x.Trigger.RetryPipeline(r.Context(), attribution, repoDid, pipelineId, input.Workflows)
	switch {
	case errors.Is(err, ErrNotRetryable):
		writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("PipelineNotRetryable"), xrpcerr.WithError(err)), http.StatusBadRequest)
		return
	case errors.Is(err, ErrNoMatchingWorkflows):
		fail(invalidRequest(err))
		return
	case errors.Is(err, db.ErrOwnerPaused):
		writeOwnerPaused(w)
		return
	case errors.Is(err, db.ErrBannedSubject):
		fail(xrpcerr.NewXrpcError(xrpcerr.WithTag("AccessControl"), xrpcerr.WithMessage("This repo is banned on this spindle.")))
		return
	case err != nil:
		fail(xrpcerr.GenericError(fmt.Errorf("failed to retry pipeline: %w", err)))
		return
	}
	l.InfoContext(r.Context(), "pipeline retried", "pipeline", pipelineId, "retry", retryId, "actor", attribution)
	x.writeResponse(w, r, http.StatusOK, org_tangled.CiRetryPipeline_Output{Pipeline: retryId.String()})
}
