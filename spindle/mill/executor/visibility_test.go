package executor

import (
	"bytes"
	"context"
	"log/slog"
	"strings"
	"testing"

	"go.opentelemetry.io/otel"
	sdktrace "go.opentelemetry.io/otel/sdk/trace"
	"go.opentelemetry.io/otel/sdk/trace/tracetest"
	"google.golang.org/protobuf/encoding/protowire"
	"google.golang.org/protobuf/proto"
	"tangled.org/core/spindle/config"
	millv1 "tangled.org/core/spindle/mill/proto/gen"
	"tangled.org/core/spindle/models"
)

func TestExecutorTelemetryLeaseVisibility(t *testing.T) {
	old := otel.GetTracerProvider()
	exp := tracetest.NewInMemoryExporter()
	tp := sdktrace.NewTracerProvider(sdktrace.WithSyncer(exp))
	otel.SetTracerProvider(tp)
	t.Cleanup(func() { otel.SetTracerProvider(old); tp.Shutdown(context.Background()) })
	for _, tc := range []struct{ name, flag, wire, want string }{
		{"private", "private", "", "private"},
		{"public", "public", "", "public"},
		{"legacy unset", "", "", "unknown"},
		{"private fork", "", "private", "private"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			want := tc.want
			exp.Reset()
			var out bytes.Buffer
			e := testExecutor(t)
			e.l = slog.New(slog.NewJSONHandler(&out, nil))
			e.cfg = &config.Config{Server: config.Server{LogDir: t.TempDir()}}
			e.enc = newCaptureEncoder()
			res := &reservation{
				leaseID: "lease-1", wid: models.WorkflowId{PipelineId: "r", Name: "build"},
				realEngine: &fakeEngine{done: make(chan struct{})}, slot: &fakeSlot{},
				wf:       &models.Workflow{Name: "build", Steps: []models.Step{fakeStep{}}},
				pipeline: &models.Pipeline{RepoDid: "did:plc:repo"},
			}
			e.active[res.leaseID] = res
			cl := &millv1.CommitLease{LeaseId: res.leaseID, TelemetryVisibility: tc.wire}
			if tc.flag != "" {
				wire, err := proto.Marshal(cl)
				if err != nil {
					t.Fatal(err)
				}
				wire = protowire.AppendTag(wire, 9, protowire.VarintType)
				var v uint64
				if tc.flag == "private" {
					v = 1
				}
				wire = protowire.AppendVarint(wire, v)
				if err := proto.Unmarshal(wire, cl); err != nil {
					t.Fatal(err)
				}
			}
			e.handleCommit(context.Background(), cl)
			e.jobsWG.Wait()
			if res.stopTail != nil {
				res.stopTail()
			}
			found := map[string]bool{}
			for _, sp := range exp.GetSpans() {
				got := ""
				for _, a := range sp.Attributes {
					if a.Key == "tangled.visibility" {
						got = a.Value.AsString()
					}
				}
				if got != want {
					t.Errorf("exported %s span visibility = %q, want %q", sp.Name, got, want)
				}
				found[sp.Name] = true
			}
			for _, name := range []string{"executor.run", "workflow.run", "step.run"} {
				if !found[name] {
					t.Errorf("missing %s span", name)
				}
			}
			if !strings.Contains(out.String(), `"tangled.visibility":"`+want+`"`) {
				t.Errorf("executor logs lack %q visibility: %s", want, out.String())
			}
		})
	}
}
