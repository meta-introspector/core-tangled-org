package xrpc

import (
	"database/sql"
	"errors"
	"fmt"
	"net/http"
	"tangled.org/core/api/org_tangled"

	"tangled.org/core/spindle/models"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiSubscribePipelineLogs(w http.ResponseWriter, r *http.Request) {
	grant, ok := x.readGrant(w, r, org_tangled.CiSubscribePipelineLogsNSID)
	if !ok {
		return
	}
	pipeline := r.URL.Query().Get("pipeline")
	pipelineID := models.PipelineId(pipeline)
	logs, names, err := x.Access.PrepareLogs(r.Context(), grant, pipelineID)
	if writeRepoAccessError(w, err) {
		return
	}
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			writeError(w, pipelineNotFound(err), http.StatusNotFound)
			return
		}
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	unique, missing := knownWorkflows(names, r.URL.Query()["workflows"])
	if missing != "" {
		writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("WorkflowNotFound"), xrpcerr.WithError(fmt.Errorf("workflow %q is not part of pipeline %s", missing, pipeline))), http.StatusNotFound)
		return
	}
	if len(unique) == 0 {
		unique = names
	}
	x.handleSubscribeLogs(w, r, grant, logs, pipelineID, unique)
}
