package xrpc

import (
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
)

func TestLogSubscriberThatStopsReadingReleasesItsHandler(t *testing.T) {
	x, id, _ := newOrgPipelineXrpc(t)
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()

	// needs more backlog than the socket buffers hold, or the stall never shows
	line := strings.Repeat("x", 4000) + "\n"
	logPath := models.LogFilePath(x.Config.Server.LogDir, models.WorkflowId{PipelineId: id, Name: "ci.yml"})
	if err := os.WriteFile(logPath, []byte(strings.Repeat(line, 8000)), 0o644); err != nil {
		t.Fatal(err)
	}

	prev := logWriteTimeout
	logWriteTimeout = 300 * time.Millisecond
	t.Cleanup(func() { logWriteTimeout = prev })

	released := make(chan struct{})
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		x.handleOrgTangledCiSubscribePipelineLogs(w, r)
		close(released)
	}))
	t.Cleanup(srv.Close)

	dialer := websocket.Dialer{NetDial: func(network, addr string) (net.Conn, error) {
		c, err := net.Dial(network, addr)
		if tcp, ok := c.(*net.TCPConn); ok {
			_ = tcp.SetReadBuffer(4096)
		}
		return c, err
	}}
	url := "ws" + strings.TrimPrefix(srv.URL, "http") + "/?pipeline=" + id.String() + "&workflows=ci.yml"
	conn, _, err := dialer.Dial(url, nil)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { conn.UnderlyingConn().Close() })

	select {
	case <-released:
	case <-time.After(10 * time.Second):
		t.Fatal("the handler is still running 10s after its client stopped reading, a stalled write never times out")
	}
}
