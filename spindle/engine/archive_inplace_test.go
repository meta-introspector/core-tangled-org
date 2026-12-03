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

func TestLogThatIsItsOwnArchiveStays(t *testing.T) {
	linked := func(t *testing.T, dir string) string {
		link := filepath.Join(t.TempDir(), "link")
		if err := os.Symlink(dir, link); err != nil {
			t.Fatal(err)
		}
		return link
	}
	relative := func(t *testing.T, dir string) string {
		wd, err := os.Getwd()
		if err != nil {
			t.Fatal(err)
		}
		rel, err := filepath.Rel(wd, dir)
		if err != nil {
			t.Fatal(err)
		}
		return rel + "/"
	}
	for _, tc := range []struct {
		name string
		dirs func(t *testing.T, dir string) (logDir, diskDir, fallback string)
	}{
		{"standalone default", func(t *testing.T, dir string) (string, string, string) { return dir, "", dir }},
		{"disk dir is the log dir", func(t *testing.T, dir string) (string, string, string) { return dir, dir, "" }},
		{"log dir links to the disk dir", func(t *testing.T, dir string) (string, string, string) { return linked(t, dir), dir, "" }},
		{"disk dir links to the log dir", func(t *testing.T, dir string) (string, string, string) { return dir, linked(t, dir), "" }},
		{"relative disk dir with a slash", func(t *testing.T, dir string) (string, string, string) { return dir, relative(t, dir), "" }},
	} {
		t.Run(tc.name, func(t *testing.T) {
			d := newTestDB(t)
			t.Cleanup(func() { d.Close() })
			logDir, diskDir, fallback := tc.dirs(t, t.TempDir())
			stores, err := artifactstore.NewStores(config.ArtifactStores{Disk: config.ArtifactStoreDisk{Dir: diskDir}}, fallback, "")
			if err != nil {
				t.Fatal(err)
			}
			wid := models.WorkflowId{PipelineId: "in-place", Name: "build"}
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
				t.Fatalf("no archive row: %v", err)
			}
			if _, err := os.Stat(path); err != nil {
				t.Fatalf("the log was removed although it is the archive: %v", err)
			}
			rc, err := stores.Open(context.Background(), fl.Ref)
			if err != nil {
				t.Fatalf("the archive is unreadable: %v", err)
			}
			defer rc.Close()
			if got, _ := io.ReadAll(rc); string(got) != "log line\n" {
				t.Fatalf("archived log = %q", got)
			}
		})
	}
}
