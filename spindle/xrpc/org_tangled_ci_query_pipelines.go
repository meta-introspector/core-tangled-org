package xrpc

import (
	"fmt"
	"net/http"
	"strconv"

	"tangled.org/core/api/org_tangled"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiQueryPipelines(w http.ResponseWriter, r *http.Request) {
	fail := func(err error) {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
	}
	q := r.URL.Query()
	repo, xerr, ok := x.resolveKnownRepoDid(q.Get("repo"))
	if !ok {
		writeKnownRepoError(w, xerr)
		return
	}
	limit := 50
	if value := q.Get("limit"); value != "" {
		parsed, err := strconv.Atoi(value)
		if err != nil || parsed < 1 || parsed > 250 {
			fail(fmt.Errorf("limit must be between 1 and 250"))
			return
		}
		limit = parsed
	}
	cursor := q.Get("cursor")
	pipelines, nextCursor, total, err := x.Db.QueryPipelines(r.Context(), repo.String(), q["commits"], cursor, normalizeOrgTriggerKinds(q["triggers"]), limit, x.canReadPrivateHistory(r, repo))
	if err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	x.includePipelineVisibility(r.Context(), pipelines...)
	orgPipelines := x.toOrgPipelines(r.Context(), pipelines)
	out := org_tangled.CiQueryPipelines_Output{Pipelines: orgPipelines, Total: total}
	if nextCursor != "" {
		out.Cursor = &nextCursor
	}
	x.writeResponse(w, r, http.StatusOK, out)
}
