package xrpc

import (
	"encoding/json"
	"errors"
	"net/http"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/secrets"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledSecretRemoveSecret(w http.ResponseWriter, r *http.Request) {
	var input org_tangled.SecretRemoveSecret_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
		return
	}
	if err := validateOrgSecretKey(input.Key); err != nil {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
		return
	}
	grant, ok := x.settingsGrant(w, r, input.Repo, org_tangled.SecretRemoveSecretNSID)
	if !ok {
		return
	}
	err := x.Access.RemoveSecret(r.Context(), grant, input.Key)
	if writeRepoAccessError(w, err) {
		return
	}
	if err != nil {
		switch {
		case errors.Is(err, secrets.ErrInvalidKeyIdent):
			writeError(w, invalidRequest(err), http.StatusBadRequest)
		case errors.Is(err, secrets.ErrKeyNotFound):
			writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("SecretNotFound"), xrpcerr.WithError(err)), http.StatusNotFound)
		default:
			writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		}
		return
	}
	w.WriteHeader(http.StatusOK)
}
