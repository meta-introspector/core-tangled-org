package xrpc

import (
	"fmt"
	"net/http"
	"strings"
	"testing"

	"github.com/gorilla/websocket"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

func seedWideLogPipeline(t *testing.T, x *testXrpc, repo string, count int) (models.PipelineId, []string) {
	t.Helper()
	wide := models.PipelineId("wide-pipeline")
	var workflows []*workflow.WorkflowSpec
	var names []string
	for i := range count {
		name := fmt.Sprintf("w%d.yml", i)
		workflows = append(workflows, &workflow.WorkflowSpec{Name: name})
		names = append(names, name)
	}
	createTestPipeline(t, x.Db, wide, workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{Kind: "push", Repo: &workflow.TriggerRepo{RepoDid: &repo}, Push: &workflow.PushTriggerData{NewSha: strings.Repeat("3", 40)}},
		Workflows:       workflows,
	})
	return wide, names
}

func TestLogStreamRefusesMoreWorkflowsThanItFollows(t *testing.T) {
	x, _, repo := newOrgPipelineXrpc(t)
	wide, names := seedWideLogPipeline(t, x, repo, maxLogWorkflows+50)
	url, _ := serveLogStream(t, x)

	for name, query := range map[string]string{
		"every workflow of the pipeline": "",
		"all of them by name":            "&workflows=" + strings.Join(names, "&workflows="),
	} {
		t.Run(name, func(t *testing.T) {
			conn, resp, err := websocket.DefaultDialer.Dial(url+"/?repo="+repo+"&pipeline="+wide.String()+query, nil)
			if err == nil {
				conn.Close()
				t.Fatalf("got a stream for %d workflows, want it refused past %d", len(names), maxLogWorkflows)
			}
			if resp == nil || resp.StatusCode != http.StatusBadRequest {
				t.Fatalf("response = %v (%v), want a 400", resp, err)
			}
		})
	}
}
