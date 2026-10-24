package db

import (
	"context"
	"errors"
	"testing"

	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

func TestApproveQueuesOnlyTheStillBlockedWorkflows(t *testing.T) {
	ctx := context.Background()
	d := newTestDB(t)
	const repo = "did:plc:repo"
	id := models.PipelineId("blocked")
	tpl := workflow.PipelineSpec{Workflows: []*workflow.WorkflowSpec{{Name: "a"}, {Name: "b"}}}
	record := &models.PipelineRecord{ID: id, RepoDID: repo}
	if err := d.EnqueuePipeline(ctx, repo, record, nil, tpl, true, "", "", nil); err != nil {
		t.Fatal(err)
	}
	jobs := func() (n int) {
		if err := d.QueryRow(`select count(*) from jobs where pipeline_id = ?`, id).Scan(&n); err != nil {
			t.Fatal(err)
		}
		return n
	}
	if n := jobs(); n != 0 {
		t.Fatalf("blocked pipeline has %d jobs, want none", n)
	}

	b := models.WorkflowId{PipelineId: id, Name: "b"}
	if err := d.StatusCancelled(b, "cancelled", -1, nil); err != nil {
		t.Fatal(err)
	}
	if err := d.ApprovePipeline(ctx, repo, id, "", "", nil); err != nil {
		t.Fatal(err)
	}
	if n := jobs(); n != 1 {
		t.Fatalf("approved pipeline has %d jobs, want 1", n)
	}
	for name, want := range map[string]models.StatusKind{"a": models.StatusKindPending, "b": models.StatusKindCancelled} {
		if got, err := d.GetStatus(models.WorkflowId{PipelineId: id, Name: name}); err != nil || got != want {
			t.Errorf("workflow %s is %s (%v), want %s", name, got, err, want)
		}
	}
	job, err := d.DequeueJob(ctx, nil)
	if err != nil || job == nil || len(job.Tpl.Workflows) != 2 {
		t.Fatalf("dequeued %+v (%v), want the stored spec", job, err)
	}

	if err := d.ApprovePipeline(ctx, repo, id, "", "", nil); !errors.Is(err, ErrNotBlocked) {
		t.Fatalf("second approve = %v, want ErrNotBlocked", err)
	}
	if err := enqueueBare(ctx, d, repo, "running"); err != nil {
		t.Fatal(err)
	}
	if err := d.ApprovePipeline(ctx, repo, "running", "", "", nil); !errors.Is(err, ErrNotBlocked) {
		t.Fatalf("approving a pipeline that never was blocked = %v, want ErrNotBlocked", err)
	}
}

func TestApproveRechecksBans(t *testing.T) {
	ctx := context.Background()
	d := newTestDB(t)
	const repo = "did:plc:repo"
	tpl := workflow.PipelineSpec{Workflows: []*workflow.WorkflowSpec{{Name: "a"}}}
	if err := d.EnqueuePipeline(ctx, repo, &models.PipelineRecord{ID: "p", RepoDID: repo}, nil, tpl, true, "", "", nil); err != nil {
		t.Fatal(err)
	}
	if err := d.PutBan(BanEntry{SubjectDid: repo}); err != nil {
		t.Fatal(err)
	}
	if err := d.ApprovePipeline(ctx, repo, "p", "", "", nil); !errors.Is(err, ErrBannedSubject) {
		t.Fatalf("approve = %v, want ErrBannedSubject", err)
	}
	if st, _ := d.GetStatus(models.WorkflowId{PipelineId: "p", Name: "a"}); st != models.StatusKindBlocked {
		t.Fatalf("workflow is %s after a refused approve, want blocked", st)
	}
}
