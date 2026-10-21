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

func TestLogSubscriberCannotSendABigMessage(t *testing.T) {
	x, id, _ := newOrgPipelineXrpc(t)
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()

	released := make(chan struct{})
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		x.handleOrgTangledCiSubscribePipelineLogs(w, r)
		close(released)
	}))
	t.Cleanup(srv.Close)

	url := "ws" + strings.TrimPrefix(srv.URL, "http") + "/?pipeline=" + id.String() + "&workflows=ci.yml"
	conn, _, err := websocket.DefaultDialer.Dial(url, nil)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { conn.UnderlyingConn().Close() })

	// the server can close mid-write, so the error doesn't matter
	_ = conn.WriteMessage(websocket.BinaryMessage, make([]byte, 1<<20))
	select {
	case <-released:
	case <-time.After(5 * time.Second):
		t.Fatal("the handler read a 1MB client message and kept going, want the connection closed")
	}
}
