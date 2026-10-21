package xrpc

import (
	"fmt"
	"net/http"
	"strconv"

	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/models"
	pipelinecodec "tangled.org/core/spindle/pipeline"
	xrpcerr "tangled.org/core/xrpc/errors"
)

// a bigger limit gets capped here, and the cursor fetches the rest
const maxPipelinePage = 250

func (x *Xrpc) HandleCiQueryPipelines(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError, status int) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, status)
	}

	repo := r.URL.Query().Get("repo")
	if repo == "" {
		fail(xrpcerr.GenericError(fmt.Errorf("missing repo parameter")), http.StatusBadRequest)
		return
	}

	commits := r.URL.Query()["commits"]
	cursor := r.URL.Query().Get("cursor")
	kinds := r.URL.Query()["kinds"]
	limitStr := r.URL.Query().Get("limit")

	limit := 30
	if limitStr != "" {
		if val, err := strconv.Atoi(limitStr); err == nil && val > 0 {
			limit = min(val, maxPipelinePage)
		}
	}

	records, nextCursor, total, err := x.Db.QueryPipelines(r.Context(), repo, commits, cursor, kinds, limit)
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	pipelines := make([]*tangled.CiPipeline, 0, len(records))
	for _, record := range records {
		pipelines = append(pipelines, pipelinecodec.ToTangled(record))
	}

	output := tangled.CiQueryPipelines_Output{
		Pipelines: pipelines,
		Total:     total,
	}
	if nextCursor != "" {
		output.Cursor = &nextCursor
	}

	if err := writeJson(w, http.StatusOK, output); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
	}
}

func (x *Xrpc) HandleCiGetPipeline(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError, status int) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, status)
	}

	pipeline := r.URL.Query().Get("pipeline")
	if pipeline == "" {
		fail(xrpcerr.GenericError(fmt.Errorf("missing pipeline parameter")), http.StatusBadRequest)
		return
	}

	record, err := x.Db.GetPipeline(r.Context(), models.PipelineId(pipeline))
	if err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	if err := writeJson(w, http.StatusOK, pipelinecodec.ToTangled(record)); err != nil {
		fail(xrpcerr.GenericError(err), http.StatusInternalServerError)
	}
}
