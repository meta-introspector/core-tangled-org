package xrpc

import (
	"bytes"
	"encoding/json"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/go-chi/chi/v5"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/xrpc/serviceauth"
)

const bannedTestAudience = "did:web:spindle.test"

// the knot's own notify call is exempt, the pusher is checked on the event path
var bannedCheckExempt = map[string]bool{"/" + org_tangled.EventNotifyEventNSID: true}

func newKeyDirectory(t *testing.T, dids ...syntax.DID) (atcrypto.PrivateKey, *identity.MockDirectory) {
	t.Helper()
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	dir := identity.NewMockDirectory()
	for _, did := range dids {
		dir.Insert(identity.Identity{DID: did, Keys: map[string]identity.VerificationMethod{
			"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
		}, Services: map[string]identity.ServiceEndpoint{
			"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: "https://pds.example"},
		}})
	}
	return priv, dir
}

func serveRecovering(h http.Handler, req *http.Request) (rec *httptest.ResponseRecorder, panicked any) {
	rec = httptest.NewRecorder()
	defer func() { panicked = recover() }()
	h.ServeHTTP(rec, req)
	return rec, nil
}

func TestBannedDidIsRefusedOnEveryAuthedRoute(t *testing.T) {
	banned := syntax.DID("did:plc:bannedactor")
	priv, dir := newKeyDirectory(t, banned)
	d, _ := newTestXrpcDB(t)
	if err := d.PutBan(db.BanEntry{SubjectDid: banned}); err != nil {
		t.Fatal(err)
	}
	x := &testXrpc{
		Logger:      slog.Default(),
		Db:          d,
		Config:      &config.Config{},
		ServiceAuth: serviceauth.NewServiceAuth(slog.Default(), dir, bannedTestAudience),
	}
	router := x.Router()

	// inline groups hide middleware, a route counts as authed when it refuses a call with no token
	type route struct{ method, path string }
	var authed []route
	walk := func(method, path string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		rec, _ := serveRecovering(router, httptest.NewRequest(method, path, nil))
		if rec.Code == http.StatusForbidden && strings.Contains(rec.Body.String(), `"error":"Auth"`) {
			authed = append(authed, route{method, path})
		}
		return nil
	}
	if err := chi.Walk(router.(chi.Routes), walk); err != nil {
		t.Fatal(err)
	}
	if len(authed) < 20 {
		t.Fatalf("found %d authed routes on the router, want the whole set (about 30)", len(authed))
	}

	exempted := 0
	for _, rt := range authed {
		class := privacyClasses()[strings.TrimPrefix(rt.path, "/")]
		if bannedCheckExempt[rt.path] {
			exempted++
			continue
		}
		if class.kind == repoPrincipal || strings.TrimPrefix(rt.path, "/") == org_tangled.CiDeclareRepoNSID {
			continue
		}
		t.Run(rt.method+" "+rt.path, func(t *testing.T) {
			lxm := syntax.NSID(strings.TrimPrefix(rt.path, "/"))
			token, err := auth.SignServiceAuth(banned, bannedTestAudience, time.Minute, &lxm, priv)
			if err != nil {
				t.Fatal(err)
			}
			req := httptest.NewRequest(rt.method, rt.path, strings.NewReader("{}"))
			req.Header.Set("Authorization", "Bearer "+token)
			rec, panicked := serveRecovering(router, req)
			if panicked != nil {
				t.Fatalf("the handler ran for a banned did and panicked: %v", panicked)
			}
			if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "banned") {
				t.Fatalf("banned did got %d: %.200s, want 403 saying it is banned", rec.Code, rec.Body.String())
			}
		})
	}
	if exempted != len(bannedCheckExempt) {
		t.Fatalf("%d exempt routes found among the authed ones, want %d", exempted, len(bannedCheckExempt))
	}
}

func TestBannedCollaboratorIsCutOffButTheRepoKeepsWorkingForOthers(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	priv, directory := newKeyDirectory(t, f.ownerDid, f.pusherDid)
	f.x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), directory, bannedTestAudience)
	router := f.x.Router()

	call := func(who syntax.DID, method, nsid, query string, body any) *httptest.ResponseRecorder {
		t.Helper()
		lxm := syntax.NSID(nsid)
		token, err := auth.SignServiceAuth(who, bannedTestAudience, time.Minute, &lxm, priv)
		if err != nil {
			t.Fatal(err)
		}
		raw, _ := json.Marshal(body)
		req := httptest.NewRequest(method, "/"+nsid+query, bytes.NewReader(raw))
		req.Header.Set("Authorization", "Bearer "+token)
		rec, panicked := serveRecovering(router, req)
		if panicked != nil {
			t.Fatalf("%s panicked: %v", nsid, panicked)
		}
		return rec
	}
	repo := f.repoDid.String()
	add := func(who syntax.DID, key string) *httptest.ResponseRecorder {
		return call(who, http.MethodPost, org_tangled.SecretAddSecretNSID, "", org_tangled.SecretAddSecret_Input{Repo: repo, Key: key, Value: "v"})
	}
	list := func(who syntax.DID) *httptest.ResponseRecorder {
		return call(who, http.MethodGet, org_tangled.SecretListSecretsNSID, "?repo="+repo, nil)
	}
	remove := func(who syntax.DID, key string) *httptest.ResponseRecorder {
		return call(who, http.MethodPost, org_tangled.SecretRemoveSecretNSID, "", org_tangled.SecretRemoveSecret_Input{Repo: repo, Key: key})
	}

	if w := add(f.pusherDid, "BEFORE"); w.Code != http.StatusOK {
		t.Fatalf("collaborator addSecret before the ban = %d: %s", w.Code, w.Body.String())
	}
	if err := f.d.PutBan(db.BanEntry{SubjectDid: f.pusherDid}); err != nil {
		t.Fatal(err)
	}
	for name, w := range map[string]*httptest.ResponseRecorder{
		"addSecret":    add(f.pusherDid, "AFTER"),
		"listSecrets":  list(f.pusherDid),
		"removeSecret": remove(f.pusherDid, "BEFORE"),
	} {
		if w.Code != http.StatusNotFound || !strings.Contains(w.Body.String(), "RepoNotFound") {
			t.Errorf("banned collaborator %s = %d: %.200s, want 404", name, w.Code, w.Body.String())
		}
	}
	if w := list(f.ownerDid); w.Code != http.StatusOK || !strings.Contains(w.Body.String(), "BEFORE") {
		t.Fatalf("owner listSecrets after the collaborator's ban = %d: %.200s, want the repo to keep working", w.Code, w.Body.String())
	}
}
