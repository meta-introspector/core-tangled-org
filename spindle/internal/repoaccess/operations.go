package repoaccess

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"slices"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/hpcloud/tail"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/gitclient"
	"tangled.org/core/gitutil"
	"tangled.org/core/notifier"
	"tangled.org/core/spindle/artifactstore"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/logview"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

type Operations struct {
	Trigger                             func(context.Context, RunGrant, string, string, []string, []*workflow.TriggerPair) (models.PipelineId, error)
	Retry                               func(context.Context, RunGrant, models.PipelineId, []string) (models.PipelineId, error)
	Approve                             func(context.Context, RunGrant, models.PipelineId) error
	Definitions                         func(context.Context, db.Repo, string, bool) ([]*models.WorkflowDefinition, error)
	Redeliver                           func(context.Context, models.Webhook, models.WebhookDelivery, func(context.Context) error) error
	Vault                               secrets.Manager
	Artifacts                           artifactstore.Reader
	Notifier                            *notifier.Notifier
	Engines                             map[string]models.Engine
	Quota                               quota.Store
	RepoWebhookLimit, OwnerWebhookLimit int64
}

func (a *Access) WithOperations(ops Operations) *Access {
	copy := *a
	copy.ops = ops
	return &copy
}

var ErrDeclarationUnavailable = errors.New("declaration unavailable")

type PendingDeclaration struct {
	access *Access
	repo   db.Repo
	until  time.Time
}

func (p PendingDeclaration) Repo() (db.Repo, error) {
	if p.access == nil || !p.access.now().Before(p.until) {
		return db.Repo{}, ErrRefused
	}
	return p.repo, nil
}

type declarationRefresher interface {
	ConfirmDeclaration(context.Context, PendingDeclaration) error
}

func (a *Access) Declare(ctx context.Context, did syntax.DID, p Principal) error {
	method := syntax.NSID(org_tangled.CiDeclareRepoNSID)
	if a == nil || a.knots == nil || a.db == nil || p.token.Issuer() == did {
		return ErrRefused
	}
	confirmer, ok := a.refresh.(declarationRefresher)
	if !ok {
		return ErrRefused
	}
	actor, err := p.resolve(did, a.server.Did(), method, a.now())
	if err != nil || actor == "" || !actorClear(a.db, actor) {
		return ErrRefused
	}
	select {
	case a.declareSlots <- struct{}{}:
		defer func() { <-a.declareSlots }()
	default:
		return ErrRefused
	}
	ctx, cancel := context.WithTimeout(ctx, observationLimit)
	defer cancel()
	_, repo, private, err := a.manifest(ctx, did)
	if repo == nil || repo.Owner != actor || !a.active(repo, actor) || !a.now().Before(p.token.ExpiresAt()) {
		return ErrRefused
	}
	if err != nil {
		return err
	}
	if private {
		observability.SetRequestVisibility(ctx, observability.VisibilityPrivate)
	} else {
		observability.SetRequestVisibility(ctx, observability.VisibilityPublic)
	}
	if !a.admitted(actor) {
		return db.ErrOwnerPaused
	}
	proof := PendingDeclaration{access: a, repo: *repo, until: p.token.ExpiresAt()}
	if err := confirmer.ConfirmDeclaration(ctx, proof); err != nil {
		if errors.Is(err, ErrRefused) {
			return ErrRefused
		}
		return fmt.Errorf("%w: %v", ErrDeclarationUnavailable, err)
	}
	return nil
}

func (a *Access) Pipeline(ctx context.Context, g ReadGrant, id models.PipelineId) (*models.PipelineRecord, error) {
	if !g.scope.valid(a, org_tangled.CiGetPipelineNSID) {
		return nil, ErrRefused
	}
	return a.pipeline(ctx, g.scope, id)
}

func (a *Access) pipeline(ctx context.Context, s scope, id models.PipelineId) (*models.PipelineRecord, error) {
	p, err := a.db.GetRepoPipeline(ctx, s.repo.RepoDid.String(), id, s.history, s.sourceMember)
	if err != nil {
		return nil, err
	}
	if p.RepoDID != s.repo.RepoDid.String() {
		return nil, sql.ErrNoRows
	}
	if p.PrivateRun {
		observability.SetRequestVisibility(ctx, observability.VisibilityPrivate)
	}
	return p, nil
}

func (a *Access) QueryPipelines(ctx context.Context, g ReadGrant, commits []string, cursor string, kinds []string, limit int) ([]*models.PipelineRecord, string, int64, error) {
	if !g.scope.valid(a, org_tangled.CiQueryPipelinesNSID) {
		return nil, "", 0, ErrRefused
	}
	records, next, total, err := a.db.QueryRepoPipelines(ctx, g.scope.repo.RepoDid.String(), commits, cursor, kinds, limit, g.scope.history, g.scope.sourceMember)
	for _, record := range records {
		if record.PrivateRun {
			observability.SetRequestVisibility(ctx, observability.VisibilityPrivate)
			break
		}
	}
	return records, next, total, err
}

func (a *Access) Definitions(ctx context.Context, g ReadGrant, ref string) ([]*models.WorkflowDefinition, error) {
	s := g.scope
	if s.valid(a, org_tangled.CiGetWorkflowDefinitionNSID) {
		ref = "HEAD"
	} else if !s.valid(a, org_tangled.CiListWorkflowDefinitionsNSID) {
		return nil, ErrRefused
	}
	if a.ops.Definitions == nil {
		return nil, ErrRefused
	}
	everPrivate, err := a.db.WasPrivate(ctx, s.repo.RepoDid)
	if err != nil {
		return nil, ErrRefused
	}
	if !s.private && everPrivate && gitutil.Rev(ref).IsObjectID() {
		return nil, gitclient.ErrRefNotFound
	}
	return a.ops.Definitions(ctx, s.repo, ref, s.private || everPrivate)
}

func (a *Access) Approve(ctx context.Context, g PushGrant, id models.PipelineId) error {
	if !g.scope.valid(a, org_tangled.CiApprovePipelineNSID) || a.ops.Approve == nil {
		return ErrRefused
	}
	if _, err := a.pipeline(ctx, g.scope, id); err != nil {
		return err
	}
	run, err := a.RunFromPush(ctx, g)
	if err != nil {
		return err
	}
	return a.ops.Approve(ctx, run, id)
}

func (a *Access) Retry(ctx context.Context, g PushGrant, id models.PipelineId, workflows []string) (models.PipelineId, error) {
	if !g.scope.valid(a, org_tangled.CiRetryPipelineNSID) || a.ops.Retry == nil {
		return "", ErrRefused
	}
	if _, err := a.pipeline(ctx, g.scope, id); err != nil {
		return "", err
	}
	run, err := a.RunFromPush(ctx, g)
	if err != nil {
		return "", err
	}
	return a.ops.Retry(ctx, run, id, workflows)
}

func (a *Access) Trigger(ctx context.Context, g PushGrant, sha, ref string, workflows []string, inputs []*workflow.TriggerPair) (models.PipelineId, error) {
	if !g.scope.valid(a, org_tangled.EventNotifyEventNSID) || a.ops.Trigger == nil {
		return "", ErrRefused
	}
	run, err := a.RunFromPush(ctx, g)
	if err != nil {
		return "", err
	}
	return a.ops.Trigger(ctx, run, sha, ref, workflows, inputs)
}

func (a *Access) Cancel(ctx context.Context, g PushGrant, id models.PipelineId, requested []string) error {
	if !g.scope.valid(a, org_tangled.CiCancelPipelineNSID) {
		return ErrRefused
	}
	p, err := a.pipeline(ctx, g.scope, id)
	if err != nil {
		return err
	}
	for _, wf := range p.Workflows {
		if wf == nil || len(requested) > 0 && !slices.Contains(requested, wf.Name) {
			continue
		}
		wid := models.WorkflowId{PipelineId: id, Name: wf.Name}
		status, err := a.db.GetStatus(wid)
		if err == nil && status.IsFinish() {
			continue
		}
		if err := a.db.StatusCancelled(wid, "User canceled the workflow", -1, a.ops.Notifier); err != nil {
			return err
		}
		engine.CancelWorkflow(wid)
		for _, eng := range a.ops.Engines {
			if err := eng.DestroyWorkflow(ctx, wid); err != nil {
				return err
			}
		}
	}
	return nil
}

func (a *Access) AddSecret(ctx context.Context, g SettingsGrant, key, value string) error {
	s := g.scope
	if !s.valid(a, org_tangled.SecretAddSecretNSID) || a.ops.Vault == nil {
		return ErrRefused
	}
	return a.ops.Vault.AddSecret(ctx, secrets.UnlockedSecret{Repo: secrets.RepoIdentifier(s.repo.RepoDid), Key: key, Value: value, CreatedAt: a.now(), CreatedBy: s.actor})
}

func (a *Access) RemoveSecret(ctx context.Context, g SettingsGrant, key string) error {
	if !g.scope.valid(a, org_tangled.SecretRemoveSecretNSID) || a.ops.Vault == nil {
		return ErrRefused
	}
	return a.ops.Vault.RemoveSecret(ctx, secrets.Secret[any]{Repo: secrets.RepoIdentifier(g.scope.repo.RepoDid), Key: key})
}

func (a *Access) Secrets(ctx context.Context, g SettingsGrant) ([]secrets.LockedSecret, error) {
	if !g.scope.valid(a, org_tangled.SecretListSecretsNSID) || a.ops.Vault == nil {
		return nil, ErrRefused
	}
	return a.ops.Vault.GetSecretsLocked(ctx, secrets.RepoIdentifier(g.scope.repo.RepoDid))
}

type LogGrant struct {
	read     ReadGrant
	pipeline models.PipelineId
	names    []string
}

func (a *Access) PrepareLogs(ctx context.Context, g ReadGrant, id models.PipelineId) (LogGrant, []string, error) {
	if !g.scope.valid(a, org_tangled.CiSubscribePipelineLogsNSID) {
		return LogGrant{}, nil, ErrRefused
	}
	p, err := a.pipeline(ctx, g.scope, id)
	if err != nil {
		return LogGrant{}, nil, err
	}
	var names []string
	for _, wf := range p.Workflows {
		if wf != nil && wf.Name != "" {
			names = append(names, wf.Name)
		}
	}
	return LogGrant{read: g, pipeline: id, names: names}, slices.Clone(names), nil
}

func (a *Access) FollowLogs(ctx context.Context, g LogGrant, name string) (<-chan *tail.Line, func(), error) {
	if !g.read.scope.valid(a, org_tangled.CiSubscribePipelineLogsNSID) || !slices.Contains(g.names, name) {
		return nil, nil, ErrRefused
	}
	wid := models.WorkflowId{PipelineId: g.pipeline, Name: name}
	status, err := a.db.GetStatus(wid)
	finished := err == nil && status.IsFinish()
	ctx, cancel := context.WithCancel(ctx)
	lines, stop, drain, err := logview.FollowDrain(ctx, a.db, a.ops.Artifacts, a.server.LogDir, g.read.scope.repo.RepoDid.String(), wid, finished)
	if err != nil {
		cancel()
		return nil, nil, err
	}
	if !finished {
		go func() {
			ticker := time.NewTicker(2 * time.Second)
			defer ticker.Stop()
			for {
				select {
				case <-ctx.Done():
					return
				case <-ticker.C:
					status, err := a.db.GetStatus(wid)
					if err == nil && status.IsFinish() {
						drain()
						return
					}
				}
			}
		}()
	}
	return lines, func() { cancel(); stop() }, nil
}
