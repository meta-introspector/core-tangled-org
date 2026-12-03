package logview

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"tangled.org/core/spindle/models"
)

func TestStopReleasesATailWhoseReaderLeft(t *testing.T) {
	dir := t.TempDir()
	wid := models.WorkflowId{PipelineId: models.PipelineId("p"), Name: "build.yml"}
	const repoDID = "did:plc:repo"
	logPath := models.LogFilePath(dir, repoDID, wid)
	if err := os.MkdirAll(filepath.Dir(logPath), 0o700); err != nil {
		t.Fatal(err)
	}
	var b strings.Builder
	for i := range 2000 {
		fmt.Fprintf(&b, "line %d\n", i)
	}
	if err := os.WriteFile(logPath, []byte(b.String()), 0o644); err != nil {
		t.Fatal(err)
	}

	lines, stop, err := Follow(context.Background(), nil, nil, dir, repoDID, wid, false)
	if err != nil {
		t.Fatal(err)
	}
	if line := <-lines; line == nil || line.Text != "line 0" {
		t.Fatalf("first line = %#v", line)
	}
	// the tail has to be stuck on the send before stop runs
	time.Sleep(200 * time.Millisecond)

	stopped := make(chan struct{})
	go func() {
		stop()
		close(stopped)
	}()
	select {
	case <-stopped:
	case <-time.After(5 * time.Second):
		t.Fatal("stop did not return, the tail goroutine is stuck sending to a reader that left")
	}

	if fds, err := os.ReadDir("/proc/self/fd"); err == nil {
		deadline := time.Now().Add(2 * time.Second)
		for tailOpen(fds, logPath) && time.Now().Before(deadline) {
			time.Sleep(20 * time.Millisecond)
			fds, _ = os.ReadDir("/proc/self/fd")
		}
		if tailOpen(fds, logPath) {
			t.Fatal("the log file is still open after stop")
		}
	}
}

func tailOpen(fds []os.DirEntry, path string) bool {
	for _, fd := range fds {
		if target, err := os.Readlink(filepath.Join("/proc/self/fd", fd.Name())); err == nil && target == path {
			return true
		}
	}
	return false
}
