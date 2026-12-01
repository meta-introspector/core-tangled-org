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

func (x *Xrpc) handleOrgTangledCiApprovePipeline(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeRepoRequestError(w, e)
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

	grant, ok := x.pushGrant(w, r, input.Repo, org_tangled.CiApprovePipelineNSID)
	if !ok {
		return
	}
	pipelineID := models.PipelineId(input.Pipeline)
	err := x.Access.Approve(r.Context(), grant, pipelineID)
	if writeRepoAccessError(w, err) {
		return
	}
	if errors.Is(err, sql.ErrNoRows) {
		writeError(w, pipelineNotFound(err), http.StatusNotFound)
		return
	}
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
	w.WriteHeader(http.StatusOK)
}
