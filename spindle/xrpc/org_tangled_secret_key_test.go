package xrpc

import (
	"bytes"
	"context"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/secrets"
)

func TestAddSecretRefusesAKeyThatIsNotAnIdentifier(t *testing.T) {
	d, enforcer := newTestXrpcDB(t)
	actor := syntax.DID("did:plc:keyvalidator")
	repo := syntax.DID("did:plc:keyvalidationrepo")
	if err := d.AddRepo(db.Repo{Knot: "knot.test", Owner: actor, Rkey: "repo", RepoDid: repo}); err != nil {
		t.Fatal(err)
	}
	if err := enforcer.AddRepo(actor.String(), rbac.ThisServer, repo.String()); err != nil {
		t.Fatal(err)
	}
	vault, err := secrets.NewSQLiteManager(":memory:")
	if err != nil {
		t.Fatal(err)
	}
	_, knots := newFakeSecretsKnot(t, actor, repo)
	x := &Xrpc{Logger: slog.Default(), Db: d, Enforcer: enforcer, Vault: vault, Knots: knots}

	for _, key := range []string{"not a key!", "key with spaces", "has-dash", "1starts_with_digit", "dotted.key"} {
		body := mustJSON(t, org_tangled.SecretAddSecret_Input{Repo: repo.String(), Key: key, Value: "value"})
		r := httptest.NewRequest(http.MethodPost, "/", bytes.NewReader(body))
		r = r.WithContext(context.WithValue(r.Context(), ActorDid, actor))
		w := httptest.NewRecorder()
		x.handleOrgTangledSecretAddSecret(w, r)
		if w.Code != http.StatusBadRequest {
			t.Errorf("key %q answered %d, want 400", key, w.Code)
		}
	}
	stored, err := vault.GetSecretsLocked(context.Background(), secrets.RepoIdentifier(repo.String()))
	if err != nil || len(stored) != 0 {
		t.Fatalf("refused keys left %d secrets behind (%v)", len(stored), err)
	}
}
