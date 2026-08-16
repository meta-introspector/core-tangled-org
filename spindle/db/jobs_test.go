package db

import (
	"context"
	"path/filepath"
	"testing"

	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/models"
)

func TestJobTraceContextSurvivesEnqueue(t *testing.T) {
	ctx := context.Background()
	database, err := Make(ctx, filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { database.Close() })

	pipelineID := models.PipelineId{Knot: "knot.example.com", Rkey: "pipeline"}
	const traceparent = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01"
	const tracestate = "vendor=value"
	if err := database.EnqueueJob(
		ctx,
		"did:web:repo.example.com",
		pipelineID,
		&tangled.Pipeline_TriggerRepo{},
		tangled.Pipeline{},
		traceparent,
		tracestate,
	); err != nil {
		t.Fatal(err)
	}

	job, err := database.DequeueJob(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if job == nil {
		t.Fatal("dequeued job is nil")
	}
	if job.Traceparent != traceparent || job.Tracestate != tracestate {
		t.Fatalf("trace context = (%q, %q), want (%q, %q)", job.Traceparent, job.Tracestate, traceparent, tracestate)
	}
}
