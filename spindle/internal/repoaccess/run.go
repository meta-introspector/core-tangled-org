package repoaccess

import (
	"context"
	"errors"
	"reflect"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/notifier"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/internal/authoritylease"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

type RunGrant struct {
	scope   scope
	intent  db.RunIntent
	job     *db.JobRow
	started bool
}

func (g RunGrant) Repo() db.Repo { return g.scope.repo }

func (g RunGrant) Private() bool { return g.scope.private }

func (g RunGrant) Visibility() observability.Visibility {
	if g.scope.access == nil {
		return observability.VisibilityUnknown
	}
	visibility := observability.VisibilityFromPrivate(&g.scope.private)
	if g.intent.LegacySource != "" {
		return visibility.Join(observability.VisibilityUnknown)
	}
	return visibility
}

func (a *Access) admitRun(ctx context.Context, did, actor, coActor syntax.DID, member bool) (RunGrant, error) {
	if a == nil || a.db == nil || member && actor == "" {
		return RunGrant{}, ErrRefused
	}
	if _, err := a.db.GetRepoByDid(did); err != nil {
		return RunGrant{}, ErrRefused
	}
	s, err := a.authority(ctx, did, actor, member)
	if err != nil {
		return RunGrant{}, err
	}
	if !a.admitted(s.repo.Owner) {
		return RunGrant{}, db.ErrOwnerPaused
	}
	if !a.now().Before(s.until) {
		return RunGrant{}, ErrAuthorityUnavailable
	}
	intent := db.RunIntent{Owner: s.repo.Owner, Knot: s.repo.Knot, Private: s.private, Actor: actor, CoActor: coActor, RequireMember: member}
	if coActor != "" && coActor != actor {
		other, err := a.authority(ctx, did, coActor, true)
		if err != nil {
			return RunGrant{}, err
		}
		if !sameAuthority(s, other) {
			return RunGrant{}, ErrRefused
		}
	}
	return RunGrant{scope: s, intent: intent}, nil
}

func (a *Access) RunFromPush(ctx context.Context, g PushGrant) (RunGrant, error) {
	s := g.scope
	switch s.method {
	case org_tangled.EventNotifyEventNSID, org_tangled.CiApprovePipelineNSID, org_tangled.CiRetryPipelineNSID:
	default:
		return RunGrant{}, ErrRefused
	}
	if !s.valid(a, s.method) {
		return RunGrant{}, ErrRefused
	}
	run, err := a.admitRun(ctx, s.repo.RepoDid, s.actor, "", true)
	if err != nil {
		return RunGrant{}, err
	}
	if !sameAuthority(s, run.scope) {
		return RunGrant{}, ErrRefused
	}
	return run, nil
}

func (g RunGrant) Actor() syntax.DID { return g.scope.actor }

func (a *Access) ScheduleRun(ctx context.Context, did syntax.DID, workflows []string, at time.Time) (RunGrant, error) {
	if len(workflows) == 0 {
		return RunGrant{}, ErrRefused
	}
	for _, name := range workflows {
		if claimed, err := a.db.HasScheduleClaim(ctx, did.String(), name, at); err != nil || !claimed {
			return RunGrant{}, ErrRefused
		}
	}
	return a.admitRun(ctx, did, "", "", false)
}

func (a *Access) PullRun(ctx context.Context, id int64) (RunGrant, db.PullEvent, bool, error) {
	ev, err := a.db.ReadPullEvent(ctx, id)
	if err != nil {
		return RunGrant{}, db.PullEvent{}, false, ErrRefused
	}
	for _, actor := range []syntax.DID{ev.Sender, ev.Author} {
		if ban, err := a.db.GetBan(actor); err != nil || ban != nil {
			return RunGrant{}, db.PullEvent{}, false, ErrRefused
		}
	}
	grant, err := a.admitRun(ctx, ev.RepoDid, ev.Sender, ev.Author, true)
	if err == nil || errors.Is(err, ErrAuthorityUnavailable) {
		return grant, ev, false, err
	}
	grant, err = a.admitRun(ctx, ev.RepoDid, "", "", false)
	return grant, ev, true, err
}

func (g RunGrant) Renew(ctx context.Context) (RunGrant, error) {
	if g.scope.access == nil || ctx.Err() != nil {
		return RunGrant{}, ErrRefused
	}
	i := g.intent
	next, err := g.scope.access.admitRun(ctx, g.scope.repo.RepoDid, i.Actor, i.CoActor, i.RequireMember)
	if err != nil {
		return RunGrant{}, err
	}
	if !sameAuthority(g.scope, next.scope) {
		return RunGrant{}, ErrRefused
	}
	next.job, next.started = g.job, g.started
	next.intent.LegacySource = g.intent.LegacySource
	return next, nil
}

func (g RunGrant) Check(ctx context.Context) error {
	_, err := g.Renew(ctx)
	return err
}

func validRunSource(did syntax.DID, source *workflow.TriggerRepo, tpl workflow.PipelineSpec) bool {
	if source != nil && (source.RepoDid == nil || *source.RepoDid != did.String()) {
		return false
	}
	m := tpl.TriggerMetadata
	return m == nil || (m.SourceRepo == nil || *m.SourceRepo == did.String()) &&
		(m.Repo == nil || m.Repo.RepoDid == nil || *m.Repo.RepoDid == did.String())
}

func (a *Access) matchesLegacySource(intent db.RunIntent, did syntax.DID, source *workflow.TriggerRepo, tpl workflow.PipelineSpec) bool {
	if intent.LegacySource == "" || intent.Actor == "" || !intent.RequireMember {
		return false
	}
	stored, err := a.db.GetStoredPipeline(intent.LegacySource)
	if err != nil || stored.RepoDid != did.String() || stored.Spec == nil || stored.Spec.TriggerMetadata == nil || tpl.TriggerMetadata == nil ||
		validRunSource(did, stored.SourceRepo, *stored.Spec) {
		return false
	}
	before, after := stored.Spec.TriggerMetadata, tpl.TriggerMetadata
	return reflect.DeepEqual(stored.SourceRepo, source) && reflect.DeepEqual(before.SourceRepo, after.SourceRepo) && reflect.DeepEqual(before.Repo, after.Repo)
}

func (g RunGrant) enqueueGuard(q db.DBTX, _, owner string) error {
	if owner != g.scope.repo.Owner.String() {
		return ErrRefused
	}
	if allowed, err := db.Enrolls(q, g.scope.access.server, g.intent.Owner); err != nil || !allowed {
		return ErrRefused
	}
	if !actorClear(q, g.intent.Actor) || !actorClear(q, g.intent.CoActor) {
		return ErrRefused
	}
	return nil
}

func (g RunGrant) Enqueue(ctx context.Context, record *models.PipelineRecord, source *workflow.TriggerRepo, tpl workflow.PipelineSpec, blocked bool, n *notifier.Notifier) error {
	a, did := g.scope.access, g.scope.repo.RepoDid
	if a == nil || g.job != nil || !a.now().Before(g.scope.until) || record.RepoDID != did.String() ||
		(record.PrivateRun && !g.Private()) || (!validRunSource(did, source, tpl) && !a.matchesLegacySource(g.intent, did, source, tpl)) {
		return ErrRefused
	}
	record.PrivateRun = g.Private()
	tp, ts := observability.InjectToTraceparentAndTracestate(ctx)
	return a.db.EnqueueRun(ctx, did.String(), record, source, tpl, blocked, tp, ts, n, g.intent, g.enqueueGuard)
}

func (g *RunGrant) StoredPipeline(id models.PipelineId) (*db.StoredPipeline, error) {
	a := g.scope.access
	if a == nil || g.job != nil || !a.now().Before(g.scope.until) || g.intent.Actor == "" || !g.intent.RequireMember {
		return nil, ErrRefused
	}
	stored, err := a.db.GetStoredPipeline(id)
	if err != nil {
		return nil, err
	}
	did := g.scope.repo.RepoDid
	if stored.RepoDid != did.String() || (stored.PrivateRun && !g.Private()) {
		return nil, ErrRefused
	}
	g.intent.LegacySource = ""
	if stored.Spec != nil && !validRunSource(did, stored.SourceRepo, *stored.Spec) {
		g.intent.LegacySource = id
	}
	return stored, nil
}

func (g RunGrant) Approve(ctx context.Context, id models.PipelineId, n *notifier.Notifier) error {
	stored, err := g.StoredPipeline(id)
	if err != nil || stored.Spec == nil {
		return ErrRefused
	}
	tp, ts := observability.InjectToTraceparentAndTracestate(ctx)
	return g.scope.access.db.ApproveRun(ctx, g.scope.repo.RepoDid.String(), id, tp, ts, n, g.intent, g.enqueueGuard)
}

type QueueClaim struct {
	ID    int64
	Owner string
}

func (a *Access) NextJob(ctx context.Context, running map[string]int) (*QueueClaim, error) {
	job, err := a.db.ClaimJobAt(ctx, running, a.now())
	if err != nil || job == nil {
		return nil, err
	}
	return &QueueClaim{ID: job.Id, Owner: job.Owner}, nil
}

func (a *Access) ClaimRun(ctx context.Context, id int64) (RunGrant, error) {
	job, err := a.db.ReadJobClaim(ctx, id)
	if err != nil {
		return RunGrant{}, ErrRefused
	}
	did, err := syntax.ParseDID(job.RepoDid)
	if err != nil {
		return RunGrant{}, ErrRefused
	}
	i := job.Intent
	if !validRunSource(did, job.SourceRepo, job.Tpl) && !a.matchesLegacySource(i, did, job.SourceRepo, job.Tpl) {
		return RunGrant{}, ErrRefused
	}
	g, err := a.admitRun(ctx, did, i.Actor, i.CoActor, i.RequireMember)
	if err != nil {
		return RunGrant{}, err
	}
	g.intent.LegacySource = i.LegacySource
	private, err := a.db.PipelineRunPrivate(ctx, job.PipelineId)
	if err != nil || private != g.Private() || (i.Owner == "" && private) || (i.Owner != "" && i != g.intent) {
		return RunGrant{}, ErrRefused
	}
	job.Owner = g.scope.repo.Owner.String()
	g.job = job
	return g, nil
}

func (g RunGrant) Start(ctx context.Context) (RunGrant, error) {
	a := g.scope.access
	if a == nil || g.job == nil || g.started {
		return RunGrant{}, ErrRefused
	}
	fresh, err := g.Renew(ctx)
	if err != nil {
		return RunGrant{}, err
	}
	g = fresh
	if err := a.db.FinishJobClaim(ctx, g.job.Id, "", nil); err != nil {
		return RunGrant{}, err
	}
	g.started = true
	return g, nil
}

func (g RunGrant) Job() *db.JobRow {
	if !g.started {
		return nil
	}
	return g.job
}

func (g RunGrant) Watch(ctx context.Context) (context.Context, context.CancelFunc) {
	if g.Private() {
		return authoritylease.Watch(ctx, g.scope.until, g.scope.access.now, func(ctx context.Context) (time.Time, error) {
			next, err := g.Renew(leaseRenewal(ctx))
			return next.scope.until, err
		})
	}
	return context.WithCancel(ctx)
}

func (a *Access) RefuseClaim(ctx context.Context, id int64, n *notifier.Notifier) error {
	return a.db.FinishJobClaim(ctx, id, "run authorization unavailable", n)
}

func (a *Access) DeferClaim(ctx context.Context, id int64, n *notifier.Notifier) error {
	attempts, firstNS, err := a.db.JobRetryState(ctx, id)
	if err != nil {
		return err
	}
	now := a.now()
	first := now
	if firstNS != 0 {
		first = time.Unix(0, firstNS)
	}
	deadline := first.Add(10 * time.Minute)
	if !now.Before(deadline) {
		return a.db.FinishJobClaim(ctx, id, "repository authorization unavailable after retries", n)
	}
	due := now.Add(time.Second << min(attempts, 6))
	if due.After(deadline) {
		due = deadline
	}
	return a.db.DeferJobClaim(ctx, id, first, due)
}

func (a *Access) NextJobRetry(ctx context.Context) (time.Time, error) {
	return a.db.NextJobRetry(ctx)
}

func (g RunGrant) OpenSecrets(ctx context.Context, vault secrets.Manager) ([]secrets.UnlockedSecret, error) {
	if !g.started || g.intent.LegacySource != "" || vault == nil {
		return nil, ErrRefused
	}
	if err := g.Check(ctx); err != nil {
		return nil, err
	}
	return vault.GetSecretsUnlocked(ctx, secrets.RepoIdentifier(g.scope.repo.RepoDid.String()))
}

func (g RunGrant) MintGitToken(ctx context.Context) (string, error) {
	if !g.started || g.intent.LegacySource != "" || g.scope.access.knots == nil {
		return "", ErrRefused
	}
	if err := g.Check(ctx); err != nil {
		return "", err
	}
	return g.scope.access.knots.GitToken(g.scope.repo.RepoDid)
}

func (g RunGrant) AllowsRepoCache(ctx context.Context) bool {
	if !g.started || g.intent.LegacySource != "" || g.Check(ctx) != nil {
		return false
	}
	if g.Private() {
		return true
	}
	private, err := g.scope.access.db.WasPrivate(ctx, g.scope.repo.RepoDid)
	return !private && err == nil
}

func (a *Access) MayResumeRun(ctx context.Context, did syntax.DID, id models.PipelineId) bool {
	if _, err := a.db.GetRepoByDid(did); err != nil {
		return false
	}
	s, err := a.authority(ctx, did, "", false)
	if err != nil || s.private {
		return false
	}
	p, err := a.db.GetRepoPipeline(ctx, did.String(), id, false, false)
	return err == nil && p.RepoDID == did.String() && !p.PrivateRun
}
