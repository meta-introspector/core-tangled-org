package xrpc

import (
	"database/sql"
	"errors"
	"fmt"
	"net/http"

	"tangled.org/core/spindle/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiSubscribePipelineLogs(w http.ResponseWriter, r *http.Request) {
	pipeline := r.URL.Query().Get("pipeline")
	pipelineID := models.PipelineId(pipeline)
	stored, err := x.Db.GetPipeline(r.Context(), pipelineID)
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("PipelineNotFound"), xrpcerr.WithError(err)), http.StatusNotFound)
			return
		}
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	unique, missing := knownWorkflows(stored.Workflows, r.URL.Query()["workflows"])
	if missing != "" {
		writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("WorkflowNotFound"), xrpcerr.WithError(fmt.Errorf("workflow %q is not part of pipeline %s", missing, pipeline))), http.StatusNotFound)
		return
	}
	x.handleSubscribeLogs(w, r, pipelineID, unique)
}
