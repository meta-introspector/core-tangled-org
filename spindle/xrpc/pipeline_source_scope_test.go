package xrpc

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/workflow"
	"tangled.org/core/xrpc/serviceauth"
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

	owner := syntax.DID("did:plc:owner")
	member := syntax.DID("did:plc:member")
	if err := x.Db.AddKnotCollaborator(syntax.DID(target), member); err != nil {
		t.Fatal(err)
	}
	knot, knots := newFakeSecretsKnot(t, owner, syntax.DID(target))
	knot.collaborators[member] = true
	x.Knots = knots
	key, dir := newKeyDirectory(t, owner, member)
	x.ServiceAuth = serviceauth.NewServiceAuth(x.Logger, dir, bannedTestAudience)
	x.Trigger = &mockTrigger{}
	router := x.Router()
	request := func(actor syntax.DID, method, query string) *httptest.ResponseRecorder {
		r := httptest.NewRequest(http.MethodGet, "/"+method+"?repo="+target+query, nil)
		if actor != "" {
			token, err := signTestPrincipal(key, actor, "", bannedTestAudience, syntax.NSID(method))
			if err != nil {
				t.Fatal(err)
			}
			r.Header.Set("Authorization", "Bearer "+token)
		}
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		return w
	}
	read := func(method, query string) *httptest.ResponseRecorder { return request("", method, query) }
	for _, actor := range []syntax.DID{owner, member} {
		if got := request(actor, org_tangled.CiGetPipelineNSID, "&pipeline=unproven-run"); got.Code != http.StatusOK {
			t.Errorf("%s get: %d %s", actor, got.Code, got.Body)
		}
		if got := request(actor, org_tangled.CiSubscribePipelineLogsNSID, "&pipeline=unproven-run"); got.Code != http.StatusBadRequest || got.Header().Get("Sec-WebSocket-Version") != "13" {
			t.Errorf("%s stream: %d %s", actor, got.Code, got.Body)
		}
		if got := request(actor, org_tangled.CiQueryPipelinesNSID, "&limit=1"); got.Code != http.StatusOK || !strings.Contains(got.Body.String(), "unproven-run") {
			t.Errorf("%s query: %d %s", actor, got.Code, got.Body)
		}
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
	for _, method := range []string{org_tangled.CiApprovePipelineNSID, org_tangled.CiRetryPipelineNSID, org_tangled.CiCancelPipelineNSID} {
		body, _ := json.Marshal(map[string]string{"repo": target, "pipeline": "unproven-run"})
		token, err := signTestPrincipal(key, member, "", bannedTestAudience, syntax.NSID(method))
		if err != nil {
			t.Fatal(err)
		}
		req := httptest.NewRequest(http.MethodPost, "/"+method, bytes.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+token)
		result := httptest.NewRecorder()
		router.ServeHTTP(result, req)
		if result.Code != http.StatusOK {
			t.Errorf("%s = %d %s", method, result.Code, result.Body)
		}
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

// spindle still has member as a collaborator, but the knot doesn't list them anymore
func TestRemovedCollaboratorReadsNoUnprovenSourceRun(t *testing.T) {
	x, _, target := newOrgPipelineXrpc(t)
	source := "did:plc:unproven-source"
	spec := workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{Kind: "push", Repo: &workflow.TriggerRepo{RepoDid: &target}, SourceRepo: &source,
			Push: &workflow.PushTriggerData{NewSha: strings.Repeat("2", 40), Ref: "refs/heads/main"}},
		Workflows: []*workflow.WorkflowSpec{{Name: "ci.yml"}},
	}
	createTestPipeline(t, x.Db, "unproven-run", spec)
	owner, member := syntax.DID("did:plc:owner"), syntax.DID("did:plc:member")
	if err := x.Db.AddKnotCollaborator(syntax.DID(target), member); err != nil {
		t.Fatal(err)
	}
	_, knots := newFakeSecretsKnot(t, owner, syntax.DID(target))
	x.Knots = knots
	key, dir := newKeyDirectory(t, owner, member)
	x.ServiceAuth = serviceauth.NewServiceAuth(x.Logger, dir, bannedTestAudience)
	x.Trigger = &mockTrigger{}
	router := x.Router()
	request := func(verb, method, query string, body []byte) *httptest.ResponseRecorder {
		token, err := signTestPrincipal(key, member, "", bannedTestAudience, syntax.NSID(method))
		if err != nil {
			t.Fatal(err)
		}
		r := httptest.NewRequest(verb, "/"+method+query, bytes.NewReader(body))
		r.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		return w
	}
	retry, _ := json.Marshal(map[string]string{"repo": target, "pipeline": "unproven-run"})
	if got := request(http.MethodPost, org_tangled.CiRetryPipelineNSID, "", retry); got.Code != http.StatusForbidden {
		t.Fatalf("a removed collaborator's retry: %d %s", got.Code, got.Body)
	}
	got := request(http.MethodGet, org_tangled.CiGetPipelineNSID, "?repo="+target+"&pipeline=unproven-run", nil)
	absent := request(http.MethodGet, org_tangled.CiGetPipelineNSID, "?repo="+target+"&pipeline=absent", nil)
	if !sameRouteResponse(got, absent) {
		t.Fatalf("a removed collaborator read an unproven-source run: %d %s", got.Code, got.Body)
	}
}
