package spindle

import (
	"context"
	"testing"

	"go.opentelemetry.io/otel"
	sdktrace "go.opentelemetry.io/otel/sdk/trace"
	"go.opentelemetry.io/otel/sdk/trace/tracetest"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/workflow"
)

func TestJobTelemetryRepoVisibility(t *testing.T) {
	ctx := context.Background()
	old := otel.GetTracerProvider()
	exp := tracetest.NewInMemoryExporter()
	tp := sdktrace.NewTracerProvider(sdktrace.WithSyncer(exp))
	otel.SetTracerProvider(tp)
	t.Cleanup(func() { otel.SetTracerProvider(old); tp.Shutdown(ctx) })

	for _, want := range []string{"private", "public"} {
		t.Run(want, func(t *testing.T) {
			exp.Reset()
			e := newEnsureEnv(t)
			if want == "private" {
				e.privateManifest(e.spindleDid())
				declareRunFixture(t, e.s, testOwner)
			} else {
				e.serve("public")
				e.ensure(t)
			}
			e.s.metrics = observability.NewMetrics()
			record := &models.PipelineRecord{ID: "visibility", RepoDID: testRepoDid.String()}
			if err := e.s.processPipeline(ctx, testRepoDid, workflow.PipelineSpec{}, record, nil, false); err != nil {
				t.Fatal(err)
			}
			claim, err := e.s.db.ClaimJob(ctx, nil)
			if err != nil || claim == nil {
				t.Fatalf("claim job: got %v, %v", claim, err)
			}
			grant, err := e.s.startClaimedRun(ctx, claim.Id)
			if err != nil {
				t.Fatal(err)
			}
			e.s.runJob(ctx, grant)
			for _, span := range exp.GetSpans() {
				if span.Name != "job.run" {
					continue
				}
				for _, a := range span.Attributes {
					if a.Key == observability.VisibilityKey && a.Value.AsString() == want {
						return
					}
				}
			}
			t.Fatalf("job.run span did not carry %q visibility", want)
		})
	}
}
