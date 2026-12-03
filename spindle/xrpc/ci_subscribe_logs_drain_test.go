package xrpc

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"tangled.org/core/spindle/models"
)

func TestLogStreamDeliversTheWholeLogWhenTheWorkflowFinishesMidStream(t *testing.T) {
	x, id, repo := newOrgPipelineXrpc(t)
	url, _ := serveLogStream(t, x)
	wid := models.WorkflowId{PipelineId: id, Name: "ci.yml"}

	// has to beat both socket buffers, otherwise the tail is done before the flip
	const lines = 320_000
	line := strings.Repeat("x", 99) + "\n"
	logPath := models.LogFilePath(x.Config.Server.LogDir, repo, wid)
	if err := os.MkdirAll(filepath.Dir(logPath), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(logPath, []byte(strings.Repeat(line, lines)), 0o644); err != nil {
		t.Fatal(err)
	}

	conn := dialLogs(t, url+"/?repo="+repo+"&pipeline="+id.String()+"&workflows=ci.yml")

	// the sleep after the flip has to outlast a 2s status poll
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
