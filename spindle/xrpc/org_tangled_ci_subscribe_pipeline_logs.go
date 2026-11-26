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
	repo, xerr, ok := repoDidOf(r.URL.Query().Get("repo"))
	if !ok {
		writeRepoRequestError(w, xerr)
		return
	}
	pipeline := r.URL.Query().Get("pipeline")
	pipelineID := models.PipelineId(pipeline)
	stored, err := x.repoPipeline(r.Context(), repo, pipelineID, x.canReadPrivateHistory(r, repo))
	if err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			writeError(w, pipelineNotFound(err), http.StatusNotFound)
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
