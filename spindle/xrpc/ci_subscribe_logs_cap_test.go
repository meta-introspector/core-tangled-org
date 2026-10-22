package xrpc

import (
	"fmt"
	"net/http"
	"strings"
	"testing"

	"github.com/gorilla/websocket"
	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/models"
)

func TestLogStreamRefusesMoreWorkflowsThanItFollows(t *testing.T) {
	x, _, repo := newOrgPipelineXrpc(t)
	wide := models.PipelineId("wide-pipeline")
	var workflows []*tangled.Pipeline_Workflow
	var names []string
	for i := range maxLogWorkflows + 50 {
		name := fmt.Sprintf("w%d.yml", i)
		workflows = append(workflows, &tangled.Pipeline_Workflow{Name: name})
		names = append(names, name)
	}
	createTestPipeline(t, x.Db, wide, tangled.Pipeline{
		TriggerMetadata: &tangled.Pipeline_TriggerMetadata{Kind: "push", Repo: &tangled.Pipeline_TriggerRepo{RepoDid: &repo}, Push: &tangled.Pipeline_PushTriggerData{NewSha: strings.Repeat("3", 40)}},
		Workflows:       workflows,
	})
	url, _ := serveLogStream(t, x)

	for name, query := range map[string]string{
		"every workflow of the pipeline": "",
		"all of them by name":            "&workflows=" + strings.Join(names, "&workflows="),
	} {
		t.Run(name, func(t *testing.T) {
			conn, resp, err := websocket.DefaultDialer.Dial(url+"/?pipeline="+wide.String()+query, nil)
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
