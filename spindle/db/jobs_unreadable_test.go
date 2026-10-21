package db

import (
	"context"
	"path/filepath"
	"testing"

	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/models"
)

func TestJobThatCannotBeReadFailsItsWorkflows(t *testing.T) {
	ctx := context.Background()
	database, err := Make(ctx, filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { database.Close() })

	const repo = "did:plc:unreadable"
	tpl := tangled.Pipeline{Workflows: []*tangled.Pipeline_Workflow{{Name: "build"}}}
	record := &models.PipelineRecord{ID: "unreadable", RepoDID: repo}
	if err := database.EnqueuePipeline(ctx, repo, record, nil, tpl, "", "", nil); err != nil {
		t.Fatal(err)
	}
	if _, err := database.Exec(`update jobs set tpl = 'not json'`); err != nil {
		t.Fatal(err)
	}

	if job, err := database.DequeueJob(ctx, nil); err == nil || job != nil {
		t.Fatalf("dequeue = %v, %v, want an error for the unreadable job", job, err)
	}
	wid := models.WorkflowId{PipelineId: "unreadable", Name: "build"}
	if status, err := database.GetStatus(wid); err != nil || status != models.StatusKindFailed {
		t.Fatalf("workflow status = %q (%v), want failed", status, err)
	}
	if job, err := database.DequeueJob(ctx, nil); err != nil || job != nil {
		t.Fatalf("the unreadable job is still queued: %v, %v", job, err)
	}
}
