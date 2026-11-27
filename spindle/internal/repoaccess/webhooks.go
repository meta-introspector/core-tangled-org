package repoaccess

import (
	"context"
	"errors"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
)

var (
	ErrWebhookNotFound  = errors.New("webhook not found")
	ErrDeliveryNotFound = errors.New("delivery not found")
)

type WebhookUpdate struct {
	URL, Secret *string
	Active      *bool
	Events      []string
}

func (a *Access) CreateWebhook(ctx context.Context, g SettingsGrant, url, secret string, active bool, events []string) (int64, bool, error) {
	s := g.scope
	if !s.valid(a, org_tangled.WebhookCreateWebhookNSID) {
		return 0, false, ErrRefused
	}
	limit := func(did string, fallback int64) int64 {
		if a.ops.Quota != nil {
			if limit, err := a.ops.Quota.GetLimit(ctx, did, quota.ResourceWebhooks); err == nil && limit != nil {
				return limit.Limit
			}
		}
		return fallback
	}
	hook := &models.Webhook{RepoDid: s.repo.RepoDid, Url: url, Secret: secret, Active: active, Events: events}
	created, err := a.db.AddWebhook(ctx, hook, limit(s.repo.RepoDid.String(), a.ops.RepoWebhookLimit), limit(s.repo.Owner.String(), a.ops.OwnerWebhookLimit))
	return hook.Id, created, err
}

func (a *Access) webhook(s scope, id int64) (*models.Webhook, error) {
	hook, err := a.db.GetWebhook(id)
	if err != nil || hook.RepoDid != s.repo.RepoDid {
		return nil, ErrWebhookNotFound
	}
	return hook, nil
}

func (a *Access) UpdateWebhook(g SettingsGrant, id int64, update WebhookUpdate) error {
	if !g.scope.valid(a, org_tangled.WebhookUpdateWebhookNSID) {
		return ErrRefused
	}
	hook, err := a.webhook(g.scope, id)
	if err != nil {
		return err
	}
	if update.URL != nil {
		hook.Url = *update.URL
	}
	if update.Secret != nil {
		hook.Secret = *update.Secret
	}
	if update.Active != nil {
		hook.Active = *update.Active
	}
	if len(update.Events) > 0 {
		hook.Events = update.Events
	}
	return a.db.UpdateWebhook(hook)
}

func (a *Access) DeleteWebhook(g SettingsGrant, id int64) error {
	if !g.scope.valid(a, org_tangled.WebhookDeleteWebhookNSID) {
		return ErrRefused
	}
	hook, err := a.webhook(g.scope, id)
	if err != nil {
		return err
	}
	return a.db.DeleteWebhook(hook.Id)
}

func (a *Access) ListWebhooks(g SettingsGrant) ([]models.Webhook, error) {
	if !g.scope.valid(a, org_tangled.WebhookListWebhooksNSID) {
		return nil, ErrRefused
	}
	hooks, err := a.db.GetWebhooksForRepo(g.scope.repo.RepoDid)
	for i := range hooks {
		hooks[i].Secret = ""
	}
	return hooks, err
}

func (a *Access) webhookHistory(ctx context.Context, s scope) (private, legacyPublic bool) {
	wasPrivate, err := a.db.WasPrivate(ctx, s.repo.RepoDid)
	return s.private || (err == nil && wasPrivate && a.liveKnownHistoryMember(ctx, s.repo.RepoDid, s.actor, s.repo.Owner, true)), err == nil && !wasPrivate
}

func (a *Access) WebhookDeliveries(g SettingsGrant, ids []int64, limit int) ([]models.WebhookDelivery, error) {
	if !g.scope.valid(a, org_tangled.WebhookListWebhookDeliveriesNSID) {
		return nil, ErrRefused
	}
	private, legacyPublic := a.webhookHistory(context.Background(), g.scope)
	return a.db.GetScopedWebhookDeliveries(g.scope.repo.RepoDid, ids, limit, private, legacyPublic)
}

func (a *Access) RetryDelivery(ctx context.Context, g SettingsGrant, hookID int64, deliveryID string) error {
	s := g.scope
	if !s.valid(a, org_tangled.WebhookRetryWebhookDeliveryNSID) || a.ops.Redeliver == nil {
		return ErrRefused
	}
	hook, err := a.webhook(s, hookID)
	if err != nil {
		return err
	}
	delivery, err := a.db.GetWebhookDelivery(deliveryID)
	if err != nil || delivery.WebhookId != hook.Id {
		return ErrDeliveryNotFound
	}
	private, legacyPublic := a.webhookHistory(ctx, s)
	restricted := delivery.PrivateCapture != nil && *delivery.PrivateCapture || delivery.PrivateCapture == nil && !legacyPublic
	if restricted && !private {
		return ErrDeliveryNotFound
	}
	check := func(ctx context.Context) error {
		current, err := a.authority(ctx, s.repo.RepoDid, s.actor, true)
		if err != nil || !sameAuthority(s, current) {
			return ErrRefused
		}
		if restricted && !current.private && !a.liveKnownHistoryMember(ctx, current.repo.RepoDid, current.actor, current.repo.Owner, true) {
			return ErrRefused
		}
		return nil
	}
	return a.ops.Redeliver(context.WithoutCancel(ctx), *hook, *delivery, check)
}
