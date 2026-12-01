package xrpc

import (
	"encoding/json"
	"errors"
	"net/http"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/internal/repoaccess"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledCiDeclareRepo(w http.ResponseWriter, r *http.Request) {
	var input org_tangled.CiDeclareRepo_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeRepoRequestError(w, invalidRequest(err))
		return
	}
	did, xerr, ok := repoDidOf(input.Repo)
	if !ok {
		writeRepoRequestError(w, xerr)
		return
	}
	err := x.Access.Declare(r.Context(), did, requestPrincipal(r))
	if errors.Is(err, ErrOwnerPaused) {
		writeOwnerPaused(w)
		return
	}
	if errors.Is(err, repoaccess.ErrDeclarationUnavailable) {
		writeError(w, xrpcerr.GenericError(err), http.StatusServiceUnavailable)
		return
	}
	if errors.Is(err, repoaccess.ErrOtherSpindle) {
		writeError(w, xrpcerr.XrpcError{Tag: "OtherSpindle", Message: "the repo names another spindle"}, http.StatusBadRequest)
		return
	}
	if writeRepoAccessError(w, err) {
		return
	}
	if err != nil {
		writeRepoRequestError(w, xrpcerr.GenericError(err))
		return
	}
	w.WriteHeader(http.StatusOK)
}
