package db

import (
	"context"
	"path/filepath"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/models"
)

func TestWebhookSmoke(t *testing.T) {
	d, err := Make(context.Background(), filepath.Join(t.TempDir(), "test.db"))
	if err != nil {
		t.Fatalf("make db: %v", err)
	}

	repoDid := syntax.DID("did:plc:repo123")
	if err := d.AddRepo(Repo{
		Knot: "knot.example", Owner: "did:plc:owner", Rkey: "r1",
		RepoDid: repoDid, Name: "myrepo", CreatedAt: "2024-01-01T00:00:00Z",
	}); err != nil {
		t.Fatalf("add repo: %v", err)
	}
	got, err := d.GetRepoByDid(repoDid)
	if err != nil || got.Name != "myrepo" {
		t.Fatalf("get repo: %+v err=%v", got, err)
	}

	wh := &models.Webhook{RepoDid: repoDid, Url: "https://example.com/hook", Active: true, Events: []string{"push", "pull_request:created"}}
	if err := d.AddWebhook(wh); err != nil || wh.Id == 0 {
		t.Fatalf("add webhook: id=%d err=%v", wh.Id, err)
	}
	active, err := d.GetActiveWebhooksForRepo(repoDid)
	if err != nil || len(active) != 1 || !active[0].HasEvent(models.WebhookEventPush) {
		t.Fatalf("active webhooks: %+v err=%v", active, err)
	}

	dv := &models.WebhookDelivery{WebhookId: wh.Id, Event: "push", DeliveryId: "uuid-1", Url: wh.Url, RequestBody: "{}", Success: true, ResponseCode: 200}
	if err := d.AddWebhookDelivery(dv); err != nil {
		t.Fatalf("add delivery: %v", err)
	}
	list, err := d.GetWebhookDeliveries(wh.Id, 10)
	if err != nil || len(list) != 1 {
		t.Fatalf("deliveries: %d err=%v", len(list), err)
	}
	byId, err := d.GetWebhookDelivery("uuid-1")
	if err != nil || !byId.Success || byId.ResponseCode != 200 {
		t.Fatalf("delivery by id: %+v err=%v", byId, err)
	}

	// cascade: deleting the webhook removes its deliveries
	if err := d.DeleteWebhook(wh.Id); err != nil {
		t.Fatalf("delete webhook: %v", err)
	}
	if left, _ := d.GetWebhookDeliveries(wh.Id, 10); len(left) != 0 {
		t.Fatalf("expected deliveries cascade-deleted, got %d", len(left))
	}
}
