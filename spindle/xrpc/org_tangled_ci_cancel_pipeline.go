package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiCancelPipeline(w http.ResponseWriter, r *http.Request) {
	var input org_tangled.CiCancelPipeline_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeRepoRequestError(w, invalidRequest(err))
		return
	}
	if input.Pipeline == "" {
		writeRepoRequestError(w, invalidRequest(fmt.Errorf("pipeline is required")))
		return
	}
	grant, ok := x.pushGrant(w, r, input.Repo, org_tangled.CiCancelPipelineNSID)
	if !ok {
		return
	}
	err := x.Access.Cancel(r.Context(), grant, models.PipelineId(input.Pipeline), input.Workflows)
	switch {
	case writeRepoAccessError(w, err):
	case errors.Is(err, sql.ErrNoRows):
		writeRepoRequestError(w, pipelineNotFound(err))
	case err != nil:
		writeRepoRequestError(w, xrpcerr.GenericError(err))
	default:
		w.WriteHeader(http.StatusOK)
	}
}
