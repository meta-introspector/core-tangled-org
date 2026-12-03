package xrpc

import (
	"os"
	"path/filepath"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"tangled.org/core/spindle/models"
)

func TestLogStreamSendsANormalCloseFrameOnceEveryWorkflowSettles(t *testing.T) {
	x, id, repo := newOrgPipelineXrpc(t)
	url, _ := serveLogStream(t, x)
	wid := models.WorkflowId{PipelineId: id, Name: "ci.yml"}

	logPath := models.LogFilePath(x.Config.Server.LogDir, repo, wid)
	if err := os.MkdirAll(filepath.Dir(logPath), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(logPath, []byte("one\ntwo\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := x.Db.StatusSuccess(wid, nil); err != nil {
		t.Fatal(err)
	}

	conn := dialLogs(t, url+"/?repo="+repo+"&pipeline="+id.String()+"&workflows=ci.yml")
	_ = conn.SetReadDeadline(time.Now().Add(10 * time.Second))

	got := 0
	var err error
	for {
		if _, _, err = conn.ReadMessage(); err != nil {
			break
		}
		got++
	}
	if got != 2 {
		t.Fatalf("received %d of 2 log lines", got)
	}
	// without a close frame browsers report an abnormal close and reconnect
	if !websocket.IsCloseError(err, websocket.CloseNormalClosure) {
		t.Fatalf("stream ended with %v, want a normal close frame", err)
	}
}
