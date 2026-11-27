package engine

import (
	"context"
	"log/slog"
	"testing"
	"time"

	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
)

type slotEngine struct {
	*mockEngine
	acquire func(ctx context.Context, wf *models.Workflow) error
}

func (e *slotEngine) EngineIDTokenAudience() string { return "engine.example" }

func (e *slotEngine) AcquireWorkflowSlot(ctx context.Context, _ models.WorkflowId, wf *models.Workflow, _ AcquireMode) (WorkflowSlot, error) {
	if err := e.acquire(ctx, wf); err != nil {
		return nil, err
	}
	return NoopSlot{}, nil
}

type noRoom struct{}

func (noRoom) Error() string { return "Workspace `w` had no room.\n\nNamespace said: full." }
func (noRoom) Unwrap() error { return ErrTimedOut }

func runSlotEngine(t *testing.T, acquire func(ctx context.Context, wf *models.Workflow) error) []string {
	t.Helper()
	testDB := newTestDB(t)
	eng := &slotEngine{mockEngine: &mockEngine{timeout: time.Minute}, acquire: acquire}
	pipelineId := models.PipelineId("slot-rkey")
	pipeline := &models.Pipeline{
		RepoDid:       "did:plc:repo",
		TrustedSource: true,
		MintIDToken: func(_ time.Duration, audience, _ string) (string, error) {
			return "token-for-" + audience, nil
		},
		Workflows: map[models.Engine][]models.Workflow{
			eng: {{Name: "build", Steps: []models.Step{mockStep{name: "step1"}}}},
		},
	}
	startTestWorkflows(slog.New(slog.DiscardHandler), emptyVault{}, &config.Config{Server: config.Server{LogDir: t.TempDir()}}, nil, nil, testDB, nil, nil, nil, context.Background(), pipeline, pipelineId)
	rows, err := testDB.GetEvents(0, 100)
	if err != nil {
		t.Fatal(err)
	}
	var statuses []string
	for _, r := range rows {
		if r.Pipeline == string(pipelineId) && r.Workflow == "build" {
			s := r.Status
			if r.Error != nil {
				s += ": " + *r.Error
			}
			statuses = append(statuses, s)
		}
	}
	return statuses
}

func TestARunThatTimesOutWaitingForItsSlotNeverRunsAndSaysWhy(t *testing.T) {
	statuses := runSlotEngine(t, func(context.Context, *models.Workflow) error { return noRoom{} })
	want := "timeout: " + noRoom{}.Error()
	if len(statuses) != 1 || statuses[0] != want {
		t.Fatalf("statuses = %q, want only %q", statuses, want)
	}
}

func TestTheEnginesTokenIsMintedBeforeItsSlot(t *testing.T) {
	var token string
	statuses := runSlotEngine(t, func(_ context.Context, wf *models.Workflow) error {
		token = wf.EngineIDToken
		return nil
	})
	if token != "token-for-engine.example" {
		t.Fatalf("the slot saw engine token %q, want one minted for the engine's audience", token)
	}
	if len(statuses) == 0 || statuses[0] != "running" {
		t.Fatalf("statuses = %q, want running once the slot is taken", statuses)
	}
}

func TestABareTimeoutLeavesTheStatusWithoutAMessage(t *testing.T) {
	statuses := runSlotEngine(t, func(context.Context, *models.Workflow) error { return ErrTimedOut })
	if len(statuses) != 1 || statuses[0] != "timeout" {
		t.Fatalf("statuses = %q, want a bare timeout", statuses)
	}
}
