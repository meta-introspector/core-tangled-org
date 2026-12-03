package logview

import (
	"context"
	"errors"
	"io"
	"os"
	"path/filepath"
	"testing"
	"time"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
)

func TestFollowLooksTheArchiveUpAgainWhenTheLocalLogIsGone(t *testing.T) {
	reader := &recordingReader{contents: map[string]string{"p.log": "archived\n"}}
	lookups := 0
	// the local file goes once the row lands, and the first lookup misses
	lookup := func() (*db.FinishedLog, error) {
		lookups++
		if lookups == 1 {
			return nil, errors.New("no row yet")
		}
		return &db.FinishedLog{Ref: "p.log"}, nil
	}

	rc, err := archiveOrLocal(context.Background(), lookup, reader, filepath.Join(t.TempDir(), "gone.log"), true)
	if err != nil || rc == nil {
		t.Fatalf("archiveOrLocal = %v, %v, want the archived log after a second lookup", rc, err)
	}
	defer rc.Close()
	if got, _ := io.ReadAll(rc); string(got) != "archived\n" {
		t.Fatalf("archived log = %q", got)
	}
	if lookups != 2 {
		t.Fatalf("%d lookups, want 2", lookups)
	}
}

func TestFollowKeepsTheLocalLogWhileThereIsNoArchiveRow(t *testing.T) {
	logPath := filepath.Join(t.TempDir(), "p.log")
	if err := os.WriteFile(logPath, []byte("local\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	lookups := 0
	lookup := func() (*db.FinishedLog, error) {
		lookups++
		return nil, errors.New("no row yet")
	}

	rc, err := archiveOrLocal(context.Background(), lookup, &recordingReader{}, logPath, true)
	if err != nil || rc != nil {
		t.Fatalf("archiveOrLocal = %v, %v, want to follow the local file", rc, err)
	}
	if lookups != 1 {
		t.Fatalf("%d lookups, want 1 while the local file exists", lookups)
	}
}

func TestFinishedWorkflowWithNoLogAndNoArchiveEndsAtOnce(t *testing.T) {
	wid := models.WorkflowId{PipelineId: "never-ran", Name: "build"}
	lines, stop, err := Follow(context.Background(), nil, nil, t.TempDir(), "did:plc:repo", wid, true)
	if err != nil {
		return
	}
	defer stop()
	select {
	case _, ok := <-lines:
		if ok {
			t.Fatal("got a line from a log that doesn't exist")
		}
	case <-time.After(time.Second):
		t.Fatal("the stream of a finished workflow with no log is still open after 1s, want an error or an end")
	}
}
