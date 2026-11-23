//go:build linux

package microvm

import (
	"context"
	"io"
	"log/slog"
	"strings"
	"testing"
	"time"

	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"
)

func TestDebugSSHCommandUsesJumpHost(t *testing.T) {
	got := debugSSHCommand("0.0.0.0:2224", "executor-a.internal", "executor-a", "spindle.example", "job-1")
	want := "ssh -tt -J spindle.example -p 2224 job-1@executor-a"
	if got != want {
		t.Fatalf("debug ssh command = %q, want %q", got, want)
	}
}

func TestDebugSSHCommandUsesExecutorHostWithoutJump(t *testing.T) {
	got := debugSSHCommand("0.0.0.0:22", "executor-a.example", "", "", "job-1")
	want := "ssh -tt job-1@executor-a.example"
	if got != want {
		t.Fatalf("debug ssh command = %q, want %q", got, want)
	}
}

func TestStepEnvironmentPreservesFailedStepContext(t *testing.T) {
	workflow := &models.Workflow{
		Environment: map[string]string{
			"CI":       "true",
			"OVERRIDE": "workflow",
		},
	}
	step := Step{
		environment: map[string]string{
			"OVERRIDE":  "step",
			"STEP_ONLY": "yes",
		},
	}
	unlocked := []secrets.UnlockedSecret{{
		Key:   "SECRET",
		Value: "value",
	}}

	got := make(map[string]string)
	for _, value := range stepEnvironment(workflow, step, unlocked) {
		key, value, ok := strings.Cut(value, "=")
		if ok {
			got[key] = value
		}
	}

	want := map[string]string{
		"HOME":      "/workspace",
		"LOGNAME":   guestWorkflowUser,
		"PATH":      guestBasePATH,
		"USER":      guestWorkflowUser,
		"CI":        "true",
		"OVERRIDE":  "step",
		"STEP_ONLY": "yes",
		"SECRET":    "value",
	}
	for key, value := range want {
		if got[key] != value {
			t.Errorf("%s = %q, want %q", key, got[key], value)
		}
	}
}

func heldTarget(repo, actor string) debugTarget {
	return debugTarget{
		holdRepo:  repo,
		actor:     actor,
		connected: make(chan struct{}),
		released:  make(chan struct{}),
		evicted:   make(chan struct{}),
	}
}

func holdWid(name string) models.WorkflowId {
	return models.WorkflowId{PipelineId: models.PipelineId("p"), Name: name}
}

func TestNewerFailureReplacesAnUnconnectedHold(t *testing.T) {
	e := &Engine{debug: make(map[string]debugTarget)}
	first := heldTarget("did:plc:repo", "did:plc:alice")
	if !e.claimDebugHold(holdWid("first"), first) {
		t.Fatal("first failure was not held")
	}
	// another repo, but the same pusher
	if !e.claimDebugHold(holdWid("second"), heldTarget("did:plc:other", "did:plc:alice")) {
		t.Fatal("newer failure was not held")
	}
	if !isClosed(first.evicted) {
		t.Fatal("the older hold was not told to tear down")
	}
	if _, ok := e.lookupDebugTarget(newDebugHandle(holdWid("first"))); ok {
		t.Fatal("the older hold still accepts debug shells")
	}
}

func TestConnectedHoldIsNeverReplaced(t *testing.T) {
	e := &Engine{debug: make(map[string]debugTarget)}
	first := heldTarget("did:plc:repo", "did:plc:alice")
	e.claimDebugHold(holdWid("first"), first)
	if !e.markDebugConnected(newDebugHandle(holdWid("first"))) {
		t.Fatal("connecting to the hold failed")
	}

	if e.claimDebugHold(holdWid("second"), heldTarget("did:plc:repo", "did:plc:bob")) {
		t.Fatal("a failure in the same repo was held while someone is debugging")
	}
	if isClosed(first.evicted) {
		t.Fatal("the connected hold was torn down")
	}
	if !e.claimDebugHold(holdWid("third"), heldTarget("did:plc:other", "did:plc:bob")) {
		t.Fatal("an unrelated repo and pusher should still get a hold")
	}
}

func TestStopDebugHoldsEndsOnlyUnconnectedHolds(t *testing.T) {
	e := &Engine{debug: make(map[string]debugTarget)}
	idle := heldTarget("did:plc:repo-a", "did:plc:alice")
	busy := heldTarget("did:plc:repo-b", "did:plc:bob")
	e.claimDebugHold(holdWid("idle"), idle)
	e.claimDebugHold(holdWid("busy"), busy)
	e.markDebugConnected(newDebugHandle(holdWid("busy")))

	e.StopDebugHolds()

	if !isClosed(idle.evicted) {
		t.Fatal("the hold nobody connected to was left waiting out its grace window")
	}
	if _, ok := e.lookupDebugTarget(newDebugHandle(holdWid("idle"))); ok {
		t.Fatal("the ended hold still accepts debug shells")
	}
	if isClosed(busy.evicted) {
		t.Fatal("the hold with a shell open was torn down")
	}
}

func TestStopDebugHoldsEndsAWorkflowWaitingOutItsGrace(t *testing.T) {
	cfg := &config.Config{}
	cfg.MicroVMPipelines.DebugSSH.GracePeriod = time.Hour
	e := &Engine{
		cfg:   cfg,
		l:     slog.New(slog.NewTextHandler(io.Discard, nil)),
		debug: make(map[string]debugTarget),
	}
	hold := heldTarget("did:plc:repo", "did:plc:alice")
	hold.maxAliveAt = time.Now().Add(time.Hour)
	e.claimDebugHold(holdWid("failed"), hold)

	retained := make(chan struct{})
	go func() {
		e.maybeRetainForDebug(context.Background(), holdWid("failed"))
		close(retained)
	}()
	e.StopDebugHolds()

	select {
	case <-retained:
	case <-time.After(2 * time.Second):
		t.Fatal("the failed workflow kept waiting out its debug grace after the hold was stopped")
	}
}

func TestNoHoldIsClaimedOnceDebugHoldsStopped(t *testing.T) {
	e := &Engine{debug: make(map[string]debugTarget)}
	e.StopDebugHolds()
	if e.claimDebugHold(holdWid("late"), heldTarget("did:plc:repo", "did:plc:alice")) {
		t.Fatal("a failure after the executor started draining was held")
	}
}

func TestHoldsWithoutAnActorOnlyShareByRepo(t *testing.T) {
	e := &Engine{debug: make(map[string]debugTarget)}
	first := heldTarget("did:plc:repo-a", "")
	e.claimDebugHold(holdWid("first"), first)
	e.claimDebugHold(holdWid("second"), heldTarget("did:plc:repo-b", ""))
	if isClosed(first.evicted) {
		t.Fatal("two repos with no recorded pusher replaced each other")
	}
}

func TestReplacedHoldRefusesAShellThatWasStillOpening(t *testing.T) {
	e := &Engine{debug: make(map[string]debugTarget)}
	e.claimDebugHold(holdWid("first"), heldTarget("did:plc:repo", "did:plc:alice"))
	e.claimDebugHold(holdWid("second"), heldTarget("did:plc:repo", "did:plc:alice"))
	if e.markDebugConnected(newDebugHandle(holdWid("first"))) {
		t.Fatal("a shell connected to a replaced hold")
	}
}
