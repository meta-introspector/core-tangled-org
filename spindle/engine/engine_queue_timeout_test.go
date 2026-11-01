package engine

import (
	"context"
	"log/slog"
	"os"
	"sync"
	"testing"
	"time"

	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
)

// runQueued starts workflows a and b behind a single slot and returns the db to inspect them in
func runQueued(t *testing.T, timeout time.Duration, runStep func(ctx context.Context, wid models.WorkflowId) error, during func(holder, waiter models.WorkflowId)) (statuses map[string]models.StatusKind) {
	t.Helper()
	testDB := newTestDB(t)
	eng := &slottedEngine{mockEngine: &mockEngine{timeout: timeout}, slots: NewSemaphoreSlotter(1)}
	first := make(chan models.WorkflowId, 1)
	var once sync.Once
	eng.runStepFunc = func(ctx context.Context, wid models.WorkflowId, _ int, _ models.WorkflowLogger) error {
		once.Do(func() { first <- wid })
		return runStep(ctx, wid)
	}

	pipelineId := models.PipelineId("queue-timeout")
	step := []models.Step{mockStep{name: "step"}}
	pipeline := &models.Pipeline{Workflows: map[models.Engine][]models.Workflow{
		eng: {{Name: "a", Steps: step}, {Name: "b", Steps: step}},
	}}
	cfg := &config.Config{Server: config.Server{LogDir: t.TempDir()}}

	var wg sync.WaitGroup
	wg.Go(func() {
		StartWorkflows(slog.New(slog.NewTextHandler(os.Stderr, nil)), nil, cfg, nil, nil, testDB, nil, nil, nil, context.Background(), pipeline, pipelineId)
	})
	if during != nil {
		holder := <-first
		waiter := models.WorkflowId{PipelineId: pipelineId, Name: "a"}
		if holder.Name == "a" {
			waiter.Name = "b"
		}
		during(holder, waiter)
	}
	wg.Wait()

	statuses = map[string]models.StatusKind{}
	for _, name := range []string{"a", "b"} {
		st, err := testDB.GetStatus(models.WorkflowId{PipelineId: pipelineId, Name: name})
		if err != nil {
			t.Fatalf("GetStatus(%s) error = %v", name, err)
		}
		statuses[name] = st
	}
	return statuses
}

func TestQueueWaitDoesNotCountAgainstTheWorkflowTimeout(t *testing.T) {
	// each run takes 250ms. the second one finishes 500ms after both were queued, past the 400ms timeout
	statuses := runQueued(t, 400*time.Millisecond, func(ctx context.Context, _ models.WorkflowId) error {
		select {
		case <-time.After(250 * time.Millisecond):
			return nil
		case <-ctx.Done():
			return ctx.Err()
		}
	}, nil)
	for name, st := range statuses {
		if st != models.StatusKindSuccess {
			t.Errorf("workflow %s status = %s, want success", name, st)
		}
	}
}

func TestWorkflowThatRunsPastItsTimeoutAfterQueueingStillTimesOut(t *testing.T) {
	timeout := 400 * time.Millisecond
	var mu sync.Mutex
	var ran time.Duration
	holderSeen := false
	statuses := runQueued(t, timeout, func(ctx context.Context, _ models.WorkflowId) error {
		mu.Lock()
		holder := !holderSeen
		holderSeen = true
		mu.Unlock()
		if holder {
			time.Sleep(250 * time.Millisecond)
			return nil
		}
		start := time.Now()
		<-ctx.Done()
		mu.Lock()
		ran = time.Since(start)
		mu.Unlock()
		return ctx.Err()
	}, nil)

	timedOut := 0
	for _, st := range statuses {
		if st == models.StatusKindTimeout {
			timedOut++
		}
	}
	if timedOut != 1 {
		t.Errorf("statuses = %v, want exactly one timeout", statuses)
	}
	if ran < timeout-50*time.Millisecond {
		t.Errorf("queued workflow ran for %s before timing out, want about %s", ran, timeout)
	}
}

func TestCancelInterruptsAQueuedWorkflow(t *testing.T) {
	release := make(chan struct{})
	var mu sync.Mutex
	var ranSteps []string
	statuses := runQueued(t, 5*time.Second, func(ctx context.Context, wid models.WorkflowId) error {
		mu.Lock()
		ranSteps = append(ranSteps, wid.Name)
		mu.Unlock()
		select {
		case <-release:
			return nil
		case <-ctx.Done():
			return ctx.Err()
		}
	}, func(_, waiter models.WorkflowId) {
		// nothing reports when b starts waiting for the slot. this sleep gives it time to get there
		time.Sleep(300 * time.Millisecond)
		CancelWorkflow(waiter)
		time.Sleep(100 * time.Millisecond)
		close(release)
	})

	if len(ranSteps) != 1 {
		t.Errorf("steps ran for %v, want only the slot holder", ranSteps)
	}
	cancelled := 0
	for _, st := range statuses {
		if st == models.StatusKindCancelled {
			cancelled++
		}
	}
	if cancelled != 1 {
		t.Errorf("statuses = %v, want exactly one cancelled", statuses)
	}
}
