package xrpc

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	"tangled.org/core/workflow"
)

func TestScheduledPipelineReadsBack(t *testing.T) {
	x, _, repo := newOrgPipelineXrpc(t)
	createTestPipeline(t, x.Db, "scheduled", workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{
			Kind: string(workflow.TriggerKindSchedule),
			Repo: &workflow.TriggerRepo{Knot: "knot.test", RepoDid: &repo, DefaultBranch: "main"},
			Schedule: &workflow.ScheduleTriggerData{
				Ref: "refs/heads/main", ScheduledAt: "2026-10-26T01:30:00Z", Sha: strings.Repeat("3", 40),
			},
		},
		Workflows: []*workflow.WorkflowSpec{{Name: "tick.yml", Raw: "when:\n  - event: schedule\n    schedule:\n      - cron: \"*/5 * * * *\"\n"}},
	})

	type pipeline struct {
		Id        string
		Trigger   map[string]any
		Commit    string
		Workflows []struct {
			Definition struct{ Triggers []string }
		}
	}
	get := func(t *testing.T, handler http.HandlerFunc, query string, out any) {
		t.Helper()
		w := httptest.NewRecorder()
		handler(w, httptest.NewRequest(http.MethodGet, query, nil))
		if w.Code != http.StatusOK {
			t.Fatalf("%s = %d: %s", query, w.Code, w.Body.String())
		}
		if err := json.Unmarshal(w.Body.Bytes(), out); err != nil {
			t.Fatal(err)
		}
	}
	wantScheduled := func(t *testing.T, p pipeline) {
		t.Helper()
		want := map[string]any{
			"$type": "org.tangled.ci.trigger.schedule", "repo": repo, "commit": strings.Repeat("3", 40),
			"ref": "refs/heads/main", "scheduledAt": "2026-10-26T01:30:00Z",
		}
		for key, value := range want {
			if p.Trigger[key] != value {
				t.Errorf("trigger %s = %v, want %v", key, p.Trigger[key], value)
			}
		}
		if len(p.Workflows) != 1 || !slices.Equal(p.Workflows[0].Definition.Triggers, []string{"org.tangled.ci.trigger.schedule"}) {
			t.Errorf("workflow triggers = %+v", p.Workflows)
		}
	}

	t.Run("get", func(t *testing.T) {
		var got pipeline
		get(t, x.handleOrgTangledCiGetPipeline, "/?repo="+repo+"&pipeline=scheduled", &got)
		wantScheduled(t, got)
	})
	for name, query := range map[string]string{
		"query":           "/?repo=" + repo,
		"schedule filter": "/?repo=" + repo + "&triggers=org.tangled.ci.trigger.schedule",
	} {
		t.Run(name, func(t *testing.T) {
			var got struct {
				Total     int
				Pipelines []pipeline
			}
			get(t, x.handleOrgTangledCiQueryPipelines, query, &got)
			var scheduled []pipeline
			for _, p := range got.Pipelines {
				if p.Id == "scheduled" {
					scheduled = append(scheduled, p)
				}
			}
			if len(got.Pipelines) != got.Total || len(scheduled) != 1 {
				t.Fatalf("total %d, pipelines %+v", got.Total, got.Pipelines)
			}
			wantScheduled(t, scheduled[0])
		})
	}
}
