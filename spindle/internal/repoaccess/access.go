package repoaccess

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"golang.org/x/sync/singleflight"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/internal/authoritylease"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/xrpc/serviceauth"
)

var (
	ErrRefused      = errors.New("repo not found")
	ErrPublicDenied = errors.New("access denied")
	ErrOtherSpindle = fmt.Errorf("the repo names another spindle: %w", ErrRefused)
)

var ErrAuthorityUnavailable = fmt.Errorf("%w: %w", authoritylease.ErrUnavailable, ErrRefused)

// a public repo isn't secret. if its knot can't vouch for a privileged op, the answer is 503, not 404
var ErrPublicUnavailable = fmt.Errorf("public repo: %w", ErrAuthorityUnavailable)

func authorityFailure(err error) error {
	if errors.Is(err, knotclient.ErrNotFound) || errors.Is(err, knotclient.ErrDenied) || errors.Is(err, knotclient.ErrNoKnot) || errors.Is(err, identity.ErrDIDNotFound) {
		return ErrRefused
	}
	return ErrAuthorityUnavailable
}

const observationLimit = 10 * time.Second

type Principal struct{ token serviceauth.Verified }

func VerifiedPrincipal(token serviceauth.Verified) Principal { return Principal{token: token} }

func (p Principal) resolve(repo, aud syntax.DID, method syntax.NSID, now time.Time) (syntax.DID, error) {
	issuer := p.token.Issuer()
	if issuer == "" {
		return "", nil
	}
	if p.token.Audience() != aud || p.token.Method() != method || !now.Before(p.token.ExpiresAt()) {
		return "", ErrRefused
	}
	if !p.token.Delegated() {
		if issuer == repo || p.token.RepoIssuer() {
			return "", ErrRefused
		}
		return issuer, nil
	}
	person := p.token.Controller()
	if issuer != repo || person == "" || person == repo {
		return "", ErrRefused
	}
	return person, nil
}

type ReadGrant struct {
	scope     scope
	principal Principal
}
type PushGrant struct{ scope scope }
type SettingsGrant struct{ scope scope }

type scope struct {
	access       *Access
	repo         db.Repo
	actor        syntax.DID
	private      bool
	history      bool
	sourceMember bool
	member       bool
	method       syntax.NSID
	until        time.Time
	leaseUntil   time.Time
}

type Refresher interface {
	RefreshRepo(context.Context, syntax.DID) error
}

type Access struct {
	renewals                        *singleflight.Group
	ops                             Operations
	db                              *db.DB
	knots                           *knotclient.Client
	server                          *config.Server
	now                             func() time.Time
	refresh                         Refresher
	interactive, anonymous, renewal *observationLane
	// public privileged checks get their own lane, not the one private observations use
	privileged   *observationLane
	declareSlots chan struct{}
}

func New(d *db.DB, knots *knotclient.Client, server config.Server, refresh Refresher, now func() time.Time) *Access {
	return NewLive(d, knots, &server, refresh, now)
}

func NewLive(d *db.DB, knots *knotclient.Client, server *config.Server, refresh Refresher, now func() time.Time) *Access {
	if now == nil {
		now = time.Now
	}
	return &Access{renewals: new(singleflight.Group), db: d, knots: knots, server: server, now: now, refresh: refresh,
		interactive: newObservationLane(32, 4), anonymous: newObservationLane(2, 1), renewal: newObservationLane(32, 8),
		privileged:   newObservationLane(16, 2),
		declareSlots: make(chan struct{}, 2),
	}
}

func refuse() (scope, error) { return scope{}, ErrRefused }

func (a *Access) scope(ctx context.Context, did syntax.DID, p Principal, method syntax.NSID, requireMember bool) (scope, error) {
	if a == nil || a.db == nil {
		return refuse()
	}
	actor, err := p.resolve(did, a.server.Did(), method, a.now())
	if err != nil || (requireMember && actor == "") {
		return refuse()
	}
	allowPrivate := ClassifyMethod(method) != ReadMethod || p.token.Delegated()
	s, err := a.observe(ctx, did, actor, requireMember, false, allowPrivate)
	if err != nil {
		return scope{}, err
	}
	s.method = method
	s.member = requireMember
	s.leaseUntil = s.until
	// a knot that can't answer costs the history, never the read
	_ = a.readHistory(ctx, &s, allowPrivate)
	if end := p.token.ExpiresAt(); !end.IsZero() && end.Before(s.until) {
		s.until = end
	}
	if !a.now().Before(s.until) {
		return refuse()
	}
	return s, nil
}

// a member already asked the knot, anyone else asks it here
func (a *Access) readHistory(ctx context.Context, s *scope, allowPrivate bool) error {
	if s.private {
		s.history, s.sourceMember = true, true
		return nil
	}
	if s.actor == "" || !historyMethod(s.method) {
		return nil
	}
	live := s.member
	if !live {
		err := a.publicAuthority(ctx, &s.repo, s.actor, nil)
		if errors.Is(err, ErrAuthorityUnavailable) {
			return err
		}
		live = err == nil
	}
	wasPrivate, err := a.db.WasPrivate(ctx, s.repo.RepoDid)
	s.history = live && allowPrivate && err == nil && wasPrivate
	s.sourceMember = live
	return nil
}

type MethodClass uint8

const (
	UnscopedMethod MethodClass = iota
	ReadMethod
	PushMethod
	SettingsMethod
)

func ClassifyMethod(method syntax.NSID) MethodClass {
	switch method {
	case org_tangled.CiGetPipelineNSID, org_tangled.CiQueryPipelinesNSID, org_tangled.CiSubscribePipelineLogsNSID,
		org_tangled.CiGetWorkflowDefinitionNSID, org_tangled.CiListWorkflowDefinitionsNSID:
		return ReadMethod
	case org_tangled.EventNotifyEventNSID, org_tangled.CiApprovePipelineNSID, org_tangled.CiCancelPipelineNSID, org_tangled.CiRetryPipelineNSID:
		return PushMethod
	case org_tangled.SecretAddSecretNSID, org_tangled.SecretRemoveSecretNSID, org_tangled.SecretListSecretsNSID,
		org_tangled.WebhookCreateWebhookNSID, org_tangled.WebhookUpdateWebhookNSID, org_tangled.WebhookDeleteWebhookNSID,
		org_tangled.WebhookRetryWebhookDeliveryNSID, org_tangled.WebhookListWebhooksNSID, org_tangled.WebhookListWebhookDeliveriesNSID:
		return SettingsMethod
	default:
		return UnscopedMethod
	}
}

func (a *Access) Read(ctx context.Context, did syntax.DID, p Principal, method syntax.NSID) (ReadGrant, error) {
	if ClassifyMethod(method) != ReadMethod {
		return ReadGrant{}, ErrRefused
	}
	s, err := a.scope(ctx, did, p, method, false)
	return ReadGrant{scope: s, principal: p}, err
}

func (a *Access) Push(ctx context.Context, did syntax.DID, p Principal, method syntax.NSID) (PushGrant, error) {
	if ClassifyMethod(method) != PushMethod {
		return PushGrant{}, ErrRefused
	}
	s, err := a.scope(ctx, did, p, method, true)
	return PushGrant{scope: s}, err
}

func (a *Access) Settings(ctx context.Context, did syntax.DID, p Principal, method syntax.NSID) (SettingsGrant, error) {
	if ClassifyMethod(method) != SettingsMethod {
		return SettingsGrant{}, ErrRefused
	}
	s, err := a.scope(ctx, did, p, method, true)
	if err != nil {
		return SettingsGrant{}, err
	}
	if !a.now().Before(s.until) {
		return SettingsGrant{}, ErrRefused
	}
	return SettingsGrant{scope: s}, nil
}

func (s scope) bound(a *Access, method syntax.NSID) bool {
	return a != nil && s.access == a && s.repo.RepoDid != "" && s.method == method && a.now().Before(s.until)
}

func (s scope) valid(a *Access, method syntax.NSID) bool {
	if !s.bound(a, method) || a.db == nil || !a.active(&s.repo, s.actor) {
		return false
	}
	did := s.repo.RepoDid
	ctx := context.Background()
	public, err := a.db.PublicRepo(ctx, did)
	if s.private {
		if !errors.Is(err, sql.ErrNoRows) {
			return false
		}
		enrolled, err := a.db.GetRepoByDid(did)
		if err != nil || enrolled.Owner != s.repo.Owner {
			return false
		}
		declarer, err := a.db.RepoDeclarer(did)
		return err == nil && declarer == s.repo.Owner
	}
	if err != nil || public.Owner != s.repo.Owner || public.Knot != s.repo.Knot {
		return false
	}
	if (!s.member && (!s.sourceMember || s.history)) || s.actor == public.Owner {
		return true
	}
	projected, err := a.db.IsProjectedCollaborator(ctx, did, s.actor)
	return err == nil && projected
}

func (g ReadGrant) Renew(ctx context.Context) (ReadGrant, error) {
	old := g.scope
	if old.access == nil || old.method != org_tangled.CiSubscribePipelineLogsNSID || !old.access.now().Before(old.leaseUntil) {
		return ReadGrant{}, ErrRefused
	}
	a := old.access
	next, err := a.authority(leaseRenewal(ctx), old.repo.RepoDid, old.actor, old.member)
	if err != nil {
		return ReadGrant{}, err
	}
	next.method, next.member, next.leaseUntil = old.method, old.member, next.until
	if err := a.readHistory(ctx, &next, g.principal.token.Delegated()); err != nil {
		return ReadGrant{}, err
	}
	if !sameAuthority(old, next) || old.history != next.history || old.sourceMember != next.sourceMember {
		return ReadGrant{}, ErrRefused
	}
	return ReadGrant{scope: next, principal: g.principal}, nil
}

func (a *Access) authority(ctx context.Context, did, actor syntax.DID, requireMember bool) (scope, error) {
	if ctx.Value(leaseRenewalKey{}) == true {
		return a.renewAuthority(ctx, did, actor, requireMember)
	}
	return a.observe(ctx, did, actor, requireMember, true, true)
}

func (a *Access) observe(ctx context.Context, did, actor syntax.DID, requireMember, service, allowPrivate bool) (scope, error) {
	start := a.now()
	ctx, cancel := context.WithTimeout(ctx, observationLimit)
	defer cancel()
	if !actorClear(a.db, actor) {
		return refuse()
	}
	repo, err := a.db.PublicRepo(ctx, did)
	if err == nil {
		return a.public(ctx, *repo, actor, requireMember, start, nil)
	}
	if !errors.Is(err, sql.ErrNoRows) || a.knots == nil {
		return refuse()
	}
	privacy, err := a.db.RepoPrivacy(ctx, did)
	if err != nil {
		return refuse()
	}
	anonymous := actor == "" && !service
	if privacy != nil && *privacy && (!allowPrivate || anonymous) {
		return refuse()
	}
	knot, repo, private, release, err := a.observeManifest(ctx, did, anonymous, privacy != nil && !*privacy)
	if err != nil {
		if service {
			return scope{}, err
		}
		return refuse()
	}
	defer release()
	if !private {
		if a.refresh == nil || a.refresh.RefreshRepo(ctx, did) != nil {
			return refuse()
		}
		stored, err := a.db.PublicRepo(ctx, did)
		if err != nil {
			return refuse()
		}
		return a.public(ctx, *stored, actor, requireMember, start, &liveManifest{knot: knot, repo: repo})
	}

	if !allowPrivate || actor == "" && !service {
		return refuse()
	}
	stored, err := a.db.GetRepoByDid(did)
	if err != nil || stored.Owner != repo.Owner {
		return refuse()
	}
	declarer, err := a.db.RepoDeclarer(did)
	if err != nil || declarer != repo.Owner {
		return refuse()
	}
	if actor != "" && actor != repo.Owner {
		if err := a.checkCollaborator(ctx, knot, repo, actor, true, requireMember); err != nil {
			if service {
				return scope{}, err
			}
			return refuse()
		}
	}
	if !a.active(repo, actor) {
		return refuse()
	}
	observability.SetRequestVisibility(ctx, observability.VisibilityPrivate)
	return scope{access: a, repo: *repo, actor: actor, private: true, until: start.Add(observationLimit)}, nil
}

func (a *Access) public(ctx context.Context, repo db.Repo, actor syntax.DID, member bool, start time.Time, live *liveManifest) (scope, error) {
	if !a.active(&repo, actor) {
		return refuse()
	}
	if member {
		if err := a.publicAuthority(ctx, &repo, actor, live); err != nil {
			return scope{}, err
		}
	}
	observability.SetRequestVisibility(ctx, observability.VisibilityPublic)
	return scope{access: a, repo: repo, actor: actor, until: start.Add(observationLimit)}, nil
}

func historyMethod(method syntax.NSID) bool {
	switch method {
	case org_tangled.CiGetPipelineNSID, org_tangled.CiQueryPipelinesNSID, org_tangled.CiSubscribePipelineLogsNSID,
		org_tangled.CiCancelPipelineNSID, org_tangled.CiApprovePipelineNSID, org_tangled.CiRetryPipelineNSID:
		return true
	}
	return false
}

// the knot's answer, read under the slot this request already holds
type liveManifest struct {
	knot knotclient.Knot
	repo *db.Repo
}

// the db projection can miss a dropped firehose event. the knot answers for the
// manifest and the collaborator's record
func (a *Access) publicAuthority(ctx context.Context, repo *db.Repo, actor syntax.DID, live *liveManifest) error {
	if actor != repo.Owner {
		projected, err := a.db.IsProjectedCollaborator(ctx, repo.RepoDid, actor)
		if err != nil {
			return ErrRefused
		}
		if !projected {
			return ErrPublicDenied
		}
	}
	if a.knots == nil {
		return ErrRefused
	}
	if live == nil {
		knot, release, err := a.observeKnotIn(ctx, a.privileged, repo.RepoDid, false)
		if err != nil {
			return publicFailure(err)
		}
		defer release()
		manifest, private, err := a.manifestAt(ctx, knot, repo.RepoDid)
		if err != nil {
			return publicFailure(err)
		}
		if private {
			return ErrRefused
		}
		live = &liveManifest{knot: knot, repo: manifest}
	}
	switch {
	case live.repo.Owner != repo.Owner:
		return ErrPublicUnavailable
	case actor == live.repo.Owner:
		return nil
	}
	err := a.checkCollaborator(ctx, live.knot, repo, actor, false, false)
	if err != nil && !errors.Is(err, ErrAuthorityUnavailable) {
		return ErrPublicDenied
	}
	return publicFailure(err)
}

func publicFailure(err error) error {
	if errors.Is(err, ErrAuthorityUnavailable) {
		return ErrPublicUnavailable
	}
	return err
}

func (a *Access) checkCollaborator(ctx context.Context, knot knotclient.Knot, repo *db.Repo, actor syntax.DID, private, recheck bool) error {
	var record *org_tangled.GraphCollaborator
	if err := a.knots.GetRecord(ctx, knot, repo.RepoDid, org_tangled.GraphCollaboratorNSID, actor.String(), &record); err != nil {
		return authorityFailure(err)
	}
	if record == nil {
		return ErrRefused
	}
	if recheck {
		check, visibility, err := a.manifestAt(ctx, knot, repo.RepoDid)
		if err != nil {
			return err
		}
		if private != visibility || check.Owner != repo.Owner || check.Rkey != repo.Rkey {
			return ErrRefused
		}
	}
	return nil
}

func (a *Access) admitted(person syntax.DID) bool {
	ok, err := db.Enrolls(a.db, a.server, person)
	return err == nil && ok
}

func actorClear(q db.DBTX, actor syntax.DID) bool {
	if actor == "" {
		return true
	}
	var banned bool
	err := q.QueryRow(`select exists(select 1 from bans where subject_did = ?)`, actor).Scan(&banned)
	return err == nil && !banned
}

func (a *Access) active(repo *db.Repo, actor syntax.DID) bool {
	ban, err := a.db.IsBanned(repo.RepoDid, repo.Owner)
	if err != nil || ban != nil {
		return false
	}
	wiping, err := a.db.WipeExists(repo.RepoDid)
	return err == nil && !wiping && (actor == repo.Owner || actorClear(a.db, actor))
}

func (a *Access) manifest(ctx context.Context, did syntax.DID) (knotclient.Knot, *db.Repo, bool, error) {
	knot, err := a.knots.AuthorityKnot(ctx, did)
	if err != nil {
		return knotclient.Knot{}, nil, false, authorityFailure(err)
	}
	repo, private, err := a.manifestAt(ctx, knot, did)
	if refreshAfter(err) {
		next, resolveErr := a.knots.KnotOfFresh(ctx, did)
		if resolveErr != nil {
			return knotclient.Knot{}, nil, false, authorityFailure(resolveErr)
		}
		if next != knot {
			knot = next
			repo, private, err = a.manifestAt(ctx, knot, did)
		}
	}
	return knot, repo, private, err
}

func (a *Access) manifestAt(ctx context.Context, knot knotclient.Knot, did syntax.DID) (*db.Repo, bool, error) {
	return a.manifestAtLegacy(ctx, knot, did, false)
}

func (a *Access) manifestAtLegacy(ctx context.Context, knot knotclient.Knot, did syntax.DID, legacy bool) (*db.Repo, bool, error) {
	foster := ""
	if legacy {
		foster = a.server.FosterKnot
	}
	m, src, err := a.knots.ReadManifest(ctx, knot, did, foster)
	if err != nil {
		return nil, false, authorityFailure(err)
	}
	if src != knot && m.Visibility != nil && *m.Visibility == "private" {
		return nil, false, ErrRefused
	}

	if m.Declaration == nil {
		return nil, false, ErrRefused
	}
	owner, err := syntax.ParseDID(m.Declaration.Owner)
	if err != nil {
		return nil, false, ErrRefused
	}
	rkey, err := syntax.ParseRecordKey(strings.ToLower(m.Declaration.Name))
	if err != nil {
		return nil, false, ErrRefused
	}
	private := false
	if m.Visibility != nil {
		switch *m.Visibility {
		case "private":
			private = true
		case "public":
		default:
			return nil, false, ErrRefused
		}
	}
	repo := &db.Repo{RepoDid: did, Owner: owner, Rkey: rkey, Name: m.Declaration.Name, Knot: knot.Host, CreatedAt: m.CreatedAt}
	if m.Spindle == nil || *m.Spindle != a.server.Did().String() {
		return repo, private, ErrOtherSpindle
	}
	return repo, private, nil
}
