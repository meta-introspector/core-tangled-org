package spindle

import (
	"context"
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/xrpc"
	"tangled.org/core/workflow"
	"tangled.org/core/xrpc/serviceauth"
)

func (s *Spindle) TriggerManual(ctx context.Context, actor, repoDid syntax.DID, sha, ref string, workflows []string, inputs []*workflow.TriggerPair) (models.PipelineId, error) {
	grant, err := s.testUserRun(ctx, repoDid, actor, org_tangled.EventNotifyEventNSID)
	if err != nil {
		return "", err
	}
	return s.triggerManual(ctx, grant, sha, ref, workflows, inputs)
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

func fixtureServiceToken(ctx context.Context, s *Spindle, actor syntax.DID, method syntax.NSID) (serviceauth.Verified, error) {
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		return serviceauth.Verified{}, err
	}
	pub, err := priv.PublicKey()
	if err != nil {
		return serviceauth.Verified{}, err
	}
	ident := identity.Identity{DID: actor, Keys: map[string]identity.VerificationMethod{
		"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
	}}
	// knot2 serves both services on its own did:web document
	if actor.Method() == "web" {
		endpoint := "https://" + strings.TrimPrefix(actor.String(), "did:web:")
		ident.Services = map[string]identity.ServiceEndpoint{
			"tangled_knot": {Type: "TangledKnot", URL: endpoint},
			"atproto_pds":  {Type: "AtprotoPersonalDataServer", URL: endpoint},
		}
	}
	dir := identity.NewMockDirectory()
	dir.Insert(ident)
	audience := s.cfg.Server.Did().String()
	token, err := auth.SignServiceAuth(actor, audience, time.Minute, &method, priv)
	if err != nil {
		return serviceauth.Verified{}, err
	}
	return serviceauth.NewServiceAuth(s.l, dir, audience).VerifyToken(ctx, token, method)
}

func (s *Spindle) testUserRun(ctx context.Context, did, actor syntax.DID, method syntax.NSID) (repoaccess.RunGrant, error) {
	token, err := fixtureServiceToken(ctx, s, actor, method)
	if err != nil {
		return repoaccess.RunGrant{}, err
	}
	a := s.repoAccess()
	g, err := a.Push(ctx, did, repoaccess.VerifiedPrincipal(token), method)
	if err != nil {
		return repoaccess.RunGrant{}, err
	}
	return a.RunFromPush(ctx, g)
}

func (s *Spindle) retryPipeline(ctx context.Context, actor, did syntax.DID, id models.PipelineId, workflows []string) (models.PipelineId, error) {
	g, err := s.testUserRun(ctx, did, actor, org_tangled.CiRetryPipelineNSID)
	if err != nil {
		return "", err
	}
	return s.retryPipelineGranted(ctx, g, id, workflows)
}

func (s *Spindle) approvePipeline(ctx context.Context, actor, did syntax.DID, id models.PipelineId) error {
	g, err := s.testUserRun(ctx, did, actor, org_tangled.CiApprovePipelineNSID)
	if err != nil {
		return err
	}
	return s.approvePipelineGranted(ctx, g, id)
}

func (s *Spindle) NotifyEvent(ctx context.Context, k knotclient.Knot, did syntax.DID, ev *org_tangled.EventNotifyEvent_Input_Event) (xrpc.NotifyResult, error) {
	if ev == nil || ev.EventPush == nil {
		return xrpc.NotifyResult{}, repoaccess.ErrRefused
	}
	token, err := fixtureServiceToken(ctx, s, serviceauth.DidWeb(k.Host), org_tangled.EventNotifyEventNSID)
	if err != nil {
		return xrpc.NotifyResult{}, err
	}
	push := *ev.EventPush
	push.Repo = did.String()
	notice, err := s.repoAccess().KnotNotice(ctx, did, token, &push)
	if err != nil {
		return xrpc.NotifyResult{}, nil
	}
	return s.NotifyKnot(ctx, notice)
}

func (s *Spindle) processPipeline(ctx context.Context, did syntax.DID, tpl workflow.PipelineSpec, record *models.PipelineRecord, source *workflow.TriggerRepo, blocked bool) error {
	repo, err := s.db.GetRepoByDid(did)
	if err != nil {
		return err
	}
	actor := repo.Owner
	if tr := tpl.TriggerMetadata; !blocked && tr != nil && tr.Actor != nil && tr.Kind != string(workflow.TriggerKindPush) {
		actor = syntax.DID(*tr.Actor)
	}
	g, err := s.testUserRun(ctx, did, actor, org_tangled.EventNotifyEventNSID)
	if err != nil {
		return err
	}
	return s.enqueueRun(ctx, g, tpl, record, source, blocked)
}

func (s *Spindle) runPipeline(ctx context.Context, id models.PipelineId, did syntax.DID, compiler *workflow.Compiler, uri, path, rev string, only []string, source *workflow.TriggerRepo, blocked bool) (models.PipelineId, error) {
	repo, err := s.db.GetRepoByDid(did)
	if err != nil {
		return "", err
	}
	g, err := s.testUserRun(ctx, did, repo.Owner, org_tangled.EventNotifyEventNSID)
	if err != nil {
		return "", err
	}
	return s.runAuthorizedPipeline(ctx, g, id, compiler, uri, path, rev, only, source, blocked)
}
