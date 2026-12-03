package xrpc

import (
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"tangled.org/core/spindle/models"
)

func TestLogSubscriberThatStopsReadingReleasesItsHandler(t *testing.T) {
	x, id, repo := newOrgPipelineXrpc(t)
	url, released := serveLogStream(t, x)

	// backlog has to outrun the socket buffers or the stall never shows
	line := strings.Repeat("x", 4000) + "\n"
	logPath := models.LogFilePath(x.Config.Server.LogDir, repo, models.WorkflowId{PipelineId: id, Name: "ci.yml"})
	if err := os.MkdirAll(filepath.Dir(logPath), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(logPath, []byte(strings.Repeat(line, 8000)), 0o644); err != nil {
		t.Fatal(err)
	}

	prev := logWriteTimeout
	logWriteTimeout = 300 * time.Millisecond
	t.Cleanup(func() { logWriteTimeout = prev })

	dialer := websocket.Dialer{NetDial: func(network, addr string) (net.Conn, error) {
		c, err := net.Dial(network, addr)
		if tcp, ok := c.(*net.TCPConn); ok {
			_ = tcp.SetReadBuffer(4096)
		}
		return c, err
	}}
	conn, _, err := dialer.Dial(url+"/?repo="+repo+"&pipeline="+id.String()+"&workflows=ci.yml", nil)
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
