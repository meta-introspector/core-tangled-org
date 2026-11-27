package xrpc

import (
	"context"
	"log/slog"
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/golang-jwt/jwt/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/idresolver"
	"tangled.org/core/notifier"
	"tangled.org/core/spindle/artifactstore"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/spindle/webhook"
	"tangled.org/core/workflow"
	"tangled.org/core/xrpc/serviceauth"
)

type testTrigger interface {
	TriggerManual(context.Context, syntax.DID, syntax.DID, string, string, []string, []*workflow.TriggerPair) (models.PipelineId, error)
	ApprovePipeline(context.Context, syntax.DID, models.PipelineId) error
	RetryPipeline(context.Context, syntax.DID, syntax.DID, models.PipelineId, []string) (models.PipelineId, error)
	ListWorkflowDefinitions(context.Context, syntax.DID, string) ([]*models.WorkflowDefinition, error)
}

type testXrpc struct {
	Logger         *slog.Logger
	Db             *db.DB
	Engines        map[string]models.Engine
	Config         *config.Config
	ArtifactReader artifactstore.Reader
	Resolver       *idresolver.Resolver
	Vault          secrets.Manager
	Notifier       *notifier.Notifier
	Webhooks       *webhook.Service
	ServiceAuth    *serviceauth.ServiceAuth
	Trigger        testTrigger
	QuotaStore     quota.Store
	Wiper          RepoWiper
	Backfill       OwnerBackfill
	Knots          *knotclient.Client
	Events         EventNotifier
	Repos          repoaccess.Refresher
	Now            func() time.Time
	controller     syntax.DID
	audience       string
}

func (x *testXrpc) configured() *Xrpc {
	cfg := config.Config{}
	if x.Config != nil {
		cfg = *x.Config
	}
	server := cfg.Server
	server.Hostname = strings.TrimPrefix(bannedTestAudience, "did:web:")
	if x.audience != "" {
		server.Hostname = strings.TrimPrefix(x.audience, "did:web:")
	}
	if server.Admission == "" {
		server.Admission = config.AdmissionOpen
	}
	ops := repoaccess.Operations{Vault: x.Vault, Artifacts: x.ArtifactReader, Notifier: x.Notifier, Engines: x.Engines,
		Quota: x.QuotaStore, RepoWebhookLimit: cfg.Quota.Repo.Webhooks, OwnerWebhookLimit: cfg.Quota.User.Webhooks}
	if x.Trigger != nil {
		ops.Trigger = func(ctx context.Context, grant repoaccess.RunGrant, sha, ref string, w []string, in []*workflow.TriggerPair) (models.PipelineId, error) {
			return x.Trigger.TriggerManual(ctx, grant.Actor(), grant.Repo().RepoDid, sha, ref, w, in)
		}
		ops.Approve = func(ctx context.Context, grant repoaccess.RunGrant, id models.PipelineId) error {
			return x.Trigger.ApprovePipeline(ctx, grant.Repo().RepoDid, id)
		}
		ops.Retry = func(ctx context.Context, grant repoaccess.RunGrant, id models.PipelineId, names []string) (models.PipelineId, error) {
			return x.Trigger.RetryPipeline(ctx, grant.Actor(), grant.Repo().RepoDid, id, names)
		}
		ops.Definitions = func(ctx context.Context, repo db.Repo, ref string, private bool) ([]*models.WorkflowDefinition, error) {
			return x.Trigger.ListWorkflowDefinitions(ctx, repo.RepoDid, ref)
		}
	}
	if x.Webhooks != nil {
		ops.Redeliver = x.Webhooks.RedeliverAuthorized
	}
	qs := x.QuotaStore
	if qs == nil && x.Db != nil {
		qs = db.NewQuotaStore(x.Db, quota.Defaults{})
	}
	logger := x.Logger
	if logger == nil {
		logger = slog.Default()
	}
	sa := x.ServiceAuth
	if sa == nil {
		sa = serviceauth.NewServiceAuth(logger, identity.NewMockDirectory(), bannedTestAudience)
	}
	var refresh repoaccess.Refresher
	if x.Repos != nil {
		refresh = testDeclarationRefresher{x.Repos, x.Db}
	}
	return &Xrpc{Logger: logger, Access: repoaccess.New(x.Db, x.Knots, server, refresh, nil).WithOperations(ops), Admin: x.Db,
		Config: &cfg, ServiceAuth: sa, QuotaStore: qs, Wiper: x.Wiper, Backfill: x.Backfill, Events: x.Events, Now: x.Now}
}

func (x *testXrpc) Router() http.Handler { return x.configured().Router() }

func (x *testXrpc) asVerified(w http.ResponseWriter, r *http.Request, method syntax.NSID, handler http.HandlerFunc) {
	issuer, _ := r.Context().Value(ActorDid).(syntax.DID)
	if issuer == "" {
		handler(w, r)
		return
	}
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		panic(err)
	}
	dir := identity.NewMockDirectory()
	pub, err := key.PublicKey()
	if err != nil {
		panic(err)
	}
	ident := identity.Identity{DID: issuer, Keys: map[string]identity.VerificationMethod{"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()}}}
	controller := syntax.DID("")
	if x.controller != "" && x.Db != nil {
		if _, err := x.Db.GetRepoByDid(issuer); err == nil {
			controller = x.controller
			ident.Services = map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: "https://knot.test"}}
		}
	}
	dir.Insert(ident)

	token, err := signTestPrincipal(key, issuer, controller, bannedTestAudience, method)
	if err != nil {
		panic(err)
	}
	r = r.Clone(r.Context())
	r.URL.Path = "/" + method.String()
	r.Header.Set("Authorization", "Bearer "+token)
	sa := serviceauth.NewServiceAuth(slog.Default(), dir, bannedTestAudience)
	sa.VerifyServiceAuth(handler).ServeHTTP(w, r)
}

func signTestPrincipal(key atcrypto.PrivateKey, issuer, controller syntax.DID, aud string, method syntax.NSID) (string, error) {
	if controller == "" {
		return auth.SignServiceAuth(issuer, aud, time.Minute, &method, key)
	}
	claims := jwt.MapClaims{"iss": issuer.String(), "aud": aud, "lxm": method.String(), "iat": time.Now().Unix(), "exp": time.Now().Add(time.Minute).Unix(), "act": map[string]string{"sub": controller.String()}}
	return jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(key)
}

func (x *testXrpc) handleOrgTangledCiGetPipeline(w http.ResponseWriter, r *http.Request) {
	x.configured().handleOrgTangledCiGetPipeline(w, r)
}

func (x *testXrpc) handleOrgTangledCiQueryPipelines(w http.ResponseWriter, r *http.Request) {
	x.configured().handleOrgTangledCiQueryPipelines(w, r)
}

func (x *testXrpc) handleOrgTangledCiSubscribePipelineLogs(w http.ResponseWriter, r *http.Request) {
	x.configured().handleOrgTangledCiSubscribePipelineLogs(w, r)
}

func (x *testXrpc) handleOrgTangledCiGetWorkflowDefinition(w http.ResponseWriter, r *http.Request) {
	x.configured().handleOrgTangledCiGetWorkflowDefinition(w, r)
}

func (x *testXrpc) handleOrgTangledCiListWorkflowDefinitions(w http.ResponseWriter, r *http.Request) {
	x.configured().handleOrgTangledCiListWorkflowDefinitions(w, r)
}

func (x *testXrpc) handleOrgTangledSecretAddSecret(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.SecretAddSecretNSID, x.configured().handleOrgTangledSecretAddSecret)
}

func (x *testXrpc) handleOrgTangledSecretRemoveSecret(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.SecretRemoveSecretNSID, x.configured().handleOrgTangledSecretRemoveSecret)
}

func (x *testXrpc) handleOrgTangledSecretListSecrets(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.SecretListSecretsNSID, x.configured().handleOrgTangledSecretListSecrets)
}

func (x *testXrpc) handleOrgTangledCiDeclareRepo(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.CiDeclareRepoNSID, x.configured().handleOrgTangledCiDeclareRepo)
}

func (x *testXrpc) handleOrgTangledCiApprovePipeline(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.CiApprovePipelineNSID, x.configured().handleOrgTangledCiApprovePipeline)
}

func (x *testXrpc) handleOrgTangledCiCancelPipeline(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.CiCancelPipelineNSID, x.configured().handleOrgTangledCiCancelPipeline)
}

func (x *testXrpc) handleOrgTangledCiRetryPipeline(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.CiRetryPipelineNSID, x.configured().handleOrgTangledCiRetryPipeline)
}

func (x *testXrpc) handleOrgTangledEventNotifyEvent(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.EventNotifyEventNSID, x.configured().handleOrgTangledEventNotifyEvent)
}

func (x *testXrpc) WebhookCreate(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.WebhookCreateWebhookNSID, x.configured().WebhookCreate)
}

func (x *testXrpc) WebhookUpdate(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.WebhookUpdateWebhookNSID, x.configured().WebhookUpdate)
}

func (x *testXrpc) WebhookDelete(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.WebhookDeleteWebhookNSID, x.configured().WebhookDelete)
}

func (x *testXrpc) WebhookList(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.WebhookListWebhooksNSID, x.configured().WebhookList)
}

func (x *testXrpc) WebhookRetryDelivery(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.WebhookRetryWebhookDeliveryNSID, x.configured().WebhookRetryDelivery)
}

func (x *testXrpc) WebhookGetDeliveriesForWebhooks(w http.ResponseWriter, r *http.Request) {
	x.asVerified(w, r, org_tangled.WebhookListWebhookDeliveriesNSID, x.configured().WebhookGetDeliveriesForWebhooks)
}

func (x *testXrpc) AllowListAdd(w http.ResponseWriter, r *http.Request) {
	x.configured().AllowListAdd(w, r)
}

func (x *testXrpc) AllowListRemove(w http.ResponseWriter, r *http.Request) {
	x.configured().AllowListRemove(w, r)
}

func (x *testXrpc) AllowListList(w http.ResponseWriter, r *http.Request) {
	x.configured().AllowListList(w, r)
}

func (x *testXrpc) Ban(w http.ResponseWriter, r *http.Request) { x.configured().Ban(w, r) }

func (x *testXrpc) Unban(w http.ResponseWriter, r *http.Request) { x.configured().Unban(w, r) }

func (x *testXrpc) GetBan(w http.ResponseWriter, r *http.Request) { x.configured().GetBan(w, r) }

func (x *testXrpc) ListBans(w http.ResponseWriter, r *http.Request) { x.configured().ListBans(w, r) }

func (x *testXrpc) SetLimit(w http.ResponseWriter, r *http.Request) { x.configured().SetLimit(w, r) }

func (x *testXrpc) UnsetLimit(w http.ResponseWriter, r *http.Request) {
	x.configured().UnsetLimit(w, r)
}

func (x *testXrpc) GetLimit(w http.ResponseWriter, r *http.Request) { x.configured().GetLimit(w, r) }

func (x *testXrpc) ListLimits(w http.ResponseWriter, r *http.Request) {
	x.configured().ListLimits(w, r)
}

func (x *testXrpc) ReleaseNars(w http.ResponseWriter, r *http.Request) {
	x.configured().ReleaseNars(w, r)
}

func (x *testXrpc) GetUsage(w http.ResponseWriter, r *http.Request) { x.configured().GetUsage(w, r) }

func (x *testXrpc) CreateInviteCode(w http.ResponseWriter, r *http.Request) {
	x.configured().CreateInviteCode(w, r)
}

func (x *testXrpc) RedeemInviteCode(w http.ResponseWriter, r *http.Request) {
	x.configured().RedeemInviteCode(w, r)
}

func (x *testXrpc) handleOrgTangledSpindleDescribeSpindle(w http.ResponseWriter, r *http.Request) {
	x.configured().handleOrgTangledSpindleDescribeSpindle(w, r)
}

func addTestPublicRepo(t *testing.T, d *db.DB, repo db.Repo) {
	t.Helper()
	if err := d.AddRepo(repo); err != nil {
		t.Fatal(err)
	}
	if err := d.ConfirmPublicRepo(repo); err != nil {
		t.Fatal(err)
	}
	if err := d.DeclareRepo(repo.RepoDid, repo.Owner); err != nil {
		t.Fatal(err)
	}
}

func (x *testXrpc) refuseBanned(next http.Handler) http.Handler {
	return x.configured().refuseBanned(next)
}

type testDeclarationRefresher struct {
	repoaccess.Refresher
	db *db.DB
}

func (f testDeclarationRefresher) ConfirmDeclaration(ctx context.Context, p repoaccess.PendingDeclaration) error {
	repo, err := p.Repo()
	if err != nil {
		return err
	}
	if err := f.RefreshRepo(ctx, repo.RepoDid); err != nil {
		return err
	}
	return f.db.DeclareRepo(repo.RepoDid, repo.Owner)
}
