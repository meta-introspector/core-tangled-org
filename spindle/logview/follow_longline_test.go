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
	if err := d.SaveArtifactRef("lease", "did:plc:repo", wid, "p.log", "hash"); err != nil {
		t.Fatal(err)
	}
	long := strings.Repeat("x", 300_000)
	reader := &recordingReader{contents: map[string]string{"p.log": "first\n" + long + "\nlast\n"}}

	lines, stop, err := Follow(context.Background(), d, reader, t.TempDir(), wid, true)
	if err != nil {
		t.Fatal(err)
	}
	defer stop()

	var got []string
	timeout := time.After(5 * time.Second)
	for done := false; !done; {
		select {
		case line, ok := <-lines:
			if !ok {
				done = true
				break
			}
			if line.Err != nil {
				t.Fatalf("replay error: %v", line.Err)
			}
			got = append(got, line.Text)
		case <-timeout:
			t.Fatal("replay never ended")
		}
	}
	if len(got) != 3 || got[0] != "first" || got[1] != long || got[2] != "last" {
		t.Fatalf("replayed %d lines, want 3 (first, a 300000 byte line, last)", len(got))
	}
}

func TestArchivedReplayDeliversAPartialLineAndThenTheReadError(t *testing.T) {
	boom := errors.New("boom")
	rc := io.NopCloser(io.MultiReader(strings.NewReader("partial"), iotest.ErrReader(boom)))
	lines, stop := streamArchive(context.Background(), rc)
	defer stop()

	var got []*tail.Line
	timeout := time.After(5 * time.Second)
	for done := false; !done; {
		select {
		case line, ok := <-lines:
			if !ok {
				done = true
				break
			}
			got = append(got, line)
		case <-timeout:
			t.Fatal("replay never ended")
		}
	}
	if len(got) != 2 || got[0].Text != "partial" || !errors.Is(got[1].Err, boom) {
		t.Fatalf("replayed %d lines, want the partial line and then the read error", len(got))
	}
}
