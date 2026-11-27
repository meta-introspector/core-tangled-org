package spindle

import (
	"context"
	"fmt"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

func (s *Spindle) TriggerManual(ctx context.Context, actor, repoDid syntax.DID, sha, ref string, workflows []string, inputs []*workflow.TriggerPair) (models.PipelineId, error) {
	repo, err := s.db.GetRepoByDid(repoDid)
	if err != nil {
		return "", fmt.Errorf("unknown repoDid %s: %w", repoDid, err)
	}

	return s.triggerManual(ctx, actor, *repo, sha, ref, workflows, inputs)
}

func (s *Spindle) ListWorkflowDefinitions(ctx context.Context, repoDid syntax.DID, ref string) ([]*models.WorkflowDefinition, error) {
	if ref == "" {
		ref = "HEAD"
	}
	return s.workflowDefs.list(repoDid, ref, func() ([]*models.WorkflowDefinition, error) {
		return s.loadWorkflowDefinitions(ctx, repoDid, ref)
	})
}

func (s *Spindle) loadWorkflowDefinitions(ctx context.Context, repoDid syntax.DID, ref string) ([]*models.WorkflowDefinition, error) {
	rawPipeline, commit, err := s.readWorkflowDir(ctx, repoDid, ref)
	if err != nil {
		return nil, fmt.Errorf("loading pipeline: %w", err)
	}
	return compileWorkflowDefinitions(rawPipeline, repoDid, commit)
}

func (s *Spindle) ApprovePipeline(ctx context.Context, repoDid syntax.DID, id models.PipelineId) error {
	return s.approvePipeline(ctx, testOwner, repoDid, id)
}

func (s *Spindle) readWorkflowDir(ctx context.Context, repoDid syntax.DID, ref string) (workflow.RawPipeline, string, error) {
	repo, err := s.db.GetRepoByDid(repoDid)
	if err != nil {
		return nil, "", fmt.Errorf("unknown repoDid %s: %w", repoDid, err)
	}
	return s.readWorkflowDirForRepo(ctx, *repo, ref, true)
}

func (e *ensureEnv) declarePrivateFixture(t *testing.T) {
	t.Helper()
	if err := e.s.db.DeclareRepo(testRepoDid, testOwner); err != nil {
		t.Fatal(err)
	}
	if err := e.s.RefreshRepo(context.Background(), testRepoDid); err != nil {
		t.Fatal(err)
	}
}

func declareRunFixture(t *testing.T, s *Spindle, owner syntax.DID) {
	t.Helper()
	if err := s.db.DeclareRepo(testRepoDid, owner); err != nil {
		t.Fatal(err)
	}
	if err := s.RefreshRepo(context.Background(), testRepoDid); err != nil {
		t.Fatal(err)
	}
}
