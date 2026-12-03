package logview

import (
	"context"
	"fmt"
	"io"
	"strings"
	"testing"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
)

type recordingReader struct {
	contents map[string]string
	opens    []string
}

func (r *recordingReader) Open(_ context.Context, ref string) (io.ReadCloser, error) {
	r.opens = append(r.opens, ref)
	content, ok := r.contents[ref]
	if !ok {
		return nil, fmt.Errorf("missing artifact %q", ref)
	}
	return io.NopCloser(strings.NewReader(content)), nil
}

func TestFollowDoesNotUseAnotherRepoArtifact(t *testing.T) {
	d, err := db.Make(context.Background(), t.TempDir()+"/spindle.db")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })

	target := models.WorkflowId{PipelineId: models.PipelineId("target"), Name: "build.yml"}
	if err := d.CreatePipeline(&models.PipelineRecord{ID: target.PipelineId, RepoDID: "did:plc:other"}); err != nil {
		t.Fatal(err)
	}
	otherRef := models.LogArtifactRef("did:plc:other", "other-lease")
	if err := d.SaveArtifactRef("other-lease", "did:plc:other", target, otherRef, "hash"); err != nil {
		t.Fatal(err)
	}

	reader := &recordingReader{contents: map[string]string{otherRef: "wrong log\n"}}
	if _, _, err := Follow(context.Background(), d, reader, t.TempDir(), "did:plc:target", target, true); err == nil {
		t.Fatal("Follow succeeded without an artifact for the target repo")
	}
	if len(reader.opens) != 0 {
		t.Fatalf("opened unrelated artifacts: %v", reader.opens)
	}
}

func TestFollowReadsExactPipelineArtifact(t *testing.T) {
	for name, targetRef := range map[string]string{
		"scoped":       models.LogArtifactRef("did:plc:target", "target-lease"),
		"mill legacy":  "logs/target-lease.log",
		"local legacy": "target-build.yml.log",
	} {
		t.Run(name, func(t *testing.T) {
			d, err := db.Make(context.Background(), t.TempDir()+"/spindle.db")
			if err != nil {
				t.Fatal(err)
			}
			t.Cleanup(func() { d.Close() })

			target := models.WorkflowId{PipelineId: models.PipelineId("target"), Name: "build.yml"}
			if err := d.CreatePipeline(&models.PipelineRecord{ID: target.PipelineId, RepoDID: "did:plc:target"}); err != nil {
				t.Fatal(err)
			}
			other := models.WorkflowId{PipelineId: models.PipelineId("other"), Name: target.Name}
			otherRef := models.LogArtifactRef("did:plc:other", "other-lease")
			if err := d.SaveArtifactRef("other-lease", "did:plc:other", other, otherRef, "hash"); err != nil {
				t.Fatal(err)
			}
			if err := d.SaveArtifactRef("target-lease", "did:plc:target", target, targetRef, "hash"); err != nil {
				t.Fatal(err)
			}

			reader := &recordingReader{contents: map[string]string{
				otherRef:  "wrong log\n",
				targetRef: "target log\n",
			}}
			lines, stop, err := Follow(context.Background(), d, reader, t.TempDir(), "did:plc:target", target, true)
			if err != nil {
				t.Fatal(err)
			}
			defer stop()
			line := <-lines
			if line == nil || line.Text != "target log" {
				t.Fatalf("line = %#v, want target log", line)
			}
			if len(reader.opens) != 1 || reader.opens[0] != targetRef {
				t.Fatalf("opened artifacts = %v, want %s", reader.opens, targetRef)
			}
		})
	}
}
