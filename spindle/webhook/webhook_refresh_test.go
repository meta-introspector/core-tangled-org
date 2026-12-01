package webhook

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"

	"tangled.org/core/spindle/models"
)

func TestQueuedWebhookUsesLiveConfig(t *testing.T) {
	for _, tc := range []struct {
		change string
		drop   string
	}{
		{change: "unchanged"},
		{change: "no-op update"},
		{change: "deleted", drop: "deleted"},
		{change: "disabled", drop: "disabled"},
		{change: "url", drop: "url changed"},
		{change: "secret"},
		{change: "add event"},
		{change: "remove event", drop: "no longer subscribed"},
		{change: "disable and reenable"},
	} {
		t.Run(tc.change, func(t *testing.T) {
			var calls atomic.Int32
			arrived, release := make(chan struct{}), make(chan struct{})
			receiver := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if calls.Add(1) == 1 {
					close(arrived)
					<-release
				}
			}))
			t.Cleanup(receiver.Close)
			database := newTestDB(t)
			repo, hook := addPushHook(t, database, "repo", receiver.URL)
			s := New(database, true)
			s.limits.workers = 1
			t.Cleanup(func() { s.Close(context.Background()) })
			releaseSend := sync.OnceFunc(func() { close(release) })
			t.Cleanup(releaseSend)

			s.FirePush(t.Context(), repo, "", "refs/heads/main", "a", "b")
			<-arrived
			s.FirePush(t.Context(), repo, "", "refs/heads/main", "b", "c")
			switch tc.change {
			case "deleted":
				if err := database.DeleteWebhook(hook.Id); err != nil {
					t.Fatal(err)
				}
			case "disabled":
				hook.Active = false
			case "url":
				hook.Url += "/new"
			case "secret":
				hook.Secret = "new"
			case "add event":
				hook.Events = append(hook.Events, "repository:renamed")
			case "remove event":
				hook.Events = []string{"repository:renamed"}
			case "disable and reenable":
				hook.Active = false
				if err := database.UpdateWebhook(hook); err != nil {
					t.Fatal(err)
				}
				hook.Active = true
			}
			if tc.change != "unchanged" && tc.change != "deleted" {
				if err := database.UpdateWebhook(hook); err != nil {
					t.Fatal(err)
				}
			}
			releaseSend()
			s.Close(context.Background())
			want := int32(2)
			if tc.drop != "" {
				want = 1
			}
			if got := calls.Load(); got != want {
				t.Errorf("receiver got %d requests, want %d", got, want)
			}
			deliveries, err := database.GetWebhookDeliveriesForWebhooks(repo.RepoDid, []int64{hook.Id}, 10)
			if err != nil || len(deliveries) == 0 {
				t.Fatalf("deliveries = %+v, err = %v", deliveries, err)
			}
			last := deliveries[0]
			if tc.change == "deleted" {
				if len(deliveries) != 1 || last.RequestBody != "" || last.Event != "push" {
					t.Fatalf("deleted hook deliveries = %+v, want only the drop, without its payload", deliveries)
				}
			} else {
				var payload models.WebhookPayload
				if err := json.Unmarshal([]byte(last.RequestBody), &payload); err != nil || payload.After != "c" {
					t.Fatalf("last delivery payload = %q, err = %v; want the queued push", last.RequestBody, err)
				}
			}
			if last.Url != receiver.URL || last.Success != (tc.drop == "") || !strings.Contains(strings.ToLower(last.ResponseBody), tc.drop) {
				t.Errorf("last delivery = %+v, want original url and drop reason %q", last, tc.drop)
			}
		})
	}
}

func TestWebhookRetryUsesCurrentSecret(t *testing.T) {
	database := newTestDB(t)
	var calls atomic.Int32
	arrived, release := make(chan struct{}), make(chan struct{})
	type received struct{ body, signature string }
	receivedRetries := make(chan received, 2)
	receiver := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if calls.Add(1) > 1 {
			body, err := io.ReadAll(r.Body)
			if err != nil {
				t.Error(err)
			}
			receivedRetries <- received{string(body), r.Header.Get("X-Tangled-Signature-256")}
			return
		}
		close(arrived)
		<-release
		w.WriteHeader(http.StatusServiceUnavailable)
	}))
	defer receiver.Close()
	repo, hook := addPushHook(t, database, "repo", receiver.URL)
	s := New(database, true)
	s.FirePush(t.Context(), repo, "", "refs/heads/main", "a", "b")
	<-arrived
	hook.Secret = "new"
	err := database.UpdateWebhook(hook)
	close(release)
	s.Close(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if got := calls.Load(); got != 2 {
		t.Fatalf("receiver got %d requests after the signing secret changed, want 2", got)
	}

	deliveries, err := database.GetWebhookDeliveriesForWebhooks(repo.RepoDid, []int64{hook.Id}, 10)
	if err != nil || len(deliveries) != 1 || !deliveries[0].Success {
		t.Fatalf("deliveries = %+v, err = %v; want one successful delivery", deliveries, err)
	}
	got := <-receivedRetries
	if want := deliveries[0].RequestBody; got.body != want {
		t.Errorf("retry body = %q, want %q", got.body, want)
	}
	if want := "sha256=" + s.computeSignature([]byte(got.body), "new"); got.signature != want {
		t.Errorf("retry signature = %q, want %q", got.signature, want)
	}
}

func TestRedeliverRefusesStaleHook(t *testing.T) {
	for _, change := range []string{"disabled", "deleted"} {
		t.Run(change, func(t *testing.T) {
			database := newTestDB(t)
			_, hook := addPushHook(t, database, "repo", "https://hook.test")
			s := New(database, true)
			var calls atomic.Int32
			s.send = func(deliveryJob) { calls.Add(1) }
			if change == "deleted" {
				if err := database.DeleteWebhook(hook.Id); err != nil {
					t.Fatal(err)
				}
			} else {
				disabled := *hook
				disabled.Active = false
				if err := database.UpdateWebhook(&disabled); err != nil {
					t.Fatal(err)
				}
			}
			prev := models.WebhookDelivery{WebhookId: hook.Id, Event: "push", RequestBody: "{}"}
			err := s.Redeliver(t.Context(), *hook, prev)
			s.Close(context.Background())
			if err == nil || calls.Load() != 0 {
				t.Errorf("redeliver %s hook: err = %v, sent = %d; want an error and no sends", change, err, calls.Load())
			}
		})
	}
}
