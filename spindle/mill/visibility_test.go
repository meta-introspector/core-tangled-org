package mill

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/prometheus/client_golang/prometheus/promhttp"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/observability"
)

func TestMillWorkflowMetricRepoVisibility(t *testing.T) {
	m, d := restoreTestMill(t, Config{})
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
	for _, v := range []string{"private", "public", "unknown"} {
		repo := "did:plc:" + v
		ctx := context.Background()
		ctx = observability.WithVisibility(ctx, observability.RepoVisibility(ctx, d, syntax.DID(repo)))
		m.joinPlacement(ctx, "did:plc:owner", repo, "dummy")
	}
	metrics := observability.NewMetrics()
	metrics.RegisterMillWorkflows(m.workflowCounts)
	req := httptest.NewRequest(http.MethodGet, "/metrics", nil)
	req.Header.Set("Accept", "text/plain;version=1.0.0;escaping=allow-utf-8")
	w := httptest.NewRecorder()
	promhttp.HandlerFor(metrics.Registry(), promhttp.HandlerOpts{}).ServeHTTP(w, req)
	if w.Code != http.StatusOK || !strings.Contains(w.Body.String(), `"tangled.visibility"="private"`) {
		t.Errorf("utf8 scrape did not retain the visibility label: code %d", w.Code)
	}
	families, err := metrics.Registry().Gather()
	if err != nil {
		t.Fatal(err)
	}
	got := map[string]string{}
	for _, fam := range families {
		if fam.GetName() != "spindle_mill_workflows" {
			continue
		}
		for _, metric := range fam.GetMetric() {
			var repo, visibility string
			for _, l := range metric.GetLabel() {
				switch l.GetName() {
				case "repo_did":
					repo = l.GetValue()
				case "tangled.visibility":
					visibility = l.GetValue()
				}
			}
			got[repo] = visibility
		}
	}
	for _, want := range []string{"private", "public", "unknown"} {
		if v := got["did:plc:"+want]; v != want {
			t.Errorf("exported %s workflow metric visibility = %q, want %q", want, v, want)
		}
	}
}
