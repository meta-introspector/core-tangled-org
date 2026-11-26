package xrpc

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/golang-jwt/jwt/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
	"tangled.org/core/xrpc/serviceauth"
)

func TestPublishingDoesNotExposePrivatePipelineRuns(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	repo := f.repoDid.String()
	spec := workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{Kind: "push", Repo: &workflow.TriggerRepo{Knot: "knot.test", RepoDid: &repo},
			Push: &workflow.PushTriggerData{NewSha: strings.Repeat("1", 40), Ref: "refs/heads/main"}},
		Workflows: []*workflow.WorkflowSpec{{Name: "ci.yml"}},
	}
	const privateRun, publicRun = models.PipelineId("private-run"), models.PipelineId("public-run")
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	createTestPipeline(t, f.d, privateRun, spec)
	if err := f.d.SetRepoPrivate(f.repoDid, false); err != nil {
		t.Fatal(err)
	}
	createTestPipeline(t, f.d, publicRun, spec)
	const removed = syntax.DID("did:plc:removed")
	if err := f.x.Enforcer.AddCollaborator(removed.String(), rbac.ThisServer, repo); err != nil {
		t.Fatal(err)
	}

	key, dir := newKeyDirectory(t, f.repoDid)
	f.x.ServiceAuth = serviceauth.NewServiceAuth(f.x.Logger, dir, bannedTestAudience)
	router := f.x.Router()
	request := func(method string, pipeline models.PipelineId, actor syntax.DID) *httptest.ResponseRecorder {
		t.Helper()
		query := url.Values{"repo": {repo}}
		if pipeline != "" {
			query.Set("pipeline", pipeline.String())
		}
		r := httptest.NewRequest(http.MethodGet, "/"+method+"?"+query.Encode(), nil)
		if actor != "" {
			claims := jwt.MapClaims{
				"iss": repo, "aud": bannedTestAudience, "lxm": method,
				"exp": time.Now().Add(time.Minute).Unix(), "iat": time.Now().Unix(),
				"act": map[string]string{"sub": actor.String()},
			}
			token, err := jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(key)
			if err != nil {
				t.Fatal(err)
			}
			r.Header.Set("Authorization", "Bearer "+token)
		}
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		return w
	}
	for _, actor := range []syntax.DID{"", "did:plc:stranger", removed, f.ownerDid, f.pusherDid} {
		member := actor == f.ownerDid || actor == f.pusherDid
		got := request(org_tangled.CiGetPipelineNSID, privateRun, actor)
		if member {
			if got.Code != http.StatusOK {
				t.Errorf("%s: member reading private-era run = %d %q", actor, got.Code, got.Body)
			}
			got := request(org_tangled.CiSubscribePipelineLogsNSID, privateRun, actor)
			if got.Code != http.StatusBadRequest || got.Header().Get("Sec-WebSocket-Version") != "13" {
				t.Errorf("%s: member log request did not reach the websocket upgrade: %d %q", actor, got.Code, got.Body)
			}
		} else {
			for _, method := range []string{org_tangled.CiGetPipelineNSID, org_tangled.CiSubscribePipelineLogsNSID} {
				got := request(method, privateRun, actor)
				want := request(method, "missing", actor)
				if want.Code != http.StatusNotFound || !sameRouteResponse(got, want) {
					t.Errorf("%s as %q: private-era run = %d %q; missing = %d %q", method, actor, got.Code, got.Body, want.Code, want.Body)
				}
			}
		}
		if got := request(org_tangled.CiGetPipelineNSID, publicRun, actor); got.Code != http.StatusOK {
			t.Errorf("%s: post-publish run = %d %q", actor, got.Code, got.Body)
		}
		gotList := request(org_tangled.CiQueryPipelinesNSID, "", actor)
		var out org_tangled.CiQueryPipelines_Output
		if err := json.Unmarshal(gotList.Body.Bytes(), &out); err != nil || gotList.Code != http.StatusOK {
			t.Fatalf("%s: list = %d %q (%v)", actor, gotList.Code, gotList.Body, err)
		}
		wantTotal := int64(1)
		if member {
			wantTotal = 2
		}
		if int64(len(out.Pipelines)) != wantTotal || out.Pipelines[0].Id != publicRun.String() || out.Total != wantTotal {
			t.Errorf("%s: listed %d/%d, want public run first and total %d: %s", actor, len(out.Pipelines), out.Total, wantTotal, gotList.Body)
		} else if member && out.Pipelines[1].Id != privateRun.String() {
			t.Errorf("%s: private-era run is missing from member history: %s", actor, gotList.Body)
		}
	}
}
