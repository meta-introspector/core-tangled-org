package spindle

import (
	"context"
	"testing"
	"time"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/pipeline"
	"tangled.org/core/workflow"
)

func TestARunningPrivateJobStopsWhenItsAuthorityEnds(t *testing.T) {
	for _, tc := range []struct {
		name   string
		revoke bool
	}{
		{"the member is removed mid-run", true},
		{"the member stays", false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			e := newEnsureEnv(t)
			e.privateManifest(e.spindleDid())
			e.grant(testBob)
			ctx, cancel := context.WithCancel(context.Background())
			e.s.rootCtx = ctx
			declareRunFixture(t, e.s, testOwner)
			held := &heldEngine{started: make(chan struct{}, 1), release: make(chan struct{})}
			e.s.engs["dummy"] = held
			e.s.metrics = observability.NewMetrics()
			e.s.jobWake = make(chan struct{}, 1)
			e.s.cfg.Server.MaxJobCount = 1
			repo, bob := testRepoDid.String(), testBob.String()
			spec := workflow.PipelineSpec{
				TriggerMetadata: &workflow.TriggerMetadata{
					Kind: string(workflow.TriggerKindManual), Actor: &bob,
					Manual: &workflow.ManualTriggerData{Sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
					Repo:   &workflow.TriggerRepo{Did: testOwner.String(), RepoDid: &repo},
				},
				Workflows: []*workflow.WorkflowSpec{{Name: "build", Engine: "dummy", Raw: trustWorkflow}},
			}
			const id models.PipelineId = "watched-job"
			record, err := pipeline.FromTangled(id, time.Now(), spec)
			if err != nil {
				t.Fatal(err)
			}
			if err := e.s.processPipeline(ctx, testRepoDid, spec, record, nil, false); err != nil {
				t.Fatal(err)
			}
			e.s.StartJobWorkers(ctx)
			t.Cleanup(func() { close(held.release); cancel(); e.s.jobWorkers.Wait() })
			select {
			case <-held.started:
			case <-time.After(5 * time.Second):
				t.Fatal("the job never started")
			}
			if tc.revoke {
				e.revoke(testBob)
			}
			// 9s waits past one 5s renewal (half of authoritylease.Lifetime)
			wid := models.WorkflowId{PipelineId: id, Name: "build"}
			deadline := time.Now().Add(9 * time.Second)
			finished := false
			for !finished && time.Now().Before(deadline) {
				status, err := e.s.db.GetStatus(wid)
				finished = err == nil && status.IsFinish()
				time.Sleep(50 * time.Millisecond)
			}
			if finished != tc.revoke {
				t.Fatalf("job finished %v, want %v", finished, tc.revoke)
			}
		})
	}
}
