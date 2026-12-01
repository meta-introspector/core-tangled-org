package repoaccess

import (
	"context"
	"testing"

	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/workflow"
)

func TestAuthorizedLegacyForeignSourceMayBeApprovedAndRetried(t *testing.T) {
	ctx := context.Background()
	d, repo := projectedTestRepo(t)
	srv := config.Server{Admission: config.AdmissionOpen}
	a := New(d, agreeingKnot(repo, srv), srv, nil, nil)
	target, foreign := repo.RepoDid.String(), "did:plc:other"
	src := &workflow.TriggerRepo{RepoDid: &foreign, Knot: "source.test"}
	tpl := workflow.PipelineSpec{TriggerMetadata: &workflow.TriggerMetadata{Repo: &workflow.TriggerRepo{RepoDid: &target}, SourceRepo: &foreign},
		Workflows: []*workflow.WorkflowSpec{{Name: "build"}}}
	row := &models.PipelineRecord{ID: "legacy", RepoDID: target, SourceRepo: &foreign, Workflows: []*models.PipelineWorkflow{{Name: "build"}}}
	if err := d.EnqueuePipeline(ctx, target, row, src, tpl, true, "", "", nil, db.Admitted(&config.Server{Admission: config.AdmissionOpen})); err != nil {
		t.Fatal(err)
	}
	grant, err := a.admitRun(ctx, repo.RepoDid, repo.Owner, "", true)
	if err != nil {
		t.Fatal(err)
	}
	if err := grant.Approve(ctx, row.ID, nil); err != nil {
		t.Fatalf("approve legacy: %v", err)
	}
	if _, err := grant.StoredPipeline(row.ID); err != nil {
		t.Fatalf("select legacy retry: %v", err)
	}
	retry := *row
	retry.ID = "retry"
	if err := grant.Enqueue(ctx, &retry, src, tpl, false, nil); err != nil {
		t.Fatalf("enqueue legacy retry: %v", err)
	}
	for _, id := range []models.PipelineId{"legacy", "retry"} {
		job, err := a.db.ClaimJob(ctx, nil)
		if err != nil || job == nil {
			t.Fatalf("claim %s: %v", id, err)
		}
		queued, err := a.ClaimRun(ctx, job.Id)
		if err != nil {
			t.Fatalf("authorize %s: %v", id, err)
		}
		g, err := queued.Start(ctx)
		if err != nil {
			t.Fatalf("start %s: %v", id, err)
		}
		if g.Job().PipelineId != id || g.Visibility() != observability.VisibilityUnknown || g.AllowsRepoCache(ctx) {
			t.Fatalf("unsafe legacy grant for %s", id)
		}
	}
}
