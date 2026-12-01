package spindle

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/tapc"
)

func (e *ensureEnv) privateManifest(spindle string) {
	m := manifestRecord(testOwner, "secret", spindle)
	private := "private"
	m.Visibility = &private
	e.knot.put(testRepoDid, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, m)
}

func TestAPrivateRepoIsServedOnlyOnceItsOwnerDeclaredIt(t *testing.T) {
	env := newEnsureEnv(t)
	env.privateManifest(env.spindleDid())
	// a pds declaration is public, it doesn't count for a private repo
	env.knot.declare(testOwner, "secret", testRepoDid)
	if env.ensure(t) != nil {
		t.Fatal("served a private repo its owner never declared to us")
	}

	ctx := context.Background()
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	pub, err := key.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	dir := env.s.res.Directory().(*identity.MockDirectory)
	for _, actor := range []syntax.DID{testOwner, testNewOwner} {
		ident, err := dir.LookupDID(ctx, actor)
		if err != nil {
			t.Fatal(err)
		}
		ident.Keys = map[string]identity.VerificationMethod{
			"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
		}
		dir.Insert(*ident)
	}
	router := env.s.XrpcRouter()
	declare := func(actor, repo syntax.DID) *httptest.ResponseRecorder {
		t.Helper()
		method := syntax.NSID(org_tangled.CiDeclareRepoNSID)
		token, err := auth.SignServiceAuth(actor, env.spindleDid(), time.Minute, &method, key)
		if err != nil {
			t.Fatal(err)
		}
		body, err := json.Marshal(org_tangled.CiDeclareRepo_Input{Repo: repo.String()})
		if err != nil {
			t.Fatal(err)
		}
		r := httptest.NewRequest(http.MethodPost, "/"+method.String(), bytes.NewReader(body))
		r.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		return w
	}

	const absent = syntax.DID("did:plc:absentdeclaration")
	missing := declare(testNewOwner, absent)
	var answer struct{ Error string }
	if err := json.Unmarshal(missing.Body.Bytes(), &answer); err != nil || missing.Code != http.StatusNotFound || answer.Error != "RepoNotFound" {
		t.Fatalf("absent repo declaration = %d %q, want 404 RepoNotFound", missing.Code, missing.Body)
	}
	assertUndeclared := func() {
		t.Helper()
		if declarer, err := env.s.db.RepoDeclarer(testRepoDid); err != nil || declarer != "" {
			t.Fatalf("refused declaration stored %q (%v), want none", declarer, err)
		}
		env.wantNoRows(t)
	}
	const otherSpindle = "did:web:other.spindle.example"
	for _, spindle := range []string{env.spindleDid(), otherSpindle} {
		env.privateManifest(spindle)
		got := declare(testNewOwner, testRepoDid)
		if got.Code != missing.Code || got.Body.String() != missing.Body.String() {
			t.Fatalf("non-owner declaration for %s = %d %q, want the absent response", spindle, got.Code, got.Body)
		}
		assertUndeclared()
	}
	other := declare(testOwner, testRepoDid)
	if other.Code != http.StatusBadRequest || !strings.Contains(other.Body.String(), "OtherSpindle") {
		t.Fatalf("owner declaration for another spindle = %d %q, want OtherSpindle", other.Code, other.Body)
	}
	assertUndeclared()

	env.privateManifest(env.spindleDid())
	if got := declare(testOwner, testRepoDid); got.Code != http.StatusOK {
		t.Fatalf("owner declaration = %d %q, want 200", got.Code, got.Body)
	}
	if rows := env.rows(t); len(rows) != 1 || rows[0].Owner != testOwner {
		t.Fatalf("rows = %+v, want the declared repo served", rows)
	}
}

func TestMovingAPrivateRepoAwayDropsItsDeclaration(t *testing.T) {
	env := newEnsureEnv(t)
	env.privateManifest(env.spindleDid())
	env.declarePrivateFixture(t)

	env.privateManifest("did:web:other.spindle.example")
	env.ensure(t)
	env.wantNoRows(t)

	env.privateManifest(env.spindleDid())
	if env.ensure(t) != nil {
		t.Fatal("moving back served the repo on the old declaration, want a new one")
	}
}

func TestADeletionWipesAPrivateRepoThatMovedAway(t *testing.T) {
	env := newEnsureEnv(t)
	env.privateManifest(env.spindleDid())
	env.declarePrivateFixture(t)
	env.addSecret(t)

	env.privateManifest("did:web:other.spindle.example")
	env.ensure(t)
	env.wantNoRows(t)
	if n := env.secrets(t); n != 1 {
		t.Fatalf("secrets = %d after the move, want them kept until deletion", n)
	}

	env.knot.deleteRepo(testRepoDid)
	if err := env.s.onManifest(context.Background(), &tapc.RecordEventData{
		Did: testRepoDid, Rkey: knotclient.ManifestRkey, Action: tapc.RecordDeleteAction,
	}); err != nil {
		t.Fatal(err)
	}
	wantWipeFinished(t, env.s, testRepoDid)
}

func TestANewPrivateRepoAtADeletedRepoNameStartsWithoutTheLegacySecrets(t *testing.T) {
	env := newEnsureEnv(t)
	created := time.Date(2026, 2, 1, 0, 0, 0, 0, time.UTC)
	mustAddSecret(t, env.s.vault, testOwner.String()+"/secret", "API_KEY", "alpha", created, testOwner.String())
	env.privateManifest(env.spindleDid())
	env.declarePrivateFixture(t)
	if n := env.secrets(t); n != 1 {
		t.Fatalf("secrets = %d, want the legacy one copied", n)
	}

	env.knot.deleteRepo(testRepoDid)
	env.ensure(t)
	if n := env.secrets(t); n != 0 {
		t.Fatalf("secrets = %d after the knot deleted the repo", n)
	}

	const next = syntax.DID("did:plc:nextrepo")
	dir := env.s.res.Directory().(*identity.MockDirectory)
	dir.Insert(identity.Identity{
		DID:      next,
		Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: env.knot.srv.URL}},
	})
	m := manifestRecord(testOwner, "secret", env.spindleDid())
	m.CreatedAt = created.Add(time.Hour).Format(time.RFC3339)
	m.Visibility = ptr("private")
	env.knot.put(next, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, m)
	if err := env.s.db.DeclareRepo(next, testOwner); err != nil {
		t.Fatal(err)
	}
	if err := env.s.RefreshRepo(context.Background(), next); err != nil {
		t.Fatal(err)
	}
	if rows := repoRows(t, env.s, next); len(rows) != 1 {
		t.Fatalf("rows = %+v, want the new repo served", rows)
	}
	if n := secretCount(t, env.s, next); n != 0 {
		t.Errorf("a new repo named like a deleted one started with %d of its secrets", n)
	}
}

func TestEnsureRepoRemembersAPrivateManifestEvenWhenItServesNothing(t *testing.T) {
	env := newEnsureEnv(t)
	env.privateManifest("did:web:other.spindle.example")
	if env.ensure(t) != nil {
		t.Fatal("served a repo whose manifest names another spindle")
	}
	if private, err := env.s.db.IsRepoPrivate(testRepoDid); err != nil || !private {
		t.Fatalf("private = %v, %v, want old runs kept closed", private, err)
	}

	env.serve("repo")
	if env.ensure(t) == nil {
		t.Fatal("didn't serve the repo once it went public")
	}
	if private, err := env.s.db.IsRepoPrivate(testRepoDid); err != nil || private {
		t.Fatalf("private = %v, %v after the repo went public", private, err)
	}
}
