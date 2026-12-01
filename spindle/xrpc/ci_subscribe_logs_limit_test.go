package xrpc

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"tangled.org/core/spindle/config"
)

func serveLogStream(t *testing.T, x *testXrpc) (wsURL string, released chan struct{}) {
	t.Helper()
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()
	released = make(chan struct{}, 8)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		x.handleOrgTangledCiSubscribePipelineLogs(w, r)
		released <- struct{}{}
	}))
	t.Cleanup(srv.Close)
	return "ws" + strings.TrimPrefix(srv.URL, "http"), released
}

func dialLogs(t *testing.T, url string) *websocket.Conn {
	t.Helper()
	conn, _, err := websocket.DefaultDialer.Dial(url, nil)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { conn.UnderlyingConn().Close() })
	return conn
}

func TestLogSubscriberCannotSendABigMessage(t *testing.T) {
	x, id, repo := newOrgPipelineXrpc(t)
	url, released := serveLogStream(t, x)
	conn := dialLogs(t, url+"/?repo="+repo+"&pipeline="+id.String()+"&workflows=ci.yml")

	// the server may close mid write, and the error doesn't matter
	_ = conn.WriteMessage(websocket.BinaryMessage, make([]byte, 1<<20))
	select {
	case <-released:
	case <-time.After(5 * time.Second):
		t.Fatal("the handler read a 1MB client message and kept going, want the connection closed")
	}
}
