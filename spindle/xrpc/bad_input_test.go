package xrpc

import (
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"testing"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/workflow"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func TestCallerMistakesAnswer4xx(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	f.x.Config.Server.LogDir = t.TempDir()
	repo := f.repoDid.String()
	other := f.otherDid.String()
	createTestPipeline(t, f.d, "otherpipeline", workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{Kind: "push", Repo: &workflow.TriggerRepo{RepoDid: &other}, Push: &workflow.PushTriggerData{NewSha: strings.Repeat("2", 40)}},
		Workflows:       []*workflow.WorkflowSpec{{Name: "ci.yml"}},
	})
	otherPipeline := "/?repo=" + repo + "&pipeline=otherpipeline"
	for _, tc := range []struct {
		name       string
		triggerErr error
		handler    http.HandlerFunc
		method     string
		target     string
		body       any
		status     int
		tag        string
	}{
		{"cancel an unknown pipeline", nil, f.x.handleOrgTangledCiCancelPipeline, http.MethodPost, "/",
			org_tangled.CiCancelPipeline_Input{Repo: repo, Pipeline: "nonexistent"}, http.StatusNotFound, "PipelineNotFound"},
		{"list the workflows of an unknown ref", fmt.Errorf("loading pipeline: resolving no-such-branch: %w", knotclient.ErrRefNotFound),
			f.x.handleOrgTangledCiListWorkflowDefinitions, http.MethodGet, "/?repo=" + repo + "&ref=no-such-branch", nil, http.StatusNotFound, "RefNotFound"},
		{"trigger an unknown workflow", ErrNoMatchingWorkflows, f.x.handleOrgTangledCiTriggerPipeline, http.MethodPost, "/",
			org_tangled.CiTriggerPipeline_Input{Repo: repo, Workflows: []string{"nope.yml"}, Trigger: &org_tangled.CiTriggerPipeline_Input_Trigger{
				CiTriggerManual: &org_tangled.CiTriggerManual{Repo: repo, Commit: strings.Repeat("1", 40)},
			}}, http.StatusBadRequest, "InvalidRequest"},
		{"read another repo's pipeline", nil, f.x.handleOrgTangledCiGetPipeline, http.MethodGet, otherPipeline, nil, http.StatusNotFound, "PipelineNotFound"},
		{"follow another repo's pipeline logs", nil, f.x.handleOrgTangledCiSubscribePipelineLogs, http.MethodGet, otherPipeline, nil, http.StatusNotFound, "PipelineNotFound"},
		{"cancel another repo's pipeline", nil, f.x.handleOrgTangledCiCancelPipeline, http.MethodPost, "/",
			org_tangled.CiCancelPipeline_Input{Repo: repo, Pipeline: "otherpipeline"}, http.StatusNotFound, "PipelineNotFound"},
		{"read a pipeline without its repo", nil, f.x.handleOrgTangledCiGetPipeline, http.MethodGet, "/?pipeline=otherpipeline", nil, http.StatusBadRequest, "InvalidRequest"},
		{"follow pipeline logs without the repo", nil, f.x.handleOrgTangledCiSubscribePipelineLogs, http.MethodGet, "/?pipeline=otherpipeline", nil, http.StatusBadRequest, "InvalidRequest"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			f.x.Trigger = &mockTrigger{err: tc.triggerErr}
			var body []byte
			if tc.body != nil {
				body = mustJSON(t, tc.body)
			}
			w := f.call(tc.handler, tc.method, tc.target, f.ownerDid, body)
			var got xrpcerr.XrpcError
			if err := json.Unmarshal(w.Body.Bytes(), &got); err != nil || w.Code != tc.status || got.Tag != tc.tag {
				t.Fatalf("got %d %s, want %d %s", w.Code, strings.TrimSpace(w.Body.String()), tc.status, tc.tag)
			}
		})
	}
}
