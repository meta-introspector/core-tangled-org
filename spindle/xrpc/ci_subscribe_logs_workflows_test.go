package xrpc

import (
	"net/http"
	"net/http/httptest"
	"runtime"
	"strings"
	"testing"
	"time"
)

func TestLogRouteRejectsAWorkflowThePipelineLacks(t *testing.T) {
	x, id, repo := newOrgPipelineXrpc(t)
	w := httptest.NewRecorder()
	r := httptest.NewRequest(http.MethodGet, "/?repo="+repo+"&pipeline="+id.String()+"&workflows=ghost.yml", nil)
	x.handleOrgTangledCiSubscribePipelineLogs(w, r)
	if w.Code != http.StatusNotFound {
		t.Fatalf("status = %d (%s), want 404", w.Code, strings.TrimSpace(w.Body.String()))
	}
}

func TestRepeatedWorkflowParamsCostTheSameAsOne(t *testing.T) {
	x, id, repo := newOrgPipelineXrpc(t)
	url, _ := serveLogStream(t, x)

	before := runtime.NumGoroutine()
	dialLogs(t, url+"/?repo="+repo+"&pipeline="+id.String()+strings.Repeat("&workflows=ci.yml", 500))
	time.Sleep(500 * time.Millisecond)

	if delta := runtime.NumGoroutine() - before; delta > 40 {
		t.Fatalf("one connection with 500 copies of a workflow holds %d goroutines, want at most 40", delta)
	}
}
