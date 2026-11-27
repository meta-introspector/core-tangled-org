package xrpc

import (
	"encoding/json"
	"net/http"

	"tangled.org/core/api/org_tangled"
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
	if writeRepoAccessError(w, err) {
		return
	}
	if err != nil {
		writeRepoRequestError(w, xrpcerr.GenericError(err))
		return
	}
	w.WriteHeader(http.StatusOK)
}
