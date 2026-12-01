package observability

import (
	"context"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"testing"

	otellog "go.opentelemetry.io/otel/log"
	sdklog "go.opentelemetry.io/otel/sdk/log"
	corelog "tangled.org/core/log"
)

type visibilityTestExporter struct{ records []sdklog.Record }

func (e *visibilityTestExporter) Export(_ context.Context, records []sdklog.Record) error {
	for _, r := range records {
		e.records = append(e.records, r.Clone())
	}
	return nil
}
func (*visibilityTestExporter) Shutdown(context.Context) error   { return nil }
func (*visibilityTestExporter) ForceFlush(context.Context) error { return nil }

func TestRequestLogVisibilityAtEmission(t *testing.T) {
	exporter := &visibilityTestExporter{}
	provider := sdklog.NewLoggerProvider(sdklog.WithProcessor(visibilityProcessor{sdklog.NewSimpleProcessor(exporter)}))
	t.Cleanup(func() { _ = provider.Shutdown(context.Background()) })
	l := slog.New(corelog.NewOtelHandler(provider, "test")).With("repo", "did:plc:example")
	for _, want := range []Visibility{VisibilityPrivate, VisibilityPublic, VisibilityUnknown} {
		WithRequestVisibility(http.HandlerFunc(func(_ http.ResponseWriter, r *http.Request) {
			l.InfoContext(r.Context(), "before lookup")
			SetRequestVisibility(r.Context(), want)
			l.InfoContext(r.Context(), "after lookup")
		})).ServeHTTP(httptest.NewRecorder(), httptest.NewRequest(http.MethodGet, "/", nil))
	}
	for i, want := range []Visibility{VisibilityUnknown, VisibilityPrivate, VisibilityUnknown, VisibilityPublic, VisibilityUnknown, VisibilityUnknown} {
		if len(exporter.records) <= i {
			t.Fatalf("missing exported log record %d", i)
		}
		got := map[string]string{}
		exporter.records[i].WalkAttributes(func(a otellog.KeyValue) bool { got[a.Key] = a.Value.AsString(); return true })
		if got[VisibilityKey] != string(want) || got["repo"] != "did:plc:example" {
			t.Errorf("exported log %d attributes = %v, want visibility %q and original repo attr", i, got, want)
		}
	}
}
