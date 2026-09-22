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

	"tangled.org/core/appview/models"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
	"tangled.org/core/sitesd/reposync"
	"tangled.org/core/sitesd/worker"
)

const (
	testOwnerDid = "did:plc:mockowner"
	testRepoDid  = "did:plc:repo1"
	testKnot     = "knot.invalid"
)

var errBoom = errors.New("boom")

type serverHooks struct {
	getCtx func(context.Context, string) (*worker.DeployContext, error)
	deploy func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error
	record func(context.Context, *worker.DeployContext, string, string, string, string) error
}

func newTestServer(hooks serverHooks) *server {
	cf, err := cloudflare.New(&config.Config{Cloudflare: config.Cloudflare{
		AccountId: "acct",
		R2:        config.R2Config{Bucket: "bucket"},
	}})
	if err != nil {
		panic(err)
	}

	return &server{
		cfg:       &config.Config{},
		cf:        cf,
		locks:     reposync.New(),
		logger:    slog.New(slog.NewTextHandler(io.Discard, nil)),
		deployCtx: context.Background(),
		getCtx:    hooks.getCtx,
		deploy:    hooks.deploy,
		record:    hooks.record,
	}
}

func internalDeployRequest(body string) *http.Request {
	return httptest.NewRequest(http.MethodPost, "/deploy", strings.NewReader(body))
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

func TestInternalDeploy_RequiresRepoDid(t *testing.T) {
	srv := newTestServer(serverHooks{})
	w := httptest.NewRecorder()
	srv.handleInternalDeploy(w, internalDeployRequest(`{}`))
	if w.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400", w.Code)
	}
}

func TestInternalDeploy_Success(t *testing.T) {
	var repo models.Repo
	var recordCall *worker.DeployContext
	var recordArgs [4]string
	srv := newTestServer(serverHooks{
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
	srv.handleInternalDeploy(w, internalDeployRequest(`{"repoDid":"did:plc:repo1"}`))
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

func TestInternalDeploy_Trigger(t *testing.T) {
	cases := []struct {
		name string
		body string
		want string
	}{
		{"omitted is config change", `{"repoDid":"did:plc:repo1"}`, "config_change"},
		{"manual", `{"repoDid":"did:plc:repo1","trigger":"manual"}`, "manual"},
		{"push", `{"repoDid":"did:plc:repo1","trigger":"push"}`, "push"},
		{"unknown is refused", `{"repoDid":"did:plc:repo1","trigger":"cron"}`, ""},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			var got string
			deployed := false
			srv := newTestServer(serverHooks{
				getCtx: func(context.Context, string) (*worker.DeployContext, error) {
					return ctxFor(), nil
				},
				deploy: func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error {
					deployed = true
					return nil
				},
				record: func(_ context.Context, _ *worker.DeployContext, _, _, trigger, _ string) error {
					got = trigger
					return nil
				},
			})
			w := httptest.NewRecorder()
			srv.handleInternalDeploy(w, internalDeployRequest(tc.body))
			if tc.want == "" {
				if w.Code != http.StatusBadRequest {
					t.Fatalf("status = %d, want 400 (body %q)", w.Code, w.Body.String())
				}
				if deployed {
					t.Error("a refused trigger must not start a deploy")
				}
				return
			}
			if w.Code != http.StatusOK {
				t.Fatalf("status = %d, want 200 (body %q)", w.Code, w.Body.String())
			}
			if got != tc.want {
				t.Errorf("recorded trigger = %q, want %q", got, tc.want)
			}
		})
	}
}

func TestInternalDeploy_DeployFailure(t *testing.T) {
	var recordArgs [4]string
	srv := newTestServer(serverHooks{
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
	srv.handleInternalDeploy(w, internalDeployRequest(`{"repoDid":"did:plc:repo1"}`))
	if w.Code != http.StatusBadGateway {
		t.Fatalf("status = %d, want 502 (body %q)", w.Code, w.Body.String())
	}
	if recordArgs[1] != "failure" || recordArgs[3] != "boom" {
		t.Errorf("record args = %v, want failure/boom", recordArgs)
	}
}
