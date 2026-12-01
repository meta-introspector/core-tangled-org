package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiRetryPipeline(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeRepoRequestError(w, e)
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

	grant, ok := x.pushGrant(w, r, input.Repo, org_tangled.CiRetryPipelineNSID)
	if !ok {
		return
	}
	pipelineID := models.PipelineId(input.Pipeline)
	retryId, err := x.Access.Retry(r.Context(), grant, pipelineID, input.Workflows)
	if writeRepoAccessError(w, err) {
		return
	}
	if errors.Is(err, sql.ErrNoRows) {
		writeError(w, pipelineNotFound(err), http.StatusNotFound)
		return
	}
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
	x.writeResponse(w, r, http.StatusOK, org_tangled.CiRetryPipeline_Output{Pipeline: retryId.String()})
}
