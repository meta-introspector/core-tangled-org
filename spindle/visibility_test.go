package spindle

import (
	"bytes"
	"context"
	"log/slog"
	"path/filepath"
	"strings"
	"testing"

	"go.opentelemetry.io/otel"
	sdktrace "go.opentelemetry.io/otel/sdk/trace"
	"go.opentelemetry.io/otel/sdk/trace/tracetest"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

func TestJobTelemetryRepoVisibility(t *testing.T) {
	d, err := db.Make(context.Background(), filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	for _, repo := range []db.Repo{
		{Knot: "knot", Owner: "did:plc:owner", Rkey: "public", RepoDid: "did:plc:public"},
		{Knot: "knot", Owner: "did:plc:owner", Rkey: "private", RepoDid: "did:plc:private"},
	} {
		if err := d.AddRepo(repo); err != nil {
			t.Fatal(err)
		}
	}
	if err := d.SetRepoPrivate("did:plc:private", true); err != nil {
		t.Fatal(err)
	}
	const privateRun = models.PipelineId("private-run")
	if err := d.SetRepoPrivate("did:plc:public", true); err != nil {
		t.Fatal(err)
	}
	if err := d.CreatePipeline(&models.PipelineRecord{ID: privateRun, RepoDID: "did:plc:public"}); err != nil {
		t.Fatal(err)
	}
	if err := d.SetRepoPrivate("did:plc:public", false); err != nil {
		t.Fatal(err)
	}
	old := otel.GetTracerProvider()
	exp := tracetest.NewInMemoryExporter()
	tp := sdktrace.NewTracerProvider(sdktrace.WithSyncer(exp))
	otel.SetTracerProvider(tp)
	t.Cleanup(func() { otel.SetTracerProvider(old); tp.Shutdown(context.Background()) })
	for _, tc := range []struct {
		name, repo, source, want string
		pipeline                 models.PipelineId
	}{
		{"private", "did:plc:private", "", "private", ""},
		{"public", "did:plc:public", "", "public", ""},
		{"unknown", "did:plc:missing", "", "unknown", ""},
		{"private source", "did:plc:public", "did:plc:private", "private", ""},
		{"unknown source", "did:plc:public", "did:plc:missing", "unknown", ""},
		{"private target", "did:plc:private", "did:plc:missing", "private", ""},
		{"private run after publish", "did:plc:public", "", "private", privateRun},
		{"unknown run", "did:plc:public", "", "unknown", "missing"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			want := tc.want
			exp.Reset()
			var out bytes.Buffer
			s := &Spindle{db: d, l: slog.New(slog.NewJSONHandler(&out, nil))}
			job := &db.JobRow{RepoDid: tc.repo, PipelineId: tc.pipeline}
			if tc.source != "" {
				job.SourceRepo = &workflow.TriggerRepo{RepoDid: &tc.source}
			}
			s.runJob(context.Background(), job)
			spans := exp.GetSpans()
			if len(spans) != 1 || spans[0].Name != "job.run" {
				t.Fatalf("expected job.run, got %+v", spans)
			}
			got := ""
			for _, a := range spans[0].Attributes {
				if a.Key == "tangled.visibility" {
					got = a.Value.AsString()
				}
			}
			if got != want {
				t.Errorf("exported job span visibility = %q, want %q", got, want)
			}
			if !strings.Contains(out.String(), `"tangled.visibility":"`+want+`"`) {
				t.Errorf("job logs lack %q visibility: %s", want, out.String())
			}
		})
	}
}
