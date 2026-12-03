package engine

import (
	"context"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"testing"

	"tangled.org/core/spindle/artifactstore"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
)

func TestArchivedWorkflowLogLeavesLocalDisk(t *testing.T) {
	d := newTestDB(t)
	t.Cleanup(func() { d.Close() })
	logDir := t.TempDir()
	stores, err := artifactstore.NewStores(config.ArtifactStores{Disk: config.ArtifactStoreDisk{Dir: t.TempDir()}}, "", "")
	if err != nil {
		t.Fatal(err)
	}
	wid := models.WorkflowId{PipelineId: "archived", Name: "build"}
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

	archiveWorkflowLog(slog.New(slog.NewTextHandler(io.Discard, nil)), stores, d, logDir, wid, "did:plc:repo")

	fl, err := d.GetFinishedLog("did:plc:repo", wid)
	if err != nil {
		t.Fatalf("no archive row after archiving: %v", err)
	}
	rc, err := stores.Open(context.Background(), fl.Ref)
	if err != nil {
		t.Fatalf("archived object is unreadable: %v", err)
	}
	rc.Close()
	if _, err := os.Stat(path); err == nil {
		t.Fatal("the local log is still on disk after a successful archive")
	}
}
