package xrpc

import (
	"bytes"
	"context"
	"encoding/json"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/golang-jwt/jwt/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/api/tangled"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/xrpc/serviceauth"
)

type repoPrincipalFixture struct {
	x         *Xrpc
	d         *db.DB
	repoDid   syntax.DID
	otherDid  syntax.DID
	ownerDid  syntax.DID
	pusherDid syntax.DID
}

func newRepoPrincipalFixture(t *testing.T) *repoPrincipalFixture {
	t.Helper()
	d, e := newTestXrpcDB(t)

	ownerDid := syntax.DID("did:plc:repoowner")
	pusherDid := syntax.DID("did:plc:pusher")
	repoDid := syntax.DID("did:plc:repotoken1")
	otherDid := syntax.DID("did:plc:repotoken2")

	for _, repo := range []struct {
		did  syntax.DID
		rkey string
	}{
		{repoDid, "repo-token-rkey-one"},
		{otherDid, "repo-token-rkey-two"},
	} {
		if err := d.AddRepo(db.Repo{
			Knot:      "knot.test",
			Owner:     ownerDid,
			Rkey:      syntax.RecordKey(repo.rkey),
			RepoDid:   repo.did,
			CreatedAt: time.Now().Format(time.RFC3339),
		}); err != nil {
			t.Fatalf("AddRepo: %v", err)
		}
		if err := e.AddRepo(ownerDid.String(), rbac.ThisServer, repo.did.String()); err != nil {
			t.Fatalf("AddRepo permissions: %v", err)
		}
	}
	if err := e.AddCollaborator(pusherDid.String(), rbac.ThisServer, repoDid.String()); err != nil {
		t.Fatalf("AddCollaborator: %v", err)
	}

	vault, err := secrets.NewSQLiteManager(":memory:")
	if err != nil {
		t.Fatalf("secrets.NewSQLiteManager: %v", err)
	}

	return &repoPrincipalFixture{
		x: &Xrpc{
			Logger:   slog.Default(),
			Db:       d,
			Enforcer: e,
			Config:   &config.Config{},
			Trigger:  &mockTrigger{},
			Vault:    vault,
		},
		d:         d,
		repoDid:   repoDid,
		otherDid:  otherDid,
		ownerDid:  ownerDid,
		pusherDid: pusherDid,
	}
}

func (f *repoPrincipalFixture) call(handler func(http.ResponseWriter, *http.Request), method, target string, actor syntax.DID, body []byte) *httptest.ResponseRecorder {
	req := httptest.NewRequest(method, target, bytes.NewReader(body))
	req = req.WithContext(context.WithValue(req.Context(), ActorDid, actor))
	w := httptest.NewRecorder()
	handler(w, req)
	return w
}

func (f *repoPrincipalFixture) orgAddSecretKey(actor, repoDid syntax.DID, key string) *httptest.ResponseRecorder {
	body, _ := json.Marshal(org_tangled.SecretAddSecret_Input{Repo: repoDid.String(), Key: key, Value: "s3cret"})
	return f.call(f.x.handleOrgTangledSecretAddSecret, http.MethodPost, "/"+org_tangled.SecretAddSecretNSID, actor, body)
}

func (f *repoPrincipalFixture) orgAddSecret(actor, repoDid syntax.DID) *httptest.ResponseRecorder {
	return f.orgAddSecretKey(actor, repoDid, "DEPLOY_KEY")
}

func (f *repoPrincipalFixture) orgListSecrets(actor, repoDid syntax.DID) *httptest.ResponseRecorder {
	return f.call(f.x.handleOrgTangledSecretListSecrets, http.MethodGet, "/"+org_tangled.SecretListSecretsNSID+"?repo="+repoDid.String(), actor, nil)
}

func triggerInput(repoDid syntax.DID) []byte {
	ref := "refs/heads/main"
	body, _ := json.Marshal(tangled.CiTriggerPipeline_Input{
		Repo: repoDid.String(),
		Trigger: &tangled.CiTriggerPipeline_Input_Trigger{
			CiTrigger_Manual: &tangled.CiTrigger_Manual{
				Sha: "0123456789abcdef0123456789abcdef01234567",
				Ref: &ref,
			},
		},
	})
	return body
}

func TestRepoTokenPrincipalShouldAuthorizeRepoRequests(t *testing.T) {
	f := newRepoPrincipalFixture(t)

	if w := f.orgAddSecret(f.repoDid, f.repoDid); w.Code != http.StatusOK {
		t.Fatalf("repo-token addSecret = %d: %s", w.Code, w.Body.String())
	}
	if w := f.orgListSecrets(f.repoDid, f.repoDid); w.Code != http.StatusOK {
		t.Fatalf("repo-token listSecrets = %d: %s", w.Code, w.Body.String())
	}
	if w := f.call(f.x.TriggerPipeline, http.MethodPost, "/sh.tangled.ci.triggerPipeline", f.repoDid, triggerInput(f.repoDid)); w.Code != http.StatusOK {
		t.Fatalf("repo-token trigger = %d: %s", w.Code, w.Body.String())
	}
	if w := f.call(f.x.WebhookList, http.MethodGet, "/org.tangled.temp.webhook.listWebhooks?repoDid="+f.repoDid.String(), f.repoDid, nil); w.Code != http.StatusOK {
		t.Fatalf("repo-token webhook list = %d: %s", w.Code, w.Body.String())
	}

	if w := f.orgAddSecretKey(f.pusherDid, f.repoDid, "USER_TOKEN_KEY"); w.Code != http.StatusOK {
		t.Fatalf("user-token addSecret = %d: %s", w.Code, w.Body.String())
	}
}

func TestRepoTokenOughtToServe403OffRepoAndBanned(t *testing.T) {
	f := newRepoPrincipalFixture(t)

	w := f.orgAddSecret(f.repoDid, f.otherDid)
	if w.Code != http.StatusForbidden {
		t.Fatalf("repo-token off its repo = %d: %s", w.Code, w.Body.String())
	}

	if err := f.d.PutBan(db.BanEntry{SubjectDid: f.repoDid, CreatedAt: time.Now().Format(time.RFC3339)}); err != nil {
		t.Fatalf("PutBan: %v", err)
	}
	w = f.orgAddSecret(f.repoDid, f.repoDid)
	if w.Code != http.StatusForbidden {
		t.Fatalf("repo-token on a banned repo = %d: %s", w.Code, w.Body.String())
	}
	if !bytes.Contains(w.Body.Bytes(), []byte("banned")) {
		t.Fatalf("This 403 references ban: %s", w.Body.String())
	}
}

func TestActClaimMustNeverAuthorize(t *testing.T) {
	f := newRepoPrincipalFixture(t)

	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	directory := identity.NewMockDirectory()
	for _, did := range []syntax.DID{f.ownerDid, f.pusherDid, f.repoDid, f.otherDid} {
		directory.Insert(identity.Identity{
			DID: did,
			Keys: map[string]identity.VerificationMethod{
				"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
			},
		})
	}
	f.x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), directory, "did:web:spindle.test")

	signed := func(iss, controller syntax.DID) string {
		t.Helper()
		claims := jwt.MapClaims{
			"iss": iss.String(),
			"aud": "did:web:spindle.test",
			"exp": time.Now().Add(time.Minute).Unix(),
			"iat": time.Now().Unix(),
			"jti": "repo-auth-test",
			"lxm": org_tangled.SecretAddSecretNSID,
			"act": map[string]any{"sub": controller.String()},
		}
		token, err := jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(priv)
		if err != nil {
			t.Fatal(err)
		}
		return token
	}

	routerRequest := func(method, nsid string, body []byte, query, token string) *httptest.ResponseRecorder {
		t.Helper()
		req := httptest.NewRequest(method, "/"+nsid+query, bytes.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		f.x.Router().ServeHTTP(w, req)
		return w
	}

	actSecret := func(repoDid syntax.DID, key string) []byte {
		body, _ := json.Marshal(org_tangled.SecretAddSecret_Input{Repo: repoDid.String(), Key: key, Value: "s3cret"})
		return body
	}
	addSecretAs := func(iss, controller syntax.DID, key string) *httptest.ResponseRecorder {
		return routerRequest(http.MethodPost, org_tangled.SecretAddSecretNSID, actSecret(f.repoDid, key), "", signed(iss, controller))
	}

	if w := addSecretAs(f.ownerDid, f.pusherDid, "OWNER_ISS_FOREIGN_ACT"); w.Code != http.StatusOK {
		t.Fatalf("owner iss with a foreign act = %d: %s", w.Code, w.Body.String())
	}
	if w := addSecretAs(f.pusherDid, f.ownerDid, "PUSHER_ISS_OWNER_ACT"); w.Code != http.StatusOK {
		t.Fatalf("collaborator iss with an owner act = %d: %s", w.Code, w.Body.String())
	}
	if w := addSecretAs(f.otherDid, f.ownerDid, "STRANGER_ISS_OWNER_ACT"); w.Code != http.StatusForbidden {
		t.Fatalf("stranger iss with an owner act = %d: %s", w.Code, w.Body.String())
	}

	listLxm := syntax.NSID(org_tangled.SecretListSecretsNSID)
	listToken, err := auth.SignServiceAuth(f.pusherDid, "did:web:spindle.test", time.Minute, &listLxm, priv)
	if err != nil {
		t.Fatal(err)
	}
	rec := routerRequest(http.MethodGet, org_tangled.SecretListSecretsNSID, nil, "?repo="+f.repoDid.String(), listToken)
	var out org_tangled.SecretListSecrets_Output
	if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
		t.Fatalf("listSecrets decode: %v (%s)", err, rec.Body.String())
	}
	byKey := map[string]string{}
	for _, secret := range out.Secrets {
		byKey[secret.Key] = secret.CreatedBy
	}
	if byKey["PUSHER_ISS_OWNER_ACT"] != f.ownerDid.String() {
		t.Fatalf("This audit row records act controller: %+v", byKey)
	}
}
