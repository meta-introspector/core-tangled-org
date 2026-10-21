package xrpc

import (
	"errors"
	"net/http"

	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) DescribeWorkflowDefinition(w http.ResponseWriter, r *http.Request) {
	l := x.Logger
	fail := func(e xrpcerr.XrpcError) {
		l.ErrorContext(r.Context(), "failed", "kind", e.Tag, "error", e.Message)
		writeError(w, e, http.StatusBadRequest)
	}

	q := r.URL.Query()
	repoDid, xerr, ok := x.resolveKnownRepoDid(q.Get("repo"))
	if !ok {
		fail(xerr)
		return
	}

	sha := q.Get("sha")
	if err := requireSha(sha); err != nil {
		fail(invalidRequest(err))
		return
	}

	sourceRepoParam := q.Get("sourceRepo")
	sourceRepo, err := parseOptionalDID("sourceRepo", &sourceRepoParam)
	if err != nil {
		fail(invalidRequest(err))
		return
	}

	out, err := x.Trigger.DescribeWorkflowDefinition(r.Context(), repoDid, sha, sourceRepo)
	if errors.Is(err, ErrDefinitionsBusy) {
		writeError(w, xrpcerr.GenericError(err), http.StatusTooManyRequests)
		return
	}
	if err != nil {
		fail(xrpcerr.GenericError(err))
		return
	}

	if err := writeJson(w, http.StatusOK, out); err != nil {
		l.ErrorContext(r.Context(), "failed to write response", "err", err)
	}
}
