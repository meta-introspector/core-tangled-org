package logview

import (
	"context"
	"errors"
	"io"
	"strings"
	"testing"
	"testing/iotest"
	"time"

	"github.com/hpcloud/tail"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
)

func TestArchivedReplayKeepsLinesPast64KB(t *testing.T) {
	d, err := db.Make(context.Background(), t.TempDir()+"/spindle.db")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })

	wid := models.WorkflowId{PipelineId: models.PipelineId("p"), Name: "build.yml"}
	if err := d.CreatePipeline(&models.PipelineRecord{ID: wid.PipelineId, RepoDID: "did:plc:repo"}); err != nil {
		t.Fatal(err)
	}
	ref := models.LogArtifactRef("did:plc:repo", "lease")
	if err := d.SaveArtifactRef("lease", "did:plc:repo", wid, ref, "hash"); err != nil {
		t.Fatal(err)
	}
	long := strings.Repeat("x", 300_000)
	reader := &recordingReader{contents: map[string]string{ref: "first\n" + long + "\nlast\n"}}

	lines, stop, err := Follow(context.Background(), d, reader, t.TempDir(), "did:plc:repo", wid, true)
	if err != nil {
		t.Fatal(err)
	}
	defer stop()

	got := drain(t, lines)
	for _, line := range got {
		if line.Err != nil {
			t.Fatalf("replay error: %v", line.Err)
		}
	}
	if len(got) != 3 || got[0].Text != "first" || got[1].Text != long || got[2].Text != "last" {
		t.Fatalf("replayed %d lines, want 3 (first, a 300000 byte line, last)", len(got))
	}
}

func TestArchivedReplayDeliversAPartialLineAndThenTheReadError(t *testing.T) {
	boom := errors.New("boom")
	rc := io.NopCloser(io.MultiReader(strings.NewReader("partial"), iotest.ErrReader(boom)))
	lines, stop := streamArchive(context.Background(), rc)
	defer stop()

	got := drain(t, lines)
	if len(got) != 2 || got[0].Text != "partial" || !errors.Is(got[1].Err, boom) {
		t.Fatalf("replayed %d lines, want the partial line and then the read error", len(got))
	}
}

func drain(t *testing.T, lines <-chan *tail.Line) []*tail.Line {
	t.Helper()
	var got []*tail.Line
	timeout := time.After(5 * time.Second)
	for {
		select {
		case line, ok := <-lines:
			if !ok {
				return got
			}
			got = append(got, line)
		case <-timeout:
			t.Fatal("replay never ended")
		}
	}
}
