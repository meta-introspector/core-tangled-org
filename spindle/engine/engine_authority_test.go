package engine

import (
	"context"
	"errors"
	"log/slog"
	"sync/atomic"
	"testing"
	"time"

	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
)

func TestAWorkflowWithoutAuthorityNeverReachesItsSlotOrSteps(t *testing.T) {
	for _, tc := range []struct {
		name string
		// whether the authority still holds when the slot is asked for
		atSlot bool
	}{
		{"refused before the slot", false},
		{"lost while waiting for the slot", true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var revoked, slotted, minted atomic.Bool
			revoked.Store(!tc.atSlot)
			eng := &slotEngine{mockEngine: &mockEngine{timeout: time.Minute}, acquire: func(context.Context, *models.Workflow) error {
				slotted.Store(true)
				revoked.Store(true)
				return nil
			}}
			pipeline := &models.Pipeline{
				RepoDid:       "did:plc:repo",
				TrustedSource: true,
				RepoPrivate:   true,
				CheckAuthority: func(context.Context) error {
					if revoked.Load() {
						return errors.New("repo not found")
					}
					return nil
				},
				MintIDToken: func(time.Duration, string, string) (string, error) {
					minted.Store(true)
					return "token", nil
				},
				Workflows: map[models.Engine][]models.Workflow{
					eng: {{Name: "build", Steps: []models.Step{mockStep{name: "step1"}}}},
				},
			}
			startTestWorkflows(slog.New(slog.DiscardHandler), nil, &config.Config{Server: config.Server{LogDir: t.TempDir()}}, nil, nil, newTestDB(t), nil, nil, nil, context.Background(), pipeline, "authority-rkey")
			eng.mu.Lock()
			steps := len(eng.runStepCalls)
			eng.mu.Unlock()
			if slotted.Load() != tc.atSlot || minted.Load() != tc.atSlot || steps != 0 {
				t.Fatalf("slot %v, id token %v, %d steps", slotted.Load(), minted.Load(), steps)
			}
		})
	}
}
