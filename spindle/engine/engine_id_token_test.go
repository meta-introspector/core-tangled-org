package engine

import (
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	"go.opentelemetry.io/otel"
	otelcodes "go.opentelemetry.io/otel/codes"
	sdktrace "go.opentelemetry.io/otel/sdk/trace"
	"go.opentelemetry.io/otel/sdk/trace/tracetest"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

type tokenEngine struct {
	*echoEngine
	mu    sync.Mutex
	setup map[string]string
}

func (e *tokenEngine) EngineIDTokenAudience() string { return "engine.example" }

func (e *tokenEngine) SetupWorkflow(ctx context.Context, wid models.WorkflowId, wf *models.Workflow, l models.WorkflowLogger) error {
	e.mu.Lock()
	e.setup[wid.Name] = wf.EngineIDToken
	e.mu.Unlock()
	return e.echoEngine.SetupWorkflow(ctx, wid, wf, l)
}

func runTokenEngine(t *testing.T, trusted bool, minted *[]string) *tokenEngine {
	t.Helper()
	eng := &tokenEngine{echoEngine: newEchoEngine(), setup: map[string]string{}}
	var mu sync.Mutex
	_, cleanup, err := startEchoPipelineRecords(eng, &models.Pipeline{
		RepoDid:       "did:plc:boltless",
		TrustedSource: trusted,
		MintIDToken: func(_ time.Duration, audience, engine string) (string, error) {
			mu.Lock()
			defer mu.Unlock()
			*minted = append(*minted, audience+" for "+engine)
			return "token-for-" + audience, nil
		},
	}, workflow.WorkflowSpec{Name: "build"})
	t.Cleanup(cleanup)
	if err != nil {
		t.Fatal(err)
	}
	return eng
}

func TestEngineSignsInWithATokenForItsOwnAudience(t *testing.T) {
	var minted []string
	eng := runTokenEngine(t, true, &minted)

	if got := eng.setup["build"]; got != "token-for-engine.example" {
		t.Fatalf("setup saw engine token %q, want one minted for the engine's audience", got)
	}
	if value := secretValue(eng.runSecrets("build"), models.IDTokenEnvVar); value != "" {
		t.Fatalf("the steps got %s=%q, but the engine's token is the engine's alone", models.IDTokenEnvVar, value)
	}
	for _, s := range eng.runSecrets("build") {
		if s.Value == "token-for-engine.example" {
			t.Fatalf("the engine's token reached the steps as %s", s.Key)
		}
	}
}

func TestTheEnginesTokenIsMintedForTheEngineNotTheSteps(t *testing.T) {
	var minted []string
	eng := runTokenEngine(t, true, &minted)
	if want := "engine.example for " + engineName(eng); len(minted) != 1 || minted[0] != want {
		t.Fatalf("minted %q, want only %q, so the token's subject says it's the engine's", minted, want)
	}
}

func TestUntrustedRunsGetNoEngineToken(t *testing.T) {
	var minted []string
	eng := runTokenEngine(t, false, &minted)

	if got := eng.setup["build"]; got != "" {
		t.Fatalf("a fork run's setup got engine token %q, want none", got)
	}
	if len(minted) != 0 {
		t.Fatalf("minted %v for a fork run, want nothing", minted)
	}
}

func TestAFailedEngineTokenFailsTheWorkflowEverywhereItIsReported(t *testing.T) {
	oldProvider := otel.GetTracerProvider()
	recorder := tracetest.NewSpanRecorder()
	provider := sdktrace.NewTracerProvider(sdktrace.WithSpanProcessor(recorder))
	otel.SetTracerProvider(provider)
	t.Cleanup(func() {
		_ = provider.Shutdown(context.Background())
		otel.SetTracerProvider(oldProvider)
	})

	eng := &tokenEngine{echoEngine: newEchoEngine(), setup: map[string]string{}}
	_, cleanup, err := startEchoPipelineRecords(eng, &models.Pipeline{
		RepoDid:       "did:plc:boltless",
		TrustedSource: true,
		MintIDToken: func(_ time.Duration, audience, _ string) (string, error) {
			return "", errors.New("signing key unavailable")
		},
	}, workflow.WorkflowSpec{Name: "build"})
	t.Cleanup(cleanup)
	if err != nil {
		t.Fatal(err)
	}
	if _, ran := eng.setup["build"]; ran {
		t.Fatal("setup ran without the engine's token")
	}
	found := false
	for _, span := range recorder.Ended() {
		if span.Name() != "workflow.run" {
			continue
		}
		found = true
		if span.Status().Code != otelcodes.Error {
			t.Fatalf("workflow.run span ended %v, want an error", span.Status())
		}
	}
	if !found {
		t.Fatal("no workflow.run span ended")
	}
}
