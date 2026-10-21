package xrpc

import (
	"net/http"
	"net/http/httptest"
	"runtime"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"tangled.org/core/spindle/config"
)

func TestLegacyLogRouteRejectsAWorkflowThePipelineLacks(t *testing.T) {
	x, id, _ := newOrgPipelineXrpc(t)
	w := httptest.NewRecorder()
	r := httptest.NewRequest(http.MethodGet, "/?pipeline="+id.String()+"&workflows=ghost.yml", nil)
	x.HandleCiSubscribePipelineLogs(w, r)
	if w.Code != http.StatusNotFound {
		t.Fatalf("status = %d (%s), want 404", w.Code, strings.TrimSpace(w.Body.String()))
	}
}

func TestRepeatedWorkflowParamsCostTheSameAsOne(t *testing.T) {
	x, id, _ := newOrgPipelineXrpc(t)
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()
	srv := httptest.NewServer(http.HandlerFunc(x.handleOrgTangledCiSubscribePipelineLogs))
	t.Cleanup(srv.Close)

	before := runtime.NumGoroutine()
	url := "ws" + strings.TrimPrefix(srv.URL, "http") + "/?pipeline=" + id.String() + strings.Repeat("&workflows=ci.yml", 500)
	conn, _, err := websocket.DefaultDialer.Dial(url, nil)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { conn.UnderlyingConn().Close() })
	time.Sleep(500 * time.Millisecond)

	if delta := runtime.NumGoroutine() - before; delta > 40 {
		t.Fatalf("one connection with 500 copies of a workflow holds %d goroutines, want at most 40", delta)
	}
}
