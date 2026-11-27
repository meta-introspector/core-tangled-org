package xrpc

import (
	"net/http"
	"time"

	"tangled.org/core/api/org_tangled"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) handleOrgTangledSecretListSecrets(w http.ResponseWriter, r *http.Request) {
	grant, ok := x.settingsGrant(w, r, r.URL.Query().Get("repo"), org_tangled.SecretListSecretsNSID)
	if !ok {
		return
	}
	locked, err := x.Access.Secrets(r.Context(), grant)
	if writeRepoAccessError(w, err) {
		return
	}
	if err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	out := org_tangled.SecretListSecrets_Output{Secrets: make([]*org_tangled.SecretListSecrets_Secret, 0, len(locked))}
	for _, secret := range locked {
		out.Secrets = append(out.Secrets, &org_tangled.SecretListSecrets_Secret{
			CreatedAt: secret.CreatedAt.Format(time.RFC3339), CreatedBy: secret.CreatedBy.String(), Key: secret.Key,
		})
	}
	x.writeResponse(w, r, http.StatusOK, out)
}
