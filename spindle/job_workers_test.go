package spindle

import (
	"context"
	"errors"
	"net/http"
	"sync/atomic"
	"testing"
	"time"

	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/pipeline"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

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
			s := publicWorkerSpindle(t)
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
	s := publicWorkerSpindle(t)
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

func TestQueuedPrivateJobRechecksAuthority(t *testing.T) {
	for _, tc := range []struct {
		name    string
		change  func(*ensureEnv)
		wantRun bool
	}{
		{"still allowed", func(*ensureEnv) {}, true},
		{"collaborator removed", func(e *ensureEnv) { e.revoke(testBob) }, false},
		{"spindle changed", func(e *ensureEnv) { e.privateManifest("did:web:elsewhere") }, false},
		{"knot recovers", func(e *ensureEnv) {
			var seen atomic.Bool
			e.knot.beforeAnswer = func(_ *http.Request) {
				e.knot.mu.Lock()
				e.knot.failing = !seen.Swap(true)
				e.knot.mu.Unlock()
			}
		}, true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			e := newEnsureEnv(t)
			e.privateManifest(e.spindleDid())
			e.grant(testBob)
			ctx, cancel := context.WithCancel(context.Background())
			defer cancel()
			e.s.rootCtx = ctx
			declareRunFixture(t, e.s, testOwner)
			runner := &grantEngine{}
			e.s.engs["dummy"] = runner
			e.s.metrics = observability.NewMetrics()
			e.s.oidc = oidcTestIssuer(t)
			e.s.jobWake = make(chan struct{}, 1)
			e.s.cfg.Server.MaxJobCount = 1
			repo, bob := testRepoDid.String(), testBob.String()
			audience := oidcTestAudience
			spec := workflow.PipelineSpec{
				TriggerMetadata: &workflow.TriggerMetadata{
					Kind: string(workflow.TriggerKindManual), Actor: &bob,
					Manual: &workflow.ManualTriggerData{Sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
					Repo:   &workflow.TriggerRepo{Did: testOwner.String(), RepoDid: &repo},
				},
				Workflows: []*workflow.WorkflowSpec{{Name: "build", Engine: "dummy", Raw: trustWorkflow, Audience: &audience}},
			}
			const id models.PipelineId = "private-job"
			record, err := pipeline.FromTangled(id, time.Now(), spec)
			if err != nil {
				t.Fatal(err)
			}
			if err := e.s.processPipeline(ctx, testRepoDid, spec, record, nil, false); err != nil {
				t.Fatal(err)
			}
			tc.change(e)
			e.s.StartJobWorkers(ctx)
			t.Cleanup(func() { cancel(); e.s.jobWorkers.Wait() })
			wid := models.WorkflowId{PipelineId: id, Name: "build"}
			eventually(t, 5*time.Second, "the job to reach a terminal status", func() bool {
				status, err := e.s.db.GetStatus(wid)
				return err == nil && status.IsFinish()
			})
			runner.mu.Lock()
			defer runner.mu.Unlock()
			if runner.ran != tc.wantRun {
				t.Fatalf("workflow ran = %v, want %v", runner.ran, tc.wantRun)
			}
			if tc.wantRun && !runner.grant.has(models.IDTokenEnvVar) {
				t.Fatal("authorized private workflow did not receive its configured id token")
			}
		})
	}
}

func publicWorkerSpindle(t *testing.T) *Spindle {
	t.Helper()
	s := newWipeTestSpindle(t)
	s.cfg.Server.Admission = config.AdmissionOpen
	repo := db.Repo{RepoDid: testRepoDid, Owner: testOwner, Knot: "knot.example", Rkey: "repo"}
	if err := s.db.AddRepo(repo); err != nil {
		t.Fatal(err)
	}
	if err := s.db.ConfirmPublicRepo(repo); err != nil {
		t.Fatal(err)
	}
	return s
}

func TestPrivateJobHandoffBlipRetainsTheClaim(t *testing.T) {
	e := newEnsureEnv(t)
	e.privateManifest(e.spindleDid())
	declareRunFixture(t, e.s, testOwner)
	ctx := t.Context()
	record := &models.PipelineRecord{ID: "blip", RepoDID: testRepoDid.String()}
	if err := e.s.processPipeline(ctx, testRepoDid, workflow.PipelineSpec{}, record, nil, false); err != nil {
		t.Fatal(err)
	}
	a := e.s.repoAccess()
	job, err := e.s.db.ClaimJob(ctx, nil)
	if err != nil || job == nil {
		t.Fatalf("take claim: %v, %v", job, err)
	}
	grant, err := a.ClaimRun(ctx, job.Id)
	if err != nil {
		t.Fatal(err)
	}
	e.knot.failing = true
	if _, err := grant.Start(ctx); !errors.Is(err, repoaccess.ErrAuthorityUnavailable) {
		t.Fatalf("start during a knot blip: %v, want transient refusal", err)
	}
	e.knot.failing = false
	if _, err := grant.Start(ctx); err != nil {
		t.Fatalf("start after recovery: %v", err)
	}
}

func TestClaimDeferralUsesTheQueueClock(t *testing.T) {
	s := publicWorkerSpindle(t)
	now := time.Now().Add(time.Hour)
	s.access = repoaccess.NewLive(s.db, s.knots, &s.cfg.Server, s, func() time.Time { return now })
	a := s.repoAccess()
	ctx := t.Context()
	record := &models.PipelineRecord{ID: "retry-clock", RepoDID: testRepoDid.String()}
	if err := s.db.EnqueuePipeline(ctx, record.RepoDID, record, nil, workflow.PipelineSpec{}, false, "", "", nil); err != nil {
		t.Fatal(err)
	}
	var jobID int64
	if err := s.db.QueryRow(`select id from jobs where pipeline_id = ?`, record.ID).Scan(&jobID); err != nil {
		t.Fatal(err)
	}
	claim, err := a.NextJob(ctx, nil)
	if err != nil || claim == nil {
		t.Fatalf("claim = %v, %v", claim, err)
	}
	if err := a.DeferClaim(ctx, jobID, s.n); err != nil {
		t.Fatal(err)
	}
	if due, err := a.NextJobRetry(ctx); err != nil || !due.Equal(now.Add(time.Second)) {
		t.Fatalf("retry due = %v, %v, want %v", due, err, now.Add(time.Second))
	}
	now = now.Add(3 * time.Minute)
	claim, err = a.NextJob(ctx, nil)
	if err != nil || claim == nil {
		t.Fatalf("recovery claim = %v, %v", claim, err)
	}
	if err := a.DeferClaim(ctx, jobID, s.n); err != nil {
		t.Fatal(err)
	}
	if due, err := a.NextJobRetry(ctx); err != nil || due.IsZero() {
		t.Fatalf("outage after three minutes was not retried: %v, %v", due, err)
	}
}
