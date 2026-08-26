package xrpc

import (
	"database/sql"
	"fmt"
	"net/http"

	"tangled.org/core/spindle/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiGetPipeline(w http.ResponseWriter, r *http.Request) {
	pipeline := r.URL.Query().Get("pipeline")
	if pipeline == "" {
		writeError(w, invalidRequest(fmt.Errorf("pipeline is required")), http.StatusBadRequest)
		return
	}
	p, err := x.Db.GetPipeline(r.Context(), models.PipelineId(pipeline))
	if err != nil {
		if err == sql.ErrNoRows {
			writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("PipelineNotFound"), xrpcerr.WithError(err)), http.StatusNotFound)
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
