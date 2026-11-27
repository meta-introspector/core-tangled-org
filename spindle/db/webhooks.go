package db

import (
	"context"
	"database/sql"
	"fmt"
	"strings"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/models"
)

const webhookColumns = `id, repo_did, url, secret, active, events, created_at, updated_at`

func scanWebhook(row interface{ Scan(...any) error }) (*models.Webhook, error) {
	var wh models.Webhook
	var repoDid, createdAt, updatedAt, eventsStr string
	var secret sql.NullString
	var active int

	if err := row.Scan(
		&wh.Id,
		&repoDid,
		&wh.Url,
		&secret,
		&active,
		&eventsStr,
		&createdAt,
		&updatedAt,
	); err != nil {
		return nil, err
	}

	wh.RepoDid = syntax.DID(repoDid)
	if secret.Valid {
		wh.Secret = secret.String
	}
	wh.Active = active == 1
	if eventsStr != "" {
		wh.Events = strings.Split(eventsStr, ",")
	}
	if t, err := time.Parse(time.RFC3339, createdAt); err == nil {
		wh.CreatedAt = t
	}
	if t, err := time.Parse(time.RFC3339, updatedAt); err == nil {
		wh.UpdatedAt = t
	}
	return &wh, nil
}

// GetWebhooksForRepo returns all webhooks configured for a repository, newest first.
func (d *DB) GetWebhooksForRepo(repoDid syntax.DID) ([]models.Webhook, error) {
	rows, err := d.Query(
		`select `+webhookColumns+` from webhooks where repo_did = ? and deleted = 0 order by created_at desc`,
		repoDid.String(),
	)
	if err != nil {
		return nil, fmt.Errorf("failed to query webhooks: %w", err)
	}
	defer rows.Close()

	var webhooks []models.Webhook
	for rows.Next() {
		wh, err := scanWebhook(rows)
		if err != nil {
			return nil, fmt.Errorf("failed to scan webhook: %w", err)
		}
		webhooks = append(webhooks, *wh)
	}
	return webhooks, rows.Err()
}

// GetActiveWebhooksForRepo returns only active webhooks for a repository.
func (d *DB) GetActiveWebhooksForRepo(repoDid syntax.DID) ([]models.Webhook, error) {
	rows, err := d.Query(
		`select `+webhookColumns+` from webhooks where repo_did = ? and deleted = 0 and active = 1 order by created_at desc`,
		repoDid.String(),
	)
	if err != nil {
		return nil, fmt.Errorf("failed to query active webhooks: %w", err)
	}
	defer rows.Close()

	var webhooks []models.Webhook
	for rows.Next() {
		wh, err := scanWebhook(rows)
		if err != nil {
			return nil, fmt.Errorf("failed to scan webhook: %w", err)
		}
		webhooks = append(webhooks, *wh)
	}
	return webhooks, rows.Err()
}

// GetWebhook returns a single webhook by ID.
func (d *DB) GetWebhook(id int64) (*models.Webhook, error) {
	return scanWebhook(d.QueryRow(
		`select `+webhookColumns+` from webhooks where id = ? and deleted = 0`, id,
	))
}

// AddWebhook creates a new webhook, setting webhook.Id on success.
func (d *DB) AddWebhook(ctx context.Context, webhook *models.Webhook, repoLimit, ownerLimit int64) (bool, error) {
	tx, err := d.BeginTx(ctx, nil)
	if err != nil {
		return false, err
	}
	defer tx.Rollback()

	var owner string
	if err := tx.QueryRowContext(ctx,
		`select owner from repos where repo_did = ?`, webhook.RepoDid.String(),
	).Scan(&owner); err != nil {
		return false, fmt.Errorf("failed to look up repo owner: %w", err)
	}

	atLimit := func(query string, limit int64, args ...any) (bool, error) {
		if limit <= 0 {
			return false, nil
		}
		var n int64
		if err := tx.QueryRowContext(ctx, query, args...).Scan(&n); err != nil {
			return false, fmt.Errorf("failed to count webhooks: %w", err)
		}
		return n >= limit, nil
	}

	repoAtLimit, err := atLimit(
		`select count(*) from webhooks where repo_did = ? and deleted = 0`, repoLimit, webhook.RepoDid.String(),
	)
	if err != nil || repoAtLimit {
		return false, err
	}
	ownerAtLimit, err := atLimit(
		`select count(*) from webhooks w join repos r on r.repo_did = w.repo_did where r.owner = ? and w.deleted = 0`,
		ownerLimit, owner,
	)
	if err != nil || ownerAtLimit {
		return false, err
	}

	active := 0
	if webhook.Active {
		active = 1
	}
	result, err := tx.ExecContext(ctx,
		`insert into webhooks (repo_did, url, secret, active, events)
		 values (?, ?, ?, ?, ?)`,
		webhook.RepoDid.String(), webhook.Url, webhook.Secret, active, strings.Join(webhook.Events, ","),
	)
	if err != nil {
		return false, fmt.Errorf("failed to insert webhook: %w", err)
	}
	id, err := result.LastInsertId()
	if err != nil {
		return false, fmt.Errorf("failed to get webhook id: %w", err)
	}
	webhook.Id = id
	return true, tx.Commit()
}

// UpdateWebhook updates an existing webhook's mutable fields.
func (d *DB) UpdateWebhook(webhook *models.Webhook) error {
	eventsStr := strings.Join(webhook.Events, ",")
	active := 0
	if webhook.Active {
		active = 1
	}

	_, err := d.Exec(
		`update webhooks
		 set url = :url, secret = :secret, active = :active, events = :events,
		     updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
		 where id = :id and deleted = 0`,
		sql.Named("url", webhook.Url), sql.Named("secret", webhook.Secret), sql.Named("active", active),
		sql.Named("events", eventsStr), sql.Named("id", webhook.Id),
	)
	if err != nil {
		return fmt.Errorf("failed to update webhook: %w", err)
	}
	return nil
}

func (d *DB) DeleteWebhook(id int64) error {
	tx, err := d.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()

	// keep the id and repo for still-queued drops, not the old configuration or history
	result, err := tx.Exec(`update webhooks set deleted = 1, active = 0, url = '', secret = null, events = '' where id = ? and deleted = 0`, id)
	if err != nil {
		return fmt.Errorf("failed to delete webhook: %w", err)
	}
	changed, err := result.RowsAffected()
	if err != nil || changed == 0 {
		return err
	}
	if _, err := tx.Exec(`delete from webhook_deliveries where webhook_id = ?`, id); err != nil {
		return fmt.Errorf("failed to delete webhook deliveries: %w", err)
	}
	return tx.Commit()
}

// AddWebhookDelivery records a webhook delivery attempt, setting delivery.Id.
func (d *DB) AddWebhookDelivery(delivery *models.WebhookDelivery) error {
	return d.addWebhookDelivery(delivery, false)
}

func (d *DB) AddDroppedWebhookDelivery(delivery *models.WebhookDelivery) error {
	return d.addWebhookDelivery(delivery, true)
}

func (d *DB) addWebhookDelivery(delivery *models.WebhookDelivery, dropped bool) error {
	success := 0
	if delivery.Success {
		success = 1
	}

	result, err := d.Exec(
		`insert into webhook_deliveries (
			webhook_id, event, delivery_id, url, request_body, response_code, response_body, success, private_capture
		 ) select id, :event, :delivery_id, :url, case when deleted = 0 then :request_body end,
		          :response_code, :response_body, :success, :private_capture
		   from webhooks where id = :webhook_id and (deleted = 0 or :dropped)`,
		sql.Named("webhook_id", delivery.WebhookId),
		sql.Named("event", delivery.Event),
		sql.Named("delivery_id", delivery.DeliveryId),
		sql.Named("url", delivery.Url),
		sql.Named("request_body", delivery.RequestBody),
		sql.Named("response_code", delivery.ResponseCode),
		sql.Named("response_body", delivery.ResponseBody),
		sql.Named("success", success),
		sql.Named("private_capture", delivery.PrivateCapture),
		sql.Named("dropped", dropped),
	)
	if err != nil {
		return fmt.Errorf("failed to insert webhook delivery: %w", err)
	}
	n, err := result.RowsAffected()
	if err != nil || n == 0 {
		return err
	}
	id, err := result.LastInsertId()
	if err != nil {
		return fmt.Errorf("failed to get delivery id: %w", err)
	}
	delivery.Id = id
	return nil
}

const deliveryColumns = `id, webhook_id, event, delivery_id, url, request_body, response_code, response_body, success, created_at, private_capture`

func scanDelivery(row interface{ Scan(...any) error }) (*models.WebhookDelivery, error) {
	var dv models.WebhookDelivery
	var createdAt string
	var success int
	var responseCode sql.NullInt64
	var requestBody, responseBody sql.NullString

	if err := row.Scan(
		&dv.Id,
		&dv.WebhookId,
		&dv.Event,
		&dv.DeliveryId,
		&dv.Url,
		&requestBody,
		&responseCode,
		&responseBody,
		&success,
		&createdAt,
		&dv.PrivateCapture,
	); err != nil {
		return nil, err
	}

	dv.Success = success == 1
	if requestBody.Valid {
		dv.RequestBody = requestBody.String
	}
	if responseCode.Valid {
		dv.ResponseCode = int(responseCode.Int64)
	}
	if responseBody.Valid {
		dv.ResponseBody = responseBody.String
	}
	if t, err := time.Parse(time.RFC3339, createdAt); err == nil {
		dv.CreatedAt = t
	}
	return &dv, nil
}

func (d *DB) GetWebhookDeliveriesForWebhooks(repoDid syntax.DID, webhookIds []int64, perWebhook int) ([]models.WebhookDelivery, error) {
	return d.GetScopedWebhookDeliveries(repoDid, webhookIds, perWebhook, true, true)
}

func (d *DB) GetScopedWebhookDeliveries(repoDid syntax.DID, webhookIds []int64, perWebhook int, private, legacyPublic bool) ([]models.WebhookDelivery, error) {
	if len(webhookIds) == 0 {
		return nil, nil
	}
	if perWebhook <= 0 {
		perWebhook = 20
	}
	placeholders := strings.TrimSuffix(strings.Repeat("?,", len(webhookIds)), ",")
	args := make([]any, 0, len(webhookIds)+2)
	args = append(args, repoDid.String())
	for _, id := range webhookIds {
		args = append(args, id)
	}
	args = append(args, private, legacyPublic, perWebhook)

	rows, err := d.Query(
		`select `+deliveryColumns+` from (
		   select d.id, d.webhook_id, d.event, d.delivery_id, d.url, d.request_body,
		          d.response_code, d.response_body, d.success, d.created_at, d.private_capture,
		          row_number() over (partition by d.webhook_id order by d.id desc) as rn
		   from webhook_deliveries d
		   join webhooks w on w.id = d.webhook_id
		   where w.repo_did = ? and w.id in (`+placeholders+`)
		     and (? or d.private_capture = 0 or (d.private_capture is null and ?))
		 ) where rn <= ?
		 order by webhook_id, id desc`,
		args...,
	)
	if err != nil {
		return nil, fmt.Errorf("failed to query webhook deliveries: %w", err)
	}
	defer rows.Close()

	var deliveries []models.WebhookDelivery
	for rows.Next() {
		dv, err := scanDelivery(rows)
		if err != nil {
			return nil, fmt.Errorf("failed to scan webhook delivery: %w", err)
		}
		deliveries = append(deliveries, *dv)
	}
	return deliveries, rows.Err()
}

// GetWebhookDelivery returns a single delivery by its delivery_id (a uuid).
func (d *DB) GetWebhookDelivery(deliveryId string) (*models.WebhookDelivery, error) {
	return scanDelivery(d.QueryRow(
		`select `+deliveryColumns+` from webhook_deliveries where delivery_id = ?`, deliveryId,
	))
}

func (d *DB) DeleteWebhooksByRepo(repoDid syntax.DID) error {
	if _, err := d.Exec(`delete from webhooks where repo_did = ?`, repoDid.String()); err != nil {
		return fmt.Errorf("failed to delete webhooks: %w", err)
	}
	return nil
}

func (d *DB) PruneWebhookDeliveries(webhookId int64, keep int) error {
	_, err := d.Exec(
		`delete from webhook_deliveries
		 where webhook_id = ?
		   and id not in (
		     select id from webhook_deliveries
		     where webhook_id = ?
		     order by id desc
		     limit ?
		   )`,
		webhookId, webhookId, keep,
	)
	if err != nil {
		return fmt.Errorf("failed to prune webhook deliveries: %w", err)
	}
	return nil
}
