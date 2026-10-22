package xrpc

import (
	"bytes"
	"context"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/secrets"
)

func TestAddSecretRefusesAKeyThatIsNotAnIdentifier(t *testing.T) {
	actor := syntax.DID("did:plc:keyvalidator")
	repo := syntax.DID("did:plc:keyvalidationrepo")
	x, _ := newSecretsXrpc(t, actor, repo)

	for _, key := range []string{"not a key!", "key with spaces", "has-dash", "1starts_with_digit", "dotted.key"} {
		body := mustJSON(t, org_tangled.SecretAddSecret_Input{Repo: repo.String(), Key: key, Value: "value"})
		r := httptest.NewRequest(http.MethodPost, "/", bytes.NewReader(body))
		r = withActor(r, actor)
		w := httptest.NewRecorder()
		x.handleOrgTangledSecretAddSecret(w, r)
		if w.Code != http.StatusBadRequest {
			t.Errorf("key %q answered %d, want 400", key, w.Code)
		}
	}
	stored, err := x.Vault.GetSecretsLocked(context.Background(), secrets.RepoIdentifier(repo.String()))
	if err != nil || len(stored) != 0 {
		t.Fatalf("refused keys left %d secrets behind (%v)", len(stored), err)
	}
}
