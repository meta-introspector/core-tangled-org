package engine

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"testing"

	"tangled.org/core/spindle/artifactstore"
	"tangled.org/core/spindle/models"
)

type fakeLogStores []artifactstore.PutResult

func (f fakeLogStores) PutFile(context.Context, string, string) []artifactstore.PutResult { return f }

func TestLocalLogStaysWhenOnlyOneStoreTookTheArchive(t *testing.T) {
	d := newTestDB(t)
	t.Cleanup(func() { d.Close() })
	logDir := t.TempDir()
	wid := models.WorkflowId{PipelineId: "partial", Name: "build"}
	if err := d.CreatePipeline(&models.PipelineRecord{ID: wid.PipelineId, RepoDID: "did:plc:repo"}); err != nil {
		t.Fatal(err)
	}
	path := models.LogFilePath(logDir, "did:plc:repo", wid)
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte("log line\n"), 0o644); err != nil {
		t.Fatal(err)
	}

	l := slog.New(slog.NewTextHandler(io.Discard, nil))
	archiveLogTo(l, fakeLogStores{{}, {Err: errors.New("s3: unreachable")}}, d, logDir, wid, "did:plc:repo")

	if _, err := d.GetFinishedLog("did:plc:repo", wid); err != nil {
		t.Fatalf("no archive row although one store took the log: %v", err)
	}
	if _, err := os.Stat(path); err != nil {
		t.Fatal("the local log was removed although one of the stores failed")
	}
}
