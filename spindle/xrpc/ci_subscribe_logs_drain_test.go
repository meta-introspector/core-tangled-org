package xrpc

import (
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

func TestLogStreamDeliversTheWholeLogWhenTheWorkflowFinishesMidStream(t *testing.T) {
	x, id, _ := newOrgPipelineXrpc(t)
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()
	wid := models.WorkflowId{PipelineId: id, Name: "ci.yml"}

	// bigger than both socket buffers, so the tail is still sending when the status flips
	const lines = 320_000
	line := strings.Repeat("x", 99) + "\n"
	if err := os.WriteFile(models.LogFilePath(x.Config.Server.LogDir, wid), []byte(strings.Repeat(line, lines)), 0o644); err != nil {
		t.Fatal(err)
	}

	srv := httptest.NewServer(http.HandlerFunc(x.handleOrgTangledCiSubscribePipelineLogs))
	t.Cleanup(srv.Close)
	conn, _, err := websocket.DefaultDialer.Dial("ws"+strings.TrimPrefix(srv.URL, "http")+"/?pipeline="+id.String()+"&workflows=ci.yml", nil)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { conn.UnderlyingConn().Close() })

	// status polls every 2s, so the sleep after the flip has to cover one poll
	time.Sleep(300 * time.Millisecond)
	if err := x.Db.StatusSuccess(wid, nil); err != nil {
		t.Fatal(err)
	}
	time.Sleep(3 * time.Second)

	_ = conn.SetReadDeadline(time.Now().Add(time.Minute))
	got := 0
	for {
		if _, _, err := conn.ReadMessage(); err != nil {
			break
		}
		got++
	}
	if got != lines {
		t.Fatalf("received %d of %d log lines, the stream was cut when the workflow finished", got, lines)
	}
}
