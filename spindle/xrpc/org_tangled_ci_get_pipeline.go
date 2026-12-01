package xrpc

import (
	"database/sql"
	"fmt"
	"net/http"
	"tangled.org/core/api/org_tangled"

	"tangled.org/core/spindle/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiGetPipeline(w http.ResponseWriter, r *http.Request) {
	grant, ok := x.readGrant(w, r, org_tangled.CiGetPipelineNSID)
	if !ok {
		return
	}
	pipeline := r.URL.Query().Get("pipeline")
	if pipeline == "" {
		writeError(w, invalidRequest(fmt.Errorf("pipeline is required")), http.StatusBadRequest)
		return
	}
	p, err := x.Access.Pipeline(r.Context(), grant, models.PipelineId(pipeline))
	if writeRepoAccessError(w, err) {
		return
	}
	if err != nil {
		if err == sql.ErrNoRows {
			writeError(w, pipelineNotFound(err), http.StatusNotFound)
			return
		}
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	out, err := toOrgPipeline(p)
	if err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	x.writeResponse(w, r, http.StatusOK, out)
}
