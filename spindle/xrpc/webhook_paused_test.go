package xrpc

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strconv"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/webhook"
)

func TestRetryingADeliveryOfAPausedOwnerSendsNothing(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	f.x.Webhooks = webhook.New(f.d, true, webhook.WithGate(func(repo syntax.DID) (bool, error) {
		gate, err := f.d.Gate(&f.x.Config.Server, repo)
		return gate.Paused, err
	}))
	t.Cleanup(func() { f.x.Webhooks.Close(context.Background()) })

	var posts atomic.Int64
	receiver := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		io.Copy(io.Discard, r.Body)
		posts.Add(1)
	}))
	t.Cleanup(receiver.Close)

	hook := &models.Webhook{RepoDid: f.repoDid, Url: receiver.URL, Active: true, Events: []string{"push"}}
	if created, err := f.d.AddWebhook(context.Background(), hook, 0, 0); err != nil || !created {
		t.Fatalf("add webhook: created=%v err=%v", created, err)
	}
	delivery := &models.WebhookDelivery{WebhookId: hook.Id, Event: "push", DeliveryId: "first", Url: receiver.URL, RequestBody: "{}"}
	if err := f.d.AddWebhookDelivery(delivery); err != nil {
		t.Fatal(err)
	}
	body, err := json.Marshal(org_tangled.WebhookRetryWebhookDelivery_Input{Repo: f.repoDid.String(), Webhook: strconv.FormatInt(hook.Id, 10), Delivery: "first"})
	if err != nil {
		t.Fatal(err)
	}
	retry := func() *httptest.ResponseRecorder {
		return f.call(f.x.WebhookRetryDelivery, http.MethodPost, "/"+org_tangled.WebhookRetryWebhookDeliveryNSID, f.ownerDid, body)
	}

	if err := db.AddToAllowlist(f.d, f.ownerDid); err != nil {
		t.Fatal(err)
	}
	if w := retry(); w.Code != http.StatusOK {
		t.Fatalf("retry for an admitted owner = %d: %s", w.Code, w.Body.String())
	}
	deadline := time.Now().Add(5 * time.Second)
	for posts.Load() == 0 && time.Now().Before(deadline) {
		time.Sleep(10 * time.Millisecond)
	}
	if posts.Load() != 1 {
		t.Fatalf("%d deliveries for an admitted owner's retry, want 1", posts.Load())
	}

	if err := db.RemoveFromAllowlist(f.d, f.ownerDid); err != nil {
		t.Fatal(err)
	}
	if w := retry(); w.Code != http.StatusForbidden {
		t.Fatalf("retry for a paused owner = %d, want 403: %s", w.Code, w.Body.String())
	}
	time.Sleep(300 * time.Millisecond)
	if posts.Load() != 1 {
		t.Fatalf("%d deliveries after a paused owner's retry, want still 1", posts.Load())
	}
}
