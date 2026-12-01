package xrpc

import (
	"context"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"go.opentelemetry.io/otel/sdk/trace"
	"go.opentelemetry.io/otel/sdk/trace/tracetest"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/observability"
)

func TestXRPCTelemetryRepoVisibility(t *testing.T) {
	for _, want := range []string{"private", "public", "unknown"} {
		t.Run(want, func(t *testing.T) {
			x, id, repo := newOrgPipelineXrpc(t)
			if want == "private" {
				if err := x.Db.SetRepoPrivate(syntax.DID(repo), true); err != nil {
					t.Fatal(err)
				}
			}
			if want == "unknown" {
				repo = "did:plc:missing"
			}
			exporter := tracetest.NewInMemoryExporter()
			tp := trace.NewTracerProvider(trace.WithSyncer(exporter))
			t.Cleanup(func() { tp.Shutdown(context.Background()) })
			metrics := observability.NewMetrics()
			ctx, span := tp.Tracer("test").Start(context.Background(), "HTTP")
			req := httptest.NewRequest(http.MethodGet, "/"+org_tangled.CiGetPipelineNSID+"?repo="+repo+"&pipeline="+id.String(), nil).WithContext(ctx)
			rec := httptest.NewRecorder()
			observability.HTTPMiddleware(metrics)(x.Router()).ServeHTTP(rec, req)
			span.End()
			if spans := exporter.GetSpans(); len(spans) != 1 {
				t.Fatalf("expected one HTTP span, got %+v", spans)
			} else {
				got := ""
				for _, a := range spans[0].Attributes {
					if a.Key == "tangled.visibility" {
						got = a.Value.AsString()
					}
				}
				expected := want
				if want == "private" {
					expected = "unknown"
				}
				if got != expected {
					t.Errorf("exported xrpc span visibility = %q, want %q", got, expected)
				}
			}
			families, err := metrics.Registry().Gather()
			if err != nil {
				t.Fatal(err)
			}
			got := ""
			for _, fam := range families {
				if fam.GetName() != "spindle_http_requests_total" {
					continue
				}
				for _, metric := range fam.GetMetric() {
					for _, l := range metric.GetLabel() {
						if l.GetName() == "tangled.visibility" {
							got = l.GetValue()
						}
					}
				}
			}
			expected := want
			if want == "private" {
				expected = "unknown"
			}
			if got != expected {
				t.Errorf("exported xrpc metric visibility = %q, want %q", got, expected)
			}
		})
	}
}
