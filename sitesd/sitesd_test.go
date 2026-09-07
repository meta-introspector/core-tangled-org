package sitesd

import (
	"context"
	"encoding/json"
	"errors"
	"io"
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
	"tangled.org/core/appview/models"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
	"tangled.org/core/sitesd/reposync"
	"tangled.org/core/sitesd/worker"
)

const (
	testDeploySiteNSID = "org.tangled.temp.repo.deploySite"
	testOwnerDid       = "did:plc:mockowner"
	testOtherDid       = "did:plc:somebodyelse"
	testAudience       = "did:web:sitesd.tangled.network"
	testRepoDid        = "did:plc:repo1"
	testKnot           = "knot.invalid"
)

var errBoom = errors.New("boom")

type serverHooks struct {
	getCtx func(context.Context, string) (*worker.DeployContext, error)
	deploy func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error
	record func(context.Context, *worker.DeployContext, string, string, string, string) error
}

func newTestServer(hooks serverHooks) (*server, *atcrypto.PrivateKeyP256, syntax.DID) {
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		panic(err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		panic(err)
	}
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{
		DID:    syntax.DID(testOwnerDid),
		Handle: syntax.Handle("handle.invalid"),
		Keys: map[string]identity.VerificationMethod{
			"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
		},
	})

	cf, err := cloudflare.New(&config.Config{Cloudflare: config.Cloudflare{
		AccountId: "acct",
		R2:        config.R2Config{Bucket: "bucket"},
	}})
	if err != nil {
		panic(err)
	}

	return &server{
		cfg:      &config.Config{},
		cf:       cf,
		locks:    reposync.New(),
		logger:   slog.New(slog.NewTextHandler(io.Discard, nil)),
		dir:      dir,
		audience: testAudience,
		getCtx:   hooks.getCtx,
		deploy:   hooks.deploy,
		record:   hooks.record,
	}, priv, syntax.DID(testOwnerDid)
}

func mintDeployToken(t *testing.T, srv *server, priv *atcrypto.PrivateKeyP256, did syntax.DID, aud string) string {
	t.Helper()
	nsid, err := syntax.ParseNSID(testDeploySiteNSID)
	if err != nil {
		t.Fatalf("ParseNSID: %v", err)
	}
	token, err := auth.SignServiceAuth(did, aud, 5*time.Minute, &nsid, priv)
	if err != nil {
		t.Fatalf("SignServiceAuth: %v", err)
	}
	return token
}

func authedDeployRequest(t *testing.T, srv *server, priv *atcrypto.PrivateKeyP256, did syntax.DID, aud, body string) *http.Request {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/xrpc/"+testDeploySiteNSID, strings.NewReader(body))
	req.Header.Set("Authorization", "Bearer "+mintDeployToken(t, srv, priv, did, aud))
	return req
}

func ctxFor(overrides ...func(*worker.DeployContext)) *worker.DeployContext {
	dc := &worker.DeployContext{
		RepoDid:  testRepoDid,
		OwnerDid: testOwnerDid,
		Name:     "myblog",
		Rkey:     "abc1",
		Knot:     testKnot,
		Branch:   "main",
		Dir:      "/",
	}
	for _, o := range overrides {
		o(dc)
	}
	return dc
}

func decodeStatus(t *testing.T, w *httptest.ResponseRecorder) string {
	t.Helper()
	var out struct {
		Status string `json:"status"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil {
		t.Fatalf("decoding body %q: %v", w.Body.String(), err)
	}
	return out.Status
}

func TestDeploySiteAuth(t *testing.T) {
	srv, priv, did := newTestServer(serverHooks{})
	ctx := context.Background()

	req := httptest.NewRequest(http.MethodPost, "/xrpc/"+testDeploySiteNSID, nil)
	req.Header.Set("Authorization", "Bearer "+mintDeployToken(t, srv, priv, did, testAudience))
	got, err := srv.authDid(ctx, req)
	if err != nil {
		t.Fatalf("authDid(valid) = %v", err)
	}
	if got != did {
		t.Errorf("authDid = %s, want %s", got, did)
	}

	req2 := httptest.NewRequest(http.MethodPost, "/xrpc/"+testDeploySiteNSID, nil)
	req2.Header.Set("Authorization", "Bearer "+mintDeployToken(t, srv, priv, did, "did:web:wrong.example"))
	if _, err := srv.authDid(ctx, req2); err == nil {
		t.Fatal("authDid accepted a token with the wrong audience")
	}

	req3 := httptest.NewRequest(http.MethodPost, "/xrpc/"+testDeploySiteNSID, nil)
	if _, err := srv.authDid(ctx, req3); err == nil {
		t.Fatal("authDid accepted a request without a token")
	}
}

func TestDeploySite_RequiresRepoDid(t *testing.T) {
	srv, priv, did := newTestServer(serverHooks{})
	w := httptest.NewRecorder()
	srv.handleDeploySite(w, authedDeployRequest(t, srv, priv, did, testAudience, `{}`))
	if w.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400", w.Code)
	}
}

func TestDeploySite_NoSiteConfig(t *testing.T) {
	srv, priv, did := newTestServer(serverHooks{getCtx: func(_ context.Context, _ string) (*worker.DeployContext, error) {
		return nil, nil
	}})
	w := httptest.NewRecorder()
	srv.handleDeploySite(w, authedDeployRequest(t, srv, priv, did, testAudience, `{"repoDid":"did:plc:nope"}`))
	if w.Code != http.StatusNotFound {
		t.Fatalf("status = %d, want 404", w.Code)
	}
}

func TestDeploySite_NotOwner(t *testing.T) {
	recorded := false
	srv, priv, did := newTestServer(serverHooks{
		getCtx: func(_ context.Context, _ string) (*worker.DeployContext, error) {
			return ctxFor(func(dc *worker.DeployContext) { dc.OwnerDid = testOtherDid }), nil
		},
		record: func(context.Context, *worker.DeployContext, string, string, string, string) error {
			recorded = true
			return nil
		},
	})
	w := httptest.NewRecorder()
	srv.handleDeploySite(w, authedDeployRequest(t, srv, priv, did, testAudience, `{"repoDid":"did:plc:repo1"}`))
	if w.Code != http.StatusForbidden {
		t.Fatalf("status = %d, want 403", w.Code)
	}
	if recorded {
		t.Fatal("record was called for a non-owner deploy")
	}
}

func TestDeploySite_Success(t *testing.T) {
	var repo models.Repo
	var recordCall *worker.DeployContext
	var recordArgs [4]string
	srv, priv, did := newTestServer(serverHooks{
		getCtx: func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
			if repoDid != testRepoDid {
				t.Errorf("getCtx repoDid = %q, want %q", repoDid, testRepoDid)
			}
			return ctxFor(), nil
		},
		deploy: func(_ context.Context, _ *cloudflare.Client, _ *config.Config, r *models.Repo, branch, dir string) error {
			repo = *r
			if branch != "main" || dir != "/" {
				t.Errorf("deploy branch/dir = %q/%q, want main//", branch, dir)
			}
			return nil
		},
		record: func(_ context.Context, dc *worker.DeployContext, sha, status, trigger, errMsg string) error {
			recordCall = dc
			recordArgs = [4]string{sha, status, trigger, errMsg}
			return nil
		},
	})
	w := httptest.NewRecorder()
	srv.handleDeploySite(w, authedDeployRequest(t, srv, priv, did, testAudience, `{"repoDid":"did:plc:repo1"}`))
	if w.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200 (body %q)", w.Code, w.Body.String())
	}
	if got := decodeStatus(t, w); got != "success" {
		t.Errorf("status body = %q, want success", got)
	}
	if repo.Did != testOwnerDid || repo.Rkey != "abc1" || repo.Knot != testKnot || repo.RepoDid != testRepoDid {
		t.Errorf("deploy repo = %+v, want the owner's rkey/knot/repoDid", repo)
	}
	if recordCall == nil || recordCall.RepoDid != testRepoDid {
		t.Fatalf("record was not called with the repo: %+v", recordCall)
	}
	if recordArgs[0] != "" || recordArgs[1] != "success" || recordArgs[2] != "config_change" || recordArgs[3] != "" {
		t.Errorf("record args = %v, want empty sha, success, config_change, empty error", recordArgs)
	}
}

func TestDeploySite_DeployFailure(t *testing.T) {
	var recordArgs [4]string
	srv, priv, did := newTestServer(serverHooks{
		getCtx: func(_ context.Context, _ string) (*worker.DeployContext, error) {
			return ctxFor(), nil
		},
		deploy: func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error {
			return errBoom
		},
		record: func(_ context.Context, _ *worker.DeployContext, sha, status, trigger, errMsg string) error {
			recordArgs = [4]string{sha, status, trigger, errMsg}
			return nil
		},
	})
	w := httptest.NewRecorder()
	srv.handleDeploySite(w, authedDeployRequest(t, srv, priv, did, testAudience, `{"repoDid":"did:plc:repo1"}`))
	if w.Code != http.StatusBadGateway {
		t.Fatalf("status = %d, want 502 (body %q)", w.Code, w.Body.String())
	}
	if recordArgs[1] != "failure" || recordArgs[3] != "boom" {
		t.Errorf("record args = %v, want failure/boom", recordArgs)
	}
}
