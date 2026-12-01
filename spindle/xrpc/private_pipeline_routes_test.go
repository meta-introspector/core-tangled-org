package xrpc

import (
	"bytes"
	"log/slog"
	"maps"
	"net/http"
	"net/http/httptest"
	"net/url"
	"slices"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
	"tangled.org/core/xrpc/serviceauth"
)

func sameRouteResponse(a, b *httptest.ResponseRecorder) bool {
	return a.Code == b.Code && a.Body.String() == b.Body.String() &&
		maps.EqualFunc(a.Header(), b.Header(), slices.Equal[[]string])
}

func TestPrivatePipelineReadRoutes(t *testing.T) {
	const other = syntax.DID("did:plc:otherissuer")
	const absent = "did:plc:absentpipeline"
	x, pipeline, repo := newOrgPipelineXrpc(t)
	x.Logger = slog.New(slog.DiscardHandler)
	if err := x.Db.SetRepoPrivate(syntax.DID(repo), true); err != nil {
		t.Fatal(err)
	}
	x.Trigger = &mockTrigger{workflowDefinitions: []*models.WorkflowDefinition{{
		ID: "ci.yml", Name: "ci.yml", Source: models.WorkflowDefinitionSource{File: &models.WorkflowFileSource{
			Repo: repo, Commit: strings.Repeat("1", 40), Path: ".tangled/workflows/ci.yml",
		}},
	}}}
	key, dir := newKeyDirectory(t, syntax.DID(repo), other)
	x.ServiceAuth = serviceauth.NewServiceAuth(x.Logger, dir, bannedTestAudience)
	router := x.Router()

	for _, route := range []struct{ nsid, marker string }{
		{org_tangled.CiGetPipelineNSID, pipeline.String()},
		{org_tangled.CiQueryPipelinesNSID, pipeline.String()},
		{org_tangled.CiGetWorkflowDefinitionNSID, "ci.yml"},
		{org_tangled.CiListWorkflowDefinitionsNSID, "ci.yml"},
	} {
		t.Run(route.nsid, func(t *testing.T) {
			request := func(repo, token string) *httptest.ResponseRecorder {
				q := url.Values{"repo": {repo}, "pipeline": {pipeline.String()}, "workflow": {"ci.yml"}}
				r := httptest.NewRequest(http.MethodGet, "/"+route.nsid+"?"+q.Encode(), nil)
				if token != "" {
					r.Header.Set("Authorization", "Bearer "+token)
				}
				w := httptest.NewRecorder()
				router.ServeHTTP(w, r)
				return w
			}
			sign := func(issuer syntax.DID, audience, method string) string {
				t.Helper()
				nsid := syntax.NSID(method)
				controller := syntax.DID("")
				if issuer.String() == repo {
					controller = "did:plc:owner"
				}
				token, err := signTestPrincipal(key, issuer, controller, audience, nsid)
				if err != nil {
					t.Fatal(err)
				}
				return token
			}
			for _, cred := range []struct{ name, token string }{
				{"anonymous", ""},
				{"other issuer", sign(other, bannedTestAudience, route.nsid)},
				{"other method", sign(syntax.DID(repo), bannedTestAudience, org_tangled.CiDeclareRepoNSID)},
				{"other audience", sign(syntax.DID(repo), "did:web:other.spindle.example", route.nsid)},
			} {
				missing := request(absent, cred.token)
				denied := request(repo, cred.token)
				if missing.Code != http.StatusNotFound || missing.Header().Get("Cache-Control") != "private, no-store" || !sameRouteResponse(denied, missing) {
					t.Errorf("%s: denied = %d %v %q, absent = %d %v %q; want matching no-store 404s", cred.name,
						denied.Code, denied.Header(), denied.Body, missing.Code, missing.Header(), missing.Body)
				}
			}
			got := request(repo, sign(syntax.DID(repo), bannedTestAudience, route.nsid))
			if got.Code != http.StatusOK || got.Header().Get("Cache-Control") != "private, no-store" || !strings.Contains(got.Body.String(), route.marker) {
				t.Fatalf("repo read token got %d %v %q, want a no-store 200 with %q", got.Code, got.Header(), got.Body, route.marker)
			}
		})
	}
}

func TestPrivatePipelineMutationRoutes(t *testing.T) {
	const absent = syntax.DID("did:plc:absentpipeline")
	for _, route := range []string{
		org_tangled.CiApprovePipelineNSID,
		org_tangled.CiRetryPipelineNSID,
		org_tangled.CiCancelPipelineNSID,
	} {
		t.Run(route, func(t *testing.T) {
			f := newRepoPrincipalFixture(t)
			f.x.Logger = slog.New(slog.DiscardHandler)
			if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
				t.Fatal(err)
			}
			const id = models.PipelineId("private-pipeline")
			const workflowName = "ci.yml"
			repo := f.repoDid.String()
			createTestPipeline(t, f.d, id, workflow.PipelineSpec{
				TriggerMetadata: &workflow.TriggerMetadata{Kind: "push", Repo: &workflow.TriggerRepo{Knot: "knot.test", RepoDid: &repo},
					Push: &workflow.PushTriggerData{NewSha: strings.Repeat("1", 40), Ref: "refs/heads/main"}},
				Workflows: []*workflow.WorkflowSpec{{Name: workflowName}},
			})
			trigger := f.x.Trigger.(*mockTrigger)
			wid := models.WorkflowId{PipelineId: id, Name: workflowName}
			if err := f.d.StatusPending(wid, nil); err != nil {
				t.Fatal(err)
			}
			request := func(router http.Handler, sign func(string) string, target syntax.DID) *httptest.ResponseRecorder {
				r := httptest.NewRequest(http.MethodPost, "/"+route, bytes.NewReader(mustJSON(t, map[string]string{
					"repo": target.String(), "pipeline": id.String(),
				})))
				r.Header.Set("Authorization", "Bearer "+sign(route))
				w := httptest.NewRecorder()
				router.ServeHTTP(w, r)
				return w
			}

			refresher := &fakeRefresher{}
			f.x.Repos = refresher
			stranger, signStranger := strangerRouter(t, f)
			for range 2 {
				missing := request(stranger, signStranger, absent)
				denied := request(stranger, signStranger, f.repoDid)
				if missing.Code != http.StatusNotFound || !strings.Contains(missing.Body.String(), "RepoNotFound") || !sameRouteResponse(denied, missing) {
					t.Fatalf("stranger: private = %d %q, absent = %d %q; want the same RepoNotFound", denied.Code, denied.Body, missing.Code, missing.Body)
				}
			}
			if refresher.calls != 0 {
				t.Fatalf("refused requests refreshed %d times, want no enrollment side effects", refresher.calls)
			}

			owner, signOwner := routerAs(t, f, f.ownerDid)
			wrongRepo := request(owner, signOwner, f.otherDid)
			if wrongRepo.Code != http.StatusNotFound || !strings.Contains(wrongRepo.Body.String(), "PipelineNotFound") {
				t.Fatalf("pipeline under another repo = %d %q, want PipelineNotFound", wrongRepo.Code, wrongRepo.Body)
			}
			if status, err := f.d.GetStatus(wid); err != nil || status != models.StatusKindPending || trigger.approved != "" || trigger.retried != "" {
				t.Fatal("a refused request changed the pipeline or called the trigger")
			}

			got := request(owner, signOwner, f.repoDid)
			if got.Code != http.StatusOK {
				t.Fatalf("owner on pipeline repo = %d %q, want 200", got.Code, got.Body)
			}
			switch route {
			case org_tangled.CiApprovePipelineNSID:
				if trigger.approved != id {
					t.Fatalf("approved %q, want %q", trigger.approved, id)
				}
			case org_tangled.CiRetryPipelineNSID:
				if trigger.retried != id || !strings.Contains(got.Body.String(), "retried") {
					t.Fatalf("retried %q, response %q; want retry of %q", trigger.retried, got.Body, id)
				}
			case org_tangled.CiCancelPipelineNSID:
				if status, err := f.d.GetStatus(wid); err != nil || status != models.StatusKindCancelled {
					t.Fatalf("cancel status = %v (%v), want cancelled", status, err)
				}
			}
		})
	}
}
