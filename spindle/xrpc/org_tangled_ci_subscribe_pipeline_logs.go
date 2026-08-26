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
	workflows := r.URL.Query()["workflows"]
	if len(workflows) != 0 {
		known := make(map[string]struct{}, len(stored.Workflows))
		for _, workflow := range stored.Workflows {
			if workflow != nil {
				known[workflow.Name] = struct{}{}
			}
		}
		for _, workflow := range workflows {
			if _, ok := known[workflow]; !ok {
				writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("WorkflowNotFound"), xrpcerr.WithError(fmt.Errorf("workflow %q is not part of pipeline %s", workflow, pipeline))), http.StatusNotFound)
				return
			}
		}
	}
	x.handleSubscribeLogs(w, r, pipelineID, workflows)
}
