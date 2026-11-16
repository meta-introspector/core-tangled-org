package spindle

import (
	"context"
	"testing"
	"time"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

// holds every workflow in setup until released, the way a run waits for a machine
type heldEngine struct {
	started chan struct{}
	release chan struct{}
}

func (e *heldEngine) InitWorkflow(twf workflow.WorkflowSpec, _ workflow.PipelineSpec) (*models.Workflow, error) {
	return &models.Workflow{Name: twf.Name, Steps: []models.Step{recordingStep{}}}, nil
}

func (e *heldEngine) SetupWorkflow(ctx context.Context, _ models.WorkflowId, _ *models.Workflow, _ models.WorkflowLogger) error {
	e.started <- struct{}{}
	select {
	case <-e.release:
	case <-ctx.Done():
	}
	return nil
}

func (e *heldEngine) WorkflowTimeout() time.Duration { return time.Minute }

func (e *heldEngine) DestroyWorkflow(context.Context, models.WorkflowId) error { return nil }

func (e *heldEngine) RunStep(context.Context, models.WorkflowId, *models.Workflow, int, []secrets.UnlockedSecret, models.WorkflowLogger) error {
	return nil
}

type queuingHeldEngine struct{ *heldEngine }

func (queuingHeldEngine) QueuesItself() {}

func TestJobWorkerLeavesSelfQueuingPipelinesToTheirEngine(t *testing.T) {
	for _, tc := range []struct {
		name    string
		queues  bool
		started int
	}{
		{"a self-queuing engine starts both pipelines on one worker", true, 2},
		{"any other engine runs one pipeline per worker", false, 1},
	} {
		t.Run(tc.name, func(t *testing.T) {
			s := newWipeTestSpindle(t)
			s.metrics = observability.NewMetrics()
			s.jobWake = make(chan struct{}, 1)
			s.cfg.Server.MaxJobCount = 1
			held := &heldEngine{started: make(chan struct{}, 2), release: make(chan struct{})}
			s.engs["held"] = held
			if tc.queues {
				s.engs["held"] = queuingHeldEngine{held}
			}
			pipelines := []models.PipelineId{"first", "second"}
			for _, id := range pipelines {
				record := &models.PipelineRecord{ID: id, RepoDID: "did:plc:repo"}
				spec := workflow.PipelineSpec{Workflows: []*workflow.WorkflowSpec{{Name: "build", Engine: "held"}}}
				if err := s.db.EnqueuePipeline(context.Background(), record.RepoDID, record, nil, spec, false, "", "", nil); err != nil {
					t.Fatal(err)
				}
			}

			ctx, cancel := context.WithCancel(context.Background())
			s.StartJobWorkers(ctx)
			for range tc.started {
				select {
				case <-held.started:
				case <-time.After(5 * time.Second):
					t.Fatalf("fewer than %d pipelines started", tc.started)
				}
			}
			select {
			case <-held.started:
				t.Fatalf("more than %d pipelines started on one job worker", tc.started)
			case <-time.After(200 * time.Millisecond):
			}

			close(held.release)
			if !tc.queues {
				<-held.started
			}
			cancel()
			s.jobWorkers.Wait()
			// shutdown waits on the worker group, so a detached run must be in it
			for _, id := range pipelines {
				wid := models.WorkflowId{PipelineId: id, Name: "build"}
				if status, err := s.db.GetStatus(wid); err != nil || !status.IsFinish() {
					t.Fatalf("%s is %v (%v) after the workers stopped, want it finished", id, status, err)
				}
			}
		})
	}
}

func TestJobWorkerRetriesADequeueThatFailed(t *testing.T) {
	s := newWipeTestSpindle(t)
	s.metrics = observability.NewMetrics()
	s.jobWake = make(chan struct{}, 1)
	s.cfg.Server.MaxJobCount = 1

	record := &models.PipelineRecord{ID: "queued", RepoDID: "did:plc:repo"}
	if err := s.db.EnqueuePipeline(context.Background(), record.RepoDID, record, nil, workflow.PipelineSpec{}, false, "", "", nil); err != nil {
		t.Fatal(err)
	}
	// renaming the table makes the first dequeue fail, like sqlite answering busy
	if _, err := s.db.Exec(`alter table jobs rename to jobs_away`); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(func() {
		cancel()
		s.jobWorkers.Wait()
	})
	s.StartJobWorkers(ctx)
	time.Sleep(100 * time.Millisecond)
	if _, err := s.db.Exec(`alter table jobs_away rename to jobs`); err != nil {
		t.Fatal(err)
	}

	eventually(t, 5*time.Second, "the queued job to be dequeued", func() bool {
		var queued int
		if err := s.db.QueryRow(`select count(*) from jobs`).Scan(&queued); err != nil {
			t.Fatal(err)
		}
		return queued == 0
	})
}
