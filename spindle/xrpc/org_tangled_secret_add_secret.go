package xrpc

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"time"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/secrets"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledSecretAddSecret(w http.ResponseWriter, r *http.Request) {
	var input org_tangled.SecretAddSecret_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
		return
	}
	if err := validateOrgSecretKey(input.Key); err != nil {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
		return
	}
	// keys end up as env var names in workflows
	if err := secrets.ValidateKey(input.Key); err != nil {
		writeError(w, invalidRequest(err), http.StatusBadRequest)
		return
	}
	if len(input.Value) < 1 || len(input.Value) > maxSecretValueLen {
		writeError(w, invalidRequest(fmt.Errorf("secret value length must be between 1 and %d", maxSecretValueLen)), http.StatusBadRequest)
		return
	}
	actor, repo, ok := x.authorizeOrgSecretRepo(w, r, input.Repo)
	if !ok {
		return
	}
	if err := x.Vault.AddSecret(r.Context(), secrets.UnlockedSecret{
		Repo: secrets.RepoIdentifier(repo.String()), Key: input.Key, Value: input.Value,
		CreatedAt: time.Now(), CreatedBy: actor,
	}); err != nil {
		switch {
		case errors.Is(err, secrets.ErrInvalidKeyIdent):
			writeError(w, invalidRequest(err), http.StatusBadRequest)
		case errors.Is(err, secrets.ErrKeyAlreadyPresent):
			writeError(w, xrpcerr.NewXrpcError(xrpcerr.WithTag("SecretAlreadyExists"), xrpcerr.WithError(err)), http.StatusConflict)
		default:
			writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		}
		return
	}
	w.WriteHeader(http.StatusOK)
}
