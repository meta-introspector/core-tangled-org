package xrpc

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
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
	"github.com/golang-jwt/jwt/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/xrpc/serviceauth"
)

type fakeSecretsKnot struct {
	owner          syntax.DID
	owners         map[syntax.DID]syntax.DID // per repo, over owner
	collaborators  map[syntax.DID]bool
	down           bool
	malformedGrant bool
	spindle        string
	private        func(syntax.DID) bool
	dir            *outageDirectory
}

// a resolver that can lose plc for chosen dids, like a plc.directory blip
type outageDirectory struct {
	identity.Directory
	down map[syntax.DID]bool
}

func (d *outageDirectory) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if d.down[did] {
		return nil, fmt.Errorf("resolving %s: %w", did, identity.ErrDIDResolutionFailed)
	}
	return d.Directory.LookupDID(ctx, did)
}

// the did document knot2 serves for itself (knot_did_document)
func knotDocument(did syntax.DID, key atcrypto.PrivateKey, endpoint string) identity.Identity {
	pub, _ := key.PublicKey()
	return identity.Identity{DID: did, Keys: map[string]identity.VerificationMethod{
		"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
	}, Services: map[string]identity.ServiceEndpoint{
		"tangled_knot": {Type: "TangledKnot", URL: endpoint},
		"atproto_pds":  {Type: "AtprotoPersonalDataServer", URL: endpoint},
	}}
}

type knotTestTransport func(*http.Request) (*http.Response, error)

func (f knotTestTransport) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

func newFakeSecretsKnot(t *testing.T, owner syntax.DID, repoDids ...syntax.DID) (*fakeSecretsKnot, *knotclient.Client) {
	t.Helper()
	k := &fakeSecretsKnot{owner: owner, collaborators: map[syntax.DID]bool{}, spindle: bannedTestAudience}
	serve := func(w http.ResponseWriter, r *http.Request) {
		if k.down {
			http.Error(w, "boom", http.StatusInternalServerError)
			return
		}
		q := r.URL.Query()
		var value any
		switch q.Get("collection") {
		case org_tangled.RepoManifestNSID:
			owner, ok := k.owners[syntax.DID(q.Get("repo"))]
			if !ok {
				owner = k.owner
			}
			visibility := "public"
			if k.private != nil && k.private(syntax.DID(q.Get("repo"))) {
				visibility = "private"
			}
			value = org_tangled.RepoManifest{Spindle: &k.spindle, Visibility: &visibility, Declaration: &org_tangled.RepoManifest_Declaration{Owner: owner.String(), Name: "repo"}}
		case org_tangled.GraphCollaboratorNSID:
			if k.malformedGrant {
				json.NewEncoder(w).Encode(map[string]any{"value": nil})
				return
			}
			if k.collaborators[syntax.DID(q.Get("rkey"))] {
				value = map[string]string{}
			}
		}
		if value == nil {
			w.WriteHeader(http.StatusBadRequest)
			json.NewEncoder(w).Encode(map[string]string{"error": "RecordNotFound"})
			return
		}
		json.NewEncoder(w).Encode(map[string]any{"cid": "bafy", "value": value})
	}
	httpClient := &http.Client{Transport: knotTestTransport(func(r *http.Request) (*http.Response, error) {
		w := httptest.NewRecorder()
		serve(w, r)
		return w.Result(), nil
	})}
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: notifyUnhosted})
	for _, repoDid := range repoDids {
		dir.Insert(identity.Identity{
			DID:      repoDid,
			Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: "https://knot.test"}},
		})
	}
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	signer, err := serviceauth.NewSigner(bannedTestAudience, key.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	k.dir = &outageDirectory{Directory: dir, down: map[syntax.DID]bool{}}
	return k, knotclient.New(k.dir, httpClient, true).SignedBy(signer)
}

type repoPrincipalFixture struct {
	x         *testXrpc
	knot      *fakeSecretsKnot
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
		addTestPublicRepo(t, d, db.Repo{Knot: "knot.test", Owner: ownerDid, Rkey: syntax.RecordKey(repo.rkey), RepoDid: repo.did})
		if err := e.AddRepo(ownerDid.String(), rbac.ThisServer, repo.did.String()); err != nil {
			t.Fatalf("AddRepo permissions: %v", err)
		}
	}
	if err := e.AddCollaborator(pusherDid.String(), rbac.ThisServer, repoDid.String()); err != nil {
		t.Fatalf("AddCollaborator: %v", err)
	}

	if err := d.AddKnotCollaborator(repoDid, pusherDid); err != nil {
		t.Fatal(err)
	}
	vault, err := secrets.NewSQLiteManager(":memory:")
	if err != nil {
		t.Fatalf("secrets.NewSQLiteManager: %v", err)
	}

	knot, knots := newFakeSecretsKnot(t, ownerDid, repoDid, otherDid)
	knot.collaborators[pusherDid] = true
	knot.private = func(did syntax.DID) bool { private, _ := d.IsRepoPrivate(did); return private }

	return &repoPrincipalFixture{
		knot: knot,
		x: &testXrpc{
			Knots:      knots,
			Logger:     slog.Default(),
			Db:         d,
			Enforcer:   e,
			Config:     &config.Config{},
			Trigger:    &mockTrigger{},
			Vault:      vault,
			controller: pusherDid,
		},
		d:         d,
		repoDid:   repoDid,
		otherDid:  otherDid,
		ownerDid:  ownerDid,
		pusherDid: pusherDid,
	}
}

func withActor(r *http.Request, actor any) *http.Request {
	return r.WithContext(context.WithValue(r.Context(), ActorDid, actor))
}

func (f *repoPrincipalFixture) call(handler func(http.ResponseWriter, *http.Request), method, target string, actor syntax.DID, body []byte) *httptest.ResponseRecorder {
	req := httptest.NewRequest(method, target, bytes.NewReader(body))
	req = withActor(req, actor)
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
	body, _ := json.Marshal(org_tangled.EventNotifyEvent_Input{
		Repo: repoDid.String(),
		Event: &org_tangled.EventNotifyEvent_Input_Event{
			CiTriggerManual: &org_tangled.CiTriggerManual{
				Repo:   repoDid.String(),
				Commit: "0123456789abcdef0123456789abcdef01234567",
				Ref:    &ref,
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
	if w := f.call(f.x.handleOrgTangledEventNotifyEvent, http.MethodPost, "/"+org_tangled.EventNotifyEventNSID, f.repoDid, triggerInput(f.repoDid)); w.Code != http.StatusOK {
		t.Fatalf("repo-token trigger = %d: %s", w.Code, w.Body.String())
	}
	if w := f.call(f.x.WebhookList, http.MethodGet, "/"+org_tangled.WebhookListWebhooksNSID+"?repo="+f.repoDid.String(), f.repoDid, nil); w.Code != http.StatusOK {
		t.Fatalf("repo-token webhook list = %d: %s", w.Code, w.Body.String())
	}

	if w := f.orgAddSecretKey(f.pusherDid, f.repoDid, "USER_TOKEN_KEY"); w.Code != http.StatusOK {
		t.Fatalf("user-token addSecret = %d: %s", w.Code, w.Body.String())
	}
}

func TestSecretsAreCheckedAgainstTheKnotNotTheStoredCollaborators(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}

	// casbin still has the pusher, the knot is what counts
	delete(f.knot.collaborators, f.pusherDid)
	if w := f.orgAddSecretKey(f.pusherDid, f.repoDid, "REVOKED"); w.Code != http.StatusNotFound {
		t.Fatalf("revoked collaborator addSecret = %d: %s", w.Code, w.Body.String())
	}
	if w := f.orgListSecrets(f.pusherDid, f.repoDid); w.Code != http.StatusNotFound {
		t.Fatalf("revoked collaborator listSecrets = %d: %s", w.Code, w.Body.String())
	}

	// the knot can grant someone casbin never saw
	newMember := syntax.DID("did:plc:newmember")
	f.knot.collaborators[newMember] = true
	if w := f.orgAddSecretKey(newMember, f.repoDid, "NEW"); w.Code != http.StatusOK {
		t.Fatalf("new collaborator addSecret = %d: %s", w.Code, w.Body.String())
	}

	f.knot.owner = f.otherDid
	if w := f.orgAddSecretKey(f.ownerDid, f.repoDid, "OLD_OWNER"); w.Code != http.StatusNotFound {
		t.Fatalf("previous owner addSecret = %d: %s", w.Code, w.Body.String())
	}
}

func TestSecretsFailClosedWhenTheKnotIsDown(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	f.knot.down = true

	if w := f.orgAddSecret(f.ownerDid, f.repoDid); w.Code != http.StatusNotFound {
		t.Fatalf("addSecret with the knot down = %d: %s", w.Code, w.Body.String())
	}
}

func TestRepoTokenCannotAccessAnotherRepoOrABannedRepo(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}

	w := f.orgAddSecret(f.repoDid, f.otherDid)
	if w.Code != http.StatusNotFound {
		t.Fatalf("repo-token off its repo = %d: %s", w.Code, w.Body.String())
	}

	if err := f.d.PutBan(db.BanEntry{SubjectDid: f.repoDid, CreatedAt: time.Now().Format(time.RFC3339)}); err != nil {
		t.Fatalf("PutBan: %v", err)
	}
	w = f.orgAddSecret(f.repoDid, f.repoDid)
	if w.Code != http.StatusNotFound {
		t.Fatalf("repo-token on a banned repo = %d: %s", w.Code, w.Body.String())
	}
}

func TestActClaimMustNeverAuthorize(t *testing.T) {
	f := newRepoPrincipalFixture(t)

	priv, directory := newKeyDirectory(t, f.ownerDid, f.pusherDid, f.repoDid, f.otherDid)
	f.x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), directory, bannedTestAudience)

	signed := func(iss, controller syntax.DID, lxm string) string {
		t.Helper()
		claims := jwt.MapClaims{
			"iss": iss.String(),
			"aud": bannedTestAudience,
			"exp": time.Now().Add(time.Minute).Unix(),
			"iat": time.Now().Unix(),
			"jti": "repo-auth-test",
			"lxm": lxm,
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
		return routerRequest(http.MethodPost, org_tangled.SecretAddSecretNSID, actSecret(f.repoDid, key), "", signed(iss, controller, org_tangled.SecretAddSecretNSID))
	}

	if w := addSecretAs(f.ownerDid, f.pusherDid, "OWNER_ISS_FOREIGN_ACT"); w.Code != http.StatusNotFound {
		t.Fatalf("owner iss with a foreign act = %d: %s", w.Code, w.Body.String())
	}
	if w := addSecretAs(f.pusherDid, f.ownerDid, "PUSHER_ISS_OWNER_ACT"); w.Code != http.StatusNotFound {
		t.Fatalf("collaborator iss with an owner act = %d: %s", w.Code, w.Body.String())
	}
	if w := addSecretAs(f.otherDid, f.ownerDid, "STRANGER_ISS_OWNER_ACT"); w.Code != http.StatusNotFound {
		t.Fatalf("stranger iss with an owner act = %d: %s", w.Code, w.Body.String())
	}
	// act can name the user because the knot checks them before minting the repo token
	if w := addSecretAs(f.repoDid, f.pusherDid, "REPO_ISS_USER_ACT"); w.Code != http.StatusOK {
		t.Fatalf("repo iss with a user act = %d: %s", w.Code, w.Body.String())
	}

	listLxm := syntax.NSID(org_tangled.SecretListSecretsNSID)
	listToken, err := auth.SignServiceAuth(f.pusherDid, bannedTestAudience, time.Minute, &listLxm, priv)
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
	if _, exists := byKey["PUSHER_ISS_OWNER_ACT"]; exists {
		t.Fatalf("unbound delegation wrote a secret: %+v", byKey)
	}

	if byKey["REPO_ISS_USER_ACT"] != f.pusherDid.String() {
		t.Fatalf("the repo's own token named the user in act and the audit row recorded %q, want %s: %+v", byKey["REPO_ISS_USER_ACT"], f.pusherDid, byKey)
	}

	if w := routerRequest(http.MethodPost, org_tangled.SecretAddSecretNSID, actSecret(f.otherDid, "REPO_ISS_OTHER_REPO"), "", signed(f.repoDid, f.pusherDid, org_tangled.SecretAddSecretNSID)); w.Code == http.StatusOK {
		t.Fatalf("a token issued for one repo added a secret to another: %s", w.Body.String())
	}

	w := routerRequest(http.MethodPost, org_tangled.EventNotifyEventNSID, triggerInput(f.repoDid), "", signed(f.repoDid, f.pusherDid, org_tangled.EventNotifyEventNSID))
	if w.Code != http.StatusOK {
		t.Fatalf("trigger with the repo's own token = %d: %s", w.Code, w.Body.String())
	}
	if got := f.x.Trigger.(*mockTrigger).actor; got != f.pusherDid {
		t.Fatalf("a pipeline was triggered as %s on the repo's own token naming %s", got, f.pusherDid)
	}

	w = routerRequest(http.MethodPost, org_tangled.EventNotifyEventNSID, triggerInput(f.repoDid), "", signed(f.pusherDid, f.ownerDid, org_tangled.EventNotifyEventNSID))
	if w.Code != http.StatusNotFound {
		t.Fatalf("trigger with a forged act claim = %d: %s", w.Code, w.Body.String())
	}
	if got := f.x.Trigger.(*mockTrigger).actor; got != f.pusherDid {
		t.Fatalf("a pipeline was triggered as %s on the word of an act claim, want the verified issuer %s", got, f.pusherDid)
	}
}

func TestPrivateOwnerCanUseAnOrdinaryPDSToken(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	router, sign := routerAs(t, f, f.ownerDid)
	route := walkedRoute{http.MethodGet, org_tangled.SecretListSecretsNSID}
	class := privacyClasses()[route.nsid]
	if got := f.answerAs(t, router, sign, route, class, f.repoDid); !strings.HasPrefix(got, "200 ") {
		t.Fatalf("ordinary PDS token: %s", got)
	}
	f.knot.spindle = "did:web:somewhere.else"
	absent := f.answerAs(t, router, sign, route, class, "did:plc:absent")
	if got := f.answerAs(t, router, sign, route, class, f.repoDid); got != absent {
		t.Fatalf("old spindle: %s; absent: %s", got, absent)
	}
}
