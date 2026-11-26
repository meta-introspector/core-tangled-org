package xrpc

import (
	"context"
	"database/sql"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/go-chi/chi/v5"
	"github.com/go-chi/cors"
	"github.com/hashicorp/golang-lru/v2/expirable"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/gitutil"
	"tangled.org/core/idresolver"
	"tangled.org/core/notifier"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/artifactstore"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/spindle/webhook"
	"tangled.org/core/workflow"
	xrpcerr "tangled.org/core/xrpc/errors"
	"tangled.org/core/xrpc/serviceauth"
)

const ActorDid = serviceauth.ActorDid

var (
	ErrNoMatchingWorkflows = errors.New("no workflows to run")
	ErrNotifyBusy          = errors.New("too many events in flight")
	// anonymous reads can reach the knot, they're limited per repo for that
	ErrDefinitionsBusy = errors.New("too many workflow definition reads for this repo, try again shortly")
	ErrOwnerPaused     = errors.New("this owner isn't admitted on this spindle right now, so nothing runs or is sent for their repos")
	ErrNotRetryable    = errors.New("the pipeline was never approved or was stored without a spec to rerun")
	ErrOtherSpindle    = errors.New("the repo's manifest names another spindle")
)

func writeOwnerPaused(w http.ResponseWriter) {
	writeError(w, xrpcerr.XrpcError{Tag: "OwnerPaused", Message: ErrOwnerPaused.Error()}, http.StatusForbidden)
}

// the cap lives here because json handlers decode straight off the body
const maxBodyBytes = 1 << 20

func limitBody(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		r.Body = http.MaxBytesReader(w, r.Body, maxBodyBytes)
		next.ServeHTTP(w, r)
	})
}

var bannedDIDError = xrpcerr.NewXrpcError(xrpcerr.WithTag("AccessControl"), xrpcerr.WithMessage("This DID is banned on this spindle."))

func (x *Xrpc) refuseBanned(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if actor, ok := r.Context().Value(ActorDid).(syntax.DID); ok {
			ban, err := x.Db.GetBan(actor)
			if err != nil {
				writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
				return
			}
			if ban != nil {
				x.Logger.WarnContext(r.Context(), "refusing a banned did", "did", actor)
				writeError(w, bannedDIDError, http.StatusForbidden)
				return
			}
		}
		next.ServeHTTP(w, r)
	})
}

func requireSha(sha string) error {
	if !gitutil.Rev(sha).IsObjectID() {
		return fmt.Errorf("sha must be a commit hash of 40 or 64 lowercase hex characters")
	}
	return nil
}

// this is to break an import cycle. spindle imports this package for Xrpc,
// so this package can't import *spindle.Spindle back.
type PipelineTrigger interface {
	TriggerManual(ctx context.Context, actor, repoDid syntax.DID, sha, ref string, workflows []string, inputs []*workflow.TriggerPair) (models.PipelineId, error)
	ApprovePipeline(ctx context.Context, repoDid syntax.DID, id models.PipelineId) error
	RetryPipeline(ctx context.Context, actor, repoDid syntax.DID, id models.PipelineId, workflows []string) (models.PipelineId, error)
	ListWorkflowDefinitions(ctx context.Context, repoDid syntax.DID, ref string) ([]*models.WorkflowDefinition, error)
}

type NotifyResult struct {
	Pipeline models.PipelineId
	Report   []string
}

type EventNotifier interface {
	NotifyEvent(ctx context.Context, knot knotclient.Knot, repoDid syntax.DID, event *org_tangled.EventNotifyEvent_Input_Event) (NotifyResult, error)
}

type RepoDeclarer interface {
	DeclareRepo(ctx context.Context, caller, repoDid syntax.DID) error
}

type RepoWiper interface {
	WipeRepo(ctx context.Context, repoDid syntax.DID, reason string) error
	WipeOwner(ctx context.Context, ownerDid syntax.DID, reason string) error
}

type Xrpc struct {
	Logger         *slog.Logger
	Db             *db.DB
	Enforcer       *rbac.Enforcer
	Engines        map[string]models.Engine
	Config         *config.Config
	ArtifactReader artifactstore.Reader
	Resolver       *idresolver.Resolver
	Vault          secrets.Manager
	Notifier       *notifier.Notifier
	Webhooks       *webhook.Service
	ServiceAuth    *serviceauth.ServiceAuth
	Trigger        PipelineTrigger
	QuotaStore     quota.Store
	Wiper          RepoWiper
	Backfill       OwnerBackfill
	Knots          *knotclient.Client
	Events         EventNotifier
	Repos          RepoRefresher
	Declarer       RepoDeclarer
	Now            func() time.Time // defaults to time.Now

	unknownOnce sync.Once
	unknown     *expirable.LRU[syntax.DID, struct{}]
	lookups     chan struct{}

	notifyReplay serviceauth.ReplayGuard
}

func (x *Xrpc) Router() http.Handler {
	r := chi.NewRouter()
	r.Use(observability.WithRequestVisibility)

	// browsers preflight anything carrying a service auth header, and without an
	// answer they drop the real request before it leaves
	if x.Config != nil && len(x.Config.Server.CorsOrigins) > 0 {
		r.Use(cors.Handler(cors.Options{
			AllowedOrigins: x.Config.Server.CorsOrigins,
			AllowedMethods: []string{http.MethodGet, http.MethodPost},
			AllowedHeaders: []string{"Authorization", "Content-Type"},
			MaxAge:         86400,
		}))
	}

	r.Use(limitBody)

	r.Get("/"+org_tangled.SpindleDescribeSpindleNSID, x.handleOrgTangledSpindleDescribeSpindle)
	r.Group(func(r chi.Router) {
		r.Use(x.privateReads)
		r.Get("/"+org_tangled.CiGetWorkflowDefinitionNSID, x.handleOrgTangledCiGetWorkflowDefinition)
		r.Get("/"+org_tangled.CiListWorkflowDefinitionsNSID, x.handleOrgTangledCiListWorkflowDefinitions)
		r.Get("/"+org_tangled.CiSubscribePipelineLogsNSID, x.handleOrgTangledCiSubscribePipelineLogs)
		r.Get("/"+org_tangled.CiQueryPipelinesNSID, x.handleOrgTangledCiQueryPipelines)
		r.Get("/"+org_tangled.CiGetPipelineNSID, x.handleOrgTangledCiGetPipeline)
	})

	// authenticated endpoints
	r.Group(func(r chi.Router) {
		r.Use(x.ServiceAuth.VerifyServiceAuth)

		r.Post("/"+org_tangled.EventNotifyEventNSID, x.handleOrgTangledEventNotifyEvent)

		r.Group(func(r chi.Router) {
			r.Use(x.refuseBanned)

			r.Post("/"+org_tangled.SecretAddSecretNSID, x.handleOrgTangledSecretAddSecret)
			r.Post("/"+org_tangled.SecretRemoveSecretNSID, x.handleOrgTangledSecretRemoveSecret)
			r.Get("/"+org_tangled.SecretListSecretsNSID, x.handleOrgTangledSecretListSecrets)
			r.Post("/"+org_tangled.CiCancelPipelineNSID, x.handleOrgTangledCiCancelPipeline)
			r.Post("/"+org_tangled.CiApprovePipelineNSID, x.handleOrgTangledCiApprovePipeline)
			r.Post("/"+org_tangled.CiRetryPipelineNSID, x.handleOrgTangledCiRetryPipeline)
			r.Post("/"+org_tangled.CiDeclareRepoNSID, x.handleOrgTangledCiDeclareRepo)
			r.Post("/"+org_tangled.TempSpindleQuotaSetNSID, x.SetLimit)
			r.Post("/"+org_tangled.TempSpindleQuotaUnsetNSID, x.UnsetLimit)
			r.Get("/"+org_tangled.TempSpindleQuotaGetNSID, x.GetLimit)
			r.Get("/"+org_tangled.TempSpindleQuotaListNSID, x.ListLimits)
			r.Get("/"+org_tangled.TempSpindleQuotaUsageNSID, x.GetUsage)
			r.Post("/"+org_tangled.TempSpindleQuotaReleaseNarsNSID, x.ReleaseNars)
			r.Post("/"+org_tangled.TempSpindleModerationBanNSID, x.Ban)
			r.Post("/"+org_tangled.TempSpindleModerationUnbanNSID, x.Unban)
			r.Get("/"+org_tangled.TempSpindleModerationGetBanNSID, x.GetBan)
			r.Get("/"+org_tangled.TempSpindleModerationListBansNSID, x.ListBans)
			r.Post("/"+org_tangled.TempSpindleAllowListAddNSID, x.AllowListAdd)
			r.Post("/"+org_tangled.TempSpindleAllowListRemoveNSID, x.AllowListRemove)
			r.Get("/"+org_tangled.TempSpindleAllowListListNSID, x.AllowListList)
			r.Post("/"+org_tangled.TempServerCreateInviteCodeNSID, x.CreateInviteCode)
			r.Post("/"+org_tangled.TempServerRedeemInviteCodeNSID, x.RedeemInviteCode)

			r.Post("/"+org_tangled.WebhookCreateWebhookNSID, x.WebhookCreate)
			r.Post("/"+org_tangled.WebhookUpdateWebhookNSID, x.WebhookUpdate)
			r.Post("/"+org_tangled.WebhookDeleteWebhookNSID, x.WebhookDelete)
			r.Post("/"+org_tangled.WebhookRetryWebhookDeliveryNSID, x.WebhookRetryDelivery)
			r.Get("/"+org_tangled.WebhookListWebhooksNSID, x.WebhookList)
			r.Get("/"+org_tangled.WebhookListWebhookDeliveriesNSID, x.WebhookGetDeliveriesForWebhooks)
		})
	})

	return r
}

func invalidRequest(err error) xrpcerr.XrpcError {
	return xrpcerr.NewXrpcError(xrpcerr.WithTag("InvalidRequest"), xrpcerr.WithError(err))
}

func pipelineNotFound(err error) xrpcerr.XrpcError {
	return xrpcerr.NewXrpcError(xrpcerr.WithTag("PipelineNotFound"), xrpcerr.WithError(err))
}

// pipeline ids are spindle-wide, so a pipeline of another repo reads as missing
func (x *Xrpc) repoPipeline(ctx context.Context, repo syntax.DID, id models.PipelineId, includePrivate bool) (*models.PipelineRecord, error) {
	p, err := x.Db.GetVisiblePipeline(ctx, id, includePrivate)
	if err != nil {
		return nil, err
	}
	if p.RepoDID != repo.String() {
		return nil, sql.ErrNoRows
	}
	x.includePipelineVisibility(ctx, p)
	return p, nil
}

// this is slightly different from http_util::write_error to follow the spec:
//
// the json object returned must include an "error" and a "message"
func writeError(w http.ResponseWriter, e xrpcerr.XrpcError, status int) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(e)
}

func writeJson(w http.ResponseWriter, status int, response any) error {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	return json.NewEncoder(w).Encode(response)
}

func (x *Xrpc) writeResponse(w http.ResponseWriter, r *http.Request, status int, response any) {
	if err := writeJson(w, status, response); err != nil {
		x.Logger.ErrorContext(r.Context(), "failed to write response", "err", err)
	}
}
