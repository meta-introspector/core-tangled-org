package xrpc

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/workflow"
)

func TestPipelineNeedsProvenSource(t *testing.T) {
	x, public, target := newOrgPipelineXrpc(t)
	source := "did:plc:unproven-source"
	spec := workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{Kind: "push", Repo: &workflow.TriggerRepo{RepoDid: &target}, SourceRepo: &source,
			Push: &workflow.PushTriggerData{NewSha: strings.Repeat("2", 40), Ref: "refs/heads/main"}},
		Workflows: []*workflow.WorkflowSpec{{Name: "ci.yml"}},
	}
	createTestPipeline(t, x.Db, "unproven-run", spec)

	router := x.Router()
	read := func(method, query string) *httptest.ResponseRecorder {
		r := httptest.NewRequest(http.MethodGet, "/"+method+"?repo="+target+query, nil)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		return w
	}
	for _, method := range []string{org_tangled.CiGetPipelineNSID, org_tangled.CiSubscribePipelineLogsNSID} {
		got, absent := read(method, "&pipeline=unproven-run"), read(method, "&pipeline=absent")
		if absent.Code != http.StatusNotFound || !sameRouteResponse(got, absent) {
			t.Errorf("%s: %d %s; absent: %d %s", method, got.Code, got.Body, absent.Code, absent.Body)
		}
	}
	w := read(org_tangled.CiQueryPipelinesNSID, "&limit=1")
	var got org_tangled.CiQueryPipelines_Output
	if err := json.Unmarshal(w.Body.Bytes(), &got); w.Code != http.StatusOK || err != nil || got.Total != 1 || len(got.Pipelines) != 1 || got.Pipelines[0].Id != public.String() {
		t.Fatalf("query disclosed unproven source run: %d %s", w.Code, w.Body)
	}
	addTestPublicRepo(t, x.Db, db.Repo{RepoDid: syntax.DID(source), Owner: "did:plc:owner", Rkey: "source", Knot: "knot.test"})
	if got := read(org_tangled.CiGetPipelineNSID, "&pipeline=unproven-run"); got.Code != http.StatusOK {
		t.Fatalf("confirmed public source run = %d %s", got.Code, got.Body)
	}
	privateSource := "did:plc:former-private-source"
	privateDID := syntax.DID(privateSource)
	privateRow := db.Repo{RepoDid: privateDID, Owner: "did:plc:owner", Rkey: "private-source", Knot: "knot.test"}
	if err := x.Db.AddRepo(privateRow); err != nil {
		t.Fatal(err)
	}
	if err := x.Db.SetRepoPrivate(privateDID, true); err != nil {
		t.Fatal(err)
	}
	spec.TriggerMetadata.SourceRepo = &privateSource
	createTestPipeline(t, x.Db, "private-source-run", spec)
	if err := x.Db.SetRepoPrivate(privateDID, false); err != nil {
		t.Fatal(err)
	}
	if err := x.Db.ConfirmPublicRepo(privateRow); err != nil {
		t.Fatal(err)
	}
	if got, want := read(org_tangled.CiGetPipelineNSID, "&pipeline=private-source-run"), read(org_tangled.CiGetPipelineNSID, "&pipeline=absent"); !sameRouteResponse(got, want) {
		t.Fatalf("private source published after capture: %d %s", got.Code, got.Body)
	}
}
