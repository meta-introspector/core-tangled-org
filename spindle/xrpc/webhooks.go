package xrpc

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"strconv"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/hostutil"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
	webhookpkg "tangled.org/core/spindle/webhook"
	xrpcerr "tangled.org/core/xrpc/errors"
)

func (x *Xrpc) resolveSettingsRepo(r *http.Request, repoDidStr string) (syntax.DID, xrpcerr.XrpcError, int) {
	repoDid, xerr, ok := repoDidOf(repoDidStr)
	if !ok {
		return "", xerr, http.StatusBadRequest
	}
	if xerr, ok := x.authorizeRepoPrincipal(r, repoDid, x.settingsCheck); !ok {
		return "", xerr, repoRequestStatus(xerr)
	}
	return repoDid, xrpcerr.XrpcError{}, http.StatusOK
}

func (x *Xrpc) webhookLimit(ctx context.Context, did string, fallback int64) int64 {
	if x.QuotaStore == nil {
		return fallback
	}
	limit, err := x.QuotaStore.GetLimit(ctx, did, quota.ResourceWebhooks)
	if err != nil {
		x.Logger.WarnContext(ctx, "failed to read webhook limit", "did", did, "err", err)
		return fallback
	}
	if limit == nil {
		return fallback
	}
	return limit.Limit
}

func (x *Xrpc) webhookLimits(ctx context.Context, repoDid syntax.DID) (repoLimit, ownerLimit int64, err error) {
	repo, err := x.Db.GetRepoByDid(repoDid)
	if err != nil {
		return 0, 0, err
	}
	return x.webhookLimit(ctx, repoDid.String(), x.Config.Quota.Repo.Webhooks),
		x.webhookLimit(ctx, repo.Owner.String(), x.Config.Quota.User.Webhooks), nil
}

func validateWebhookEvents(events []string) ([]string, xrpcerr.XrpcError, bool) {
	parsed, err := models.ParseWebhookEvents(events)
	if err != nil {
		return nil, xrpcerr.XrpcError{Tag: "InvalidEvent", Message: err.Error()}, false
	}
	if len(parsed) == 0 {
		return nil, xrpcerr.XrpcError{Tag: "NoEventsSelected", Message: "at least one event must be specified"}, false
	}
	names := make([]string, 0, len(parsed))
	for _, event := range parsed {
		names = append(names, string(event))
	}
	return names, xrpcerr.XrpcError{}, true
}

func (x *Xrpc) WebhookCreate(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "WebhookCreate")

	var input org_tangled.WebhookCreateWebhook_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}

	repoDid, xerr, status := x.resolveSettingsRepo(r, input.Repo)
	if status != http.StatusOK {
		writeError(w, xerr, status)
		return
	}

	url := strings.TrimSpace(input.Url)
	if err := hostutil.ValidateExternalURL(url, x.Config.Server.Dev); err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}
	events, xerr, ok := validateWebhookEvents(derefSlice(input.Events))
	if !ok {
		writeError(w, xerr, http.StatusBadRequest)
		return
	}

	repoLimit, ownerLimit, err := x.webhookLimits(r.Context(), repoDid)
	if err != nil {
		l.ErrorContext(r.Context(), "failed to resolve webhook limits", "err", err)
		writeError(w, xrpcerr.RepoNotFoundError, http.StatusNotFound)
		return
	}

	active := true
	if input.Active != nil {
		active = *input.Active
	}
	secret := ""
	if input.Secret != nil {
		secret = strings.TrimSpace(*input.Secret)
	}

	webhook := &models.Webhook{
		RepoDid: repoDid,
		Url:     url,
		Secret:  secret,
		Active:  active,
		Events:  events,
	}
	created, err := x.Db.AddWebhook(r.Context(), webhook, repoLimit, ownerLimit)
	if err != nil {
		l.ErrorContext(r.Context(), "failed to add webhook", "err", err)
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	if !created {
		writeError(w, xrpcerr.WebhookLimitExceededError, http.StatusTooManyRequests)
		return
	}

	writeJson(w, http.StatusOK, org_tangled.WebhookCreateWebhook_Output{Id: strconv.FormatInt(webhook.Id, 10)})
}

func (x *Xrpc) WebhookUpdate(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "WebhookUpdate")

	var input org_tangled.WebhookUpdateWebhook_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}
	webhookId, err := strconv.ParseInt(input.Webhook, 10, 64)
	if err != nil {
		writeError(w, xrpcerr.XrpcError{Tag: "InvalidRequest", Message: "invalid webhook id"}, http.StatusBadRequest)
		return
	}

	repoDid, xerr, status := x.resolveSettingsRepo(r, input.Repo)
	if status != http.StatusOK {
		writeError(w, xerr, status)
		return
	}

	webhook, err := x.Db.GetWebhook(webhookId)
	if err != nil || webhook.RepoDid != repoDid {
		writeError(w, webhookNotFound(), http.StatusNotFound)
		return
	}

	if input.Url != nil {
		url := strings.TrimSpace(*input.Url)
		if url != "" {
			if err := hostutil.ValidateExternalURL(url, x.Config.Server.Dev); err != nil {
				writeError(w, xrpcerr.GenericError(err), http.StatusBadRequest)
				return
			}
			webhook.Url = url
		}
	}
	if input.Secret != nil {
		webhook.Secret = strings.TrimSpace(*input.Secret)
	}
	if input.Active != nil {
		webhook.Active = *input.Active
	}
	if len(input.Events) > 0 {
		events, xerr, ok := validateWebhookEvents(derefSlice(input.Events))
		if !ok {
			writeError(w, xerr, http.StatusBadRequest)
			return
		}
		webhook.Events = events
	}

	if err := x.Db.UpdateWebhook(webhook); err != nil {
		l.ErrorContext(r.Context(), "failed to update webhook", "err", err)
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) WebhookDelete(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "WebhookDelete")

	var input org_tangled.WebhookDeleteWebhook_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}
	webhookId, err := strconv.ParseInt(input.Webhook, 10, 64)
	if err != nil {
		writeError(w, xrpcerr.XrpcError{Tag: "InvalidRequest", Message: "invalid webhook id"}, http.StatusBadRequest)
		return
	}

	repoDid, xerr, status := x.resolveSettingsRepo(r, input.Repo)
	if status != http.StatusOK {
		writeError(w, xerr, status)
		return
	}

	webhook, err := x.Db.GetWebhook(webhookId)
	if err != nil || webhook.RepoDid != repoDid {
		writeError(w, webhookNotFound(), http.StatusNotFound)
		return
	}

	if err := x.Db.DeleteWebhook(webhook.Id); err != nil {
		l.ErrorContext(r.Context(), "failed to delete webhook", "err", err)
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) WebhookList(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "WebhookList")

	q := r.URL.Query()
	repoDid, xerr, status := x.resolveSettingsRepo(r, q.Get("repo"))
	if status != http.StatusOK {
		writeError(w, xerr, status)
		return
	}

	webhooks, err := x.Db.GetWebhooksForRepo(repoDid)
	if err != nil {
		l.ErrorContext(r.Context(), "failed to get webhooks", "err", err)
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	items := make([]*org_tangled.WebhookDefs_Webhook, 0, len(webhooks))
	for i := range webhooks {
		items = append(items, webhookToXrpc(&webhooks[i]))
	}

	writeJson(w, http.StatusOK, org_tangled.WebhookListWebhooks_Output{Webhooks: items})
}

func (x *Xrpc) WebhookGetDeliveriesForWebhooks(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "WebhookGetDeliveriesForWebhooks")

	q := r.URL.Query()
	repoDid, xerr, status := x.resolveSettingsRepo(r, q.Get("repo"))
	if status != http.StatusOK {
		writeError(w, xerr, status)
		return
	}

	raw := q["webhooks"]
	if len(raw) == 0 {
		writeError(w, xrpcerr.XrpcError{Tag: "InvalidRequest", Message: "at least one webhook id is required"}, http.StatusBadRequest)
		return
	}
	if len(raw) > maxWebhookIds {
		writeError(w, xrpcerr.GenericError(fmt.Errorf("at most %d webhooks per request", maxWebhookIds)), http.StatusBadRequest)
		return
	}

	ids := make([]int64, 0, len(raw))
	for _, value := range raw {
		id, err := strconv.ParseInt(value, 10, 64)
		if err != nil {
			writeError(w, xrpcerr.XrpcError{Tag: "InvalidRequest", Message: "invalid webhook id"}, http.StatusBadRequest)
			return
		}
		ids = append(ids, id)
	}

	deliveries, err := x.Db.GetWebhookDeliveriesForWebhooks(repoDid, ids, webhookDeliveryLimit(q.Get("limit"), 5))
	if err != nil {
		l.ErrorContext(r.Context(), "failed to get webhook deliveries", "err", err)
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	writeJson(w, http.StatusOK, org_tangled.WebhookListWebhookDeliveries_Output{
		Deliveries: deliveriesToXrpc(deliveries),
	})
}

const maxWebhookIds = 50

func webhookDeliveryLimit(raw string, fallback int) int {
	if raw == "" {
		return fallback
	}
	n, err := strconv.Atoi(raw)
	if err != nil || n < 1 || n > 100 {
		return fallback
	}
	return n
}

func (x *Xrpc) WebhookRetryDelivery(w http.ResponseWriter, r *http.Request) {
	var input org_tangled.WebhookRetryWebhookDelivery_Input
	if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
		writeError(w, xrpcerr.GenericError(err), http.StatusBadRequest)
		return
	}
	webhookId, err := strconv.ParseInt(input.Webhook, 10, 64)
	if err != nil {
		writeError(w, xrpcerr.XrpcError{Tag: "InvalidRequest", Message: "invalid webhook id"}, http.StatusBadRequest)
		return
	}

	repoDid, xerr, status := x.resolveSettingsRepo(r, input.Repo)
	if status != http.StatusOK {
		writeError(w, xerr, status)
		return
	}

	webhook, err := x.Db.GetWebhook(webhookId)
	if err != nil || webhook.RepoDid != repoDid {
		writeError(w, webhookNotFound(), http.StatusNotFound)
		return
	}

	delivery, err := x.Db.GetWebhookDelivery(input.Delivery)
	if err != nil || delivery.WebhookId != webhook.Id {
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			x.Logger.ErrorContext(r.Context(), "failed to load delivery", "err", err)
		}
		writeError(w, xrpcerr.XrpcError{Tag: "DeliveryNotFound", Message: "delivery not found"}, http.StatusNotFound)
		return
	}

	err = x.Webhooks.Redeliver(context.WithoutCancel(r.Context()), *webhook, *delivery)
	switch {
	case errors.Is(err, webhookpkg.ErrPaused):
		writeOwnerPaused(w)
		return
	case errors.Is(err, webhookpkg.ErrDeleted):
		writeError(w, webhookNotFound(), http.StatusNotFound)
		return
	case errors.Is(err, webhookpkg.ErrDisabled):
		writeError(w, xrpcerr.XrpcError{Tag: "WebhookDisabled", Message: err.Error()}, http.StatusConflict)
		return
	case errors.Is(err, webhookpkg.ErrUnsubscribed):
		writeError(w, xrpcerr.XrpcError{Tag: "WebhookUnsubscribed", Message: err.Error()}, http.StatusConflict)
		return
	case err != nil:
		x.Logger.ErrorContext(r.Context(), "failed to redeliver", "err", err)
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}

func webhookToXrpc(wh *models.Webhook) *org_tangled.WebhookDefs_Webhook {
	updated := wh.UpdatedAt.UTC().Format(syntax.AtprotoDatetimeLayout)
	return &org_tangled.WebhookDefs_Webhook{
		Id:        strconv.FormatInt(wh.Id, 10),
		Url:       wh.Url,
		Active:    wh.Active,
		Events:    refSlice(wh.Events),
		CreatedAt: wh.CreatedAt.UTC().Format(syntax.AtprotoDatetimeLayout),
		UpdatedAt: &updated,
	}
}

func deliveryToXrpc(d *models.WebhookDelivery) *org_tangled.WebhookDefs_Delivery {
	item := &org_tangled.WebhookDefs_Delivery{
		Id:        d.DeliveryId,
		Webhook:   strconv.FormatInt(d.WebhookId, 10),
		Event:     &d.Event,
		Url:       d.Url,
		Success:   d.Success,
		CreatedAt: d.CreatedAt.UTC().Format(syntax.AtprotoDatetimeLayout),
	}
	if d.RequestBody != "" {
		item.RequestBody = []byte(d.RequestBody)
	}
	if d.ResponseBody != "" {
		item.ResponseBody = []byte(d.ResponseBody)
	}
	if d.ResponseCode != 0 {
		rc := int64(d.ResponseCode)
		item.ResponseCode = &rc
	}
	return item
}

func deliveriesToXrpc(deliveries []models.WebhookDelivery) []*org_tangled.WebhookDefs_Delivery {
	items := make([]*org_tangled.WebhookDefs_Delivery, 0, len(deliveries))
	for i := range deliveries {
		items = append(items, deliveryToXrpc(&deliveries[i]))
	}
	return items
}

func webhookNotFound() xrpcerr.XrpcError {
	return xrpcerr.XrpcError{Tag: "WebhookNotFound", Message: "webhook not found"}
}

func refSlice[T any](in []T) []*T {
	out := make([]*T, len(in))
	for i := range in {
		out[i] = &in[i]
	}
	return out
}

func derefSlice[T any](in []*T) []T {
	out := make([]T, 0, len(in))
	for _, s := range in {
		if s != nil {
			out = append(out, *s)
		}
	}
	return out
}
