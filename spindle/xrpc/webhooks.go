package xrpc

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"strconv"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/hostutil"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/models"
	webhookpkg "tangled.org/core/spindle/webhook"
	xrpcerr "tangled.org/core/xrpc/errors"
)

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

	grant, ok := x.settingsGrant(w, r, input.Repo, org_tangled.WebhookCreateWebhookNSID)
	if !ok {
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

	active := true
	if input.Active != nil {
		active = *input.Active
	}
	secret := ""
	if input.Secret != nil {
		secret = strings.TrimSpace(*input.Secret)
	}

	id, created, err := x.Access.CreateWebhook(r.Context(), grant, url, secret, active, events)
	if writeRepoAccessError(w, err) {
		return
	}
	if err != nil {
		l.ErrorContext(r.Context(), "failed to add webhook", "err", err)
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}
	if !created {
		writeError(w, xrpcerr.WebhookLimitExceededError, http.StatusTooManyRequests)
		return
	}

	writeJson(w, http.StatusOK, org_tangled.WebhookCreateWebhook_Output{Id: strconv.FormatInt(id, 10)})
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

	grant, ok := x.settingsGrant(w, r, input.Repo, org_tangled.WebhookUpdateWebhookNSID)
	if !ok {
		return
	}

	update := repoaccess.WebhookUpdate{Active: input.Active}
	if input.Url != nil {
		url := strings.TrimSpace(*input.Url)
		if url != "" {
			if err := hostutil.ValidateExternalURL(url, x.Config.Server.Dev); err != nil {
				writeError(w, xrpcerr.GenericError(err), http.StatusBadRequest)
				return
			}
			update.URL = &url
		}
	}
	if input.Secret != nil {
		secret := strings.TrimSpace(*input.Secret)
		update.Secret = &secret
	}
	if len(input.Events) > 0 {
		events, xerr, ok := validateWebhookEvents(derefSlice(input.Events))
		if !ok {
			writeError(w, xerr, http.StatusBadRequest)
			return
		}
		update.Events = events
	}

	err = x.Access.UpdateWebhook(grant, webhookId, update)
	if writeWebhookAccessError(w, err) {
		return
	}
	if err != nil {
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

	grant, ok := x.settingsGrant(w, r, input.Repo, org_tangled.WebhookDeleteWebhookNSID)
	if !ok {
		return
	}

	err = x.Access.DeleteWebhook(grant, webhookId)
	if writeWebhookAccessError(w, err) {
		return
	}
	if err != nil {
		l.ErrorContext(r.Context(), "failed to delete webhook", "err", err)
		writeError(w, xrpcerr.GenericError(err), http.StatusInternalServerError)
		return
	}

	w.WriteHeader(http.StatusOK)
}

func (x *Xrpc) WebhookList(w http.ResponseWriter, r *http.Request) {
	l := x.Logger.With("handler", "WebhookList")

	q := r.URL.Query()
	grant, ok := x.settingsGrant(w, r, q.Get("repo"), org_tangled.WebhookListWebhooksNSID)
	if !ok {
		return
	}

	webhooks, err := x.Access.ListWebhooks(grant)
	if writeRepoAccessError(w, err) {
		return
	}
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
	grant, ok := x.settingsGrant(w, r, q.Get("repo"), org_tangled.WebhookListWebhookDeliveriesNSID)
	if !ok {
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

	deliveries, err := x.Access.WebhookDeliveries(grant, ids, webhookDeliveryLimit(q.Get("limit"), 5))
	if writeRepoAccessError(w, err) {
		return
	}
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

	grant, ok := x.settingsGrant(w, r, input.Repo, org_tangled.WebhookRetryWebhookDeliveryNSID)
	if !ok {
		return
	}

	err = x.Access.RetryDelivery(r.Context(), grant, webhookId, input.Delivery)
	if writeWebhookAccessError(w, err) {
		return
	}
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

func writeWebhookAccessError(w http.ResponseWriter, err error) bool {
	switch {
	case errors.Is(err, repoaccess.ErrWebhookNotFound):
		writeError(w, webhookNotFound(), http.StatusNotFound)
	case errors.Is(err, repoaccess.ErrDeliveryNotFound):
		writeError(w, xrpcerr.XrpcError{Tag: "DeliveryNotFound", Message: "delivery not found"}, http.StatusNotFound)
	default:
		return writeRepoAccessError(w, err)
	}
	return true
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
