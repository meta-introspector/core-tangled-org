package spindle

import (
	"context"
	"strings"
	"testing"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
)

func TestPausedOwnersPushFiresNoWebhookUntilReAdded(t *testing.T) {
	h := newHookEnv(t)
	// not started, so nothing else reads the config while the test sets it
	h.s.cfg.Server.Admission = config.AdmissionClosed
	h.s.cfg.Server.Owner = pausedOwner.String()
	pushOf := func(sha string) *org_tangled.EventNotifyEvent_Input_Event {
		event := pushEvent("refs/heads/main", "skip-ci")
		event.EventPush.NewSha = strings.Repeat(sha, 40)
		return event
	}

	if err := db.AddToAllowlist(h.s.db, testOwner); err != nil {
		t.Fatal(err)
	}
	h.notify(t, pushOf("3"))
	h.expectPush(t)

	if err := db.RemoveFromAllowlist(h.s.db, testOwner); err != nil {
		t.Fatal(err)
	}
	if pipeline := h.notify(t, pushOf("4")); pipeline != "" {
		t.Fatalf("a paused owner's push made pipeline %q", pipeline)
	}
	h.expectNoPush(t, "a paused owner's push fired a webhook")

	if err := db.AddToAllowlist(h.s.db, testOwner); err != nil {
		t.Fatal(err)
	}
	h.notify(t, pushOf("5"))
	h.expectPush(t)
}

func newClosedPullEnv(t *testing.T, enroll func(*db.DB) error) *pullEnv {
	t.Helper()
	w := newWorld(t)
	w.admission = config.AdmissionClosed
	w.owner = pausedOwner
	n := w.boot()
	if err := enroll(n.s.db); err != nil {
		t.Fatal(err)
	}
	// boot tracks the allowed owners, so the test does too
	n.s.backfill.Track(testOwner)
	w.seed(n, testBob)
	e := &pullEnv{world: w, n: n, sink: newSink(t)}
	w.subscribe(n, e.sink, pullEvents...)
	return e
}

func TestPausedOwnersPullEventsFireNoWebhookUntilReAdded(t *testing.T) {
	e := newClosedPullEnv(t, listOwner)
	e.ticket("open", testBob, opCreate)
	e.patch(patchOne, patchSha1, testBob)
	e.sink.expect(t, 1)

	if err := db.RemoveFromAllowlist(e.n.s.db, testOwner); err != nil {
		t.Fatal(err)
	}
	e.ticket("closed", testCarol, "update")
	e.sink.expect(t, 1)

	if err := db.AddToAllowlist(e.n.s.db, testOwner); err != nil {
		t.Fatal(err)
	}
	e.ticket("open", testBob, "update")
	e.sink.expect(t, 2)
}

func TestPausedOwnersRenameFiresNoWebhookUntilReAdded(t *testing.T) {
	h := newHookEnv(t)
	// not started, so nothing else reads the config while the test sets it
	h.s.cfg.Server.Admission = config.AdmissionClosed
	h.s.cfg.Server.Owner = pausedOwner.String()
	hooks, err := h.s.db.GetWebhooksForRepo(testRepoDid)
	if err != nil || len(hooks) != 1 {
		t.Fatalf("hooks = %+v, %v, want the fixture's one", hooks, err)
	}
	hook := hooks[0]
	hook.Events = append(hook.Events, string(models.WebhookEventRepoRenamed))
	if err := h.s.db.UpdateWebhook(&hook); err != nil {
		t.Fatal(err)
	}
	repo, err := h.s.db.GetRepoByDid(testRepoDid)
	if err != nil {
		t.Fatal(err)
	}
	rename := func() { h.s.wh.FireRename(context.Background(), testBob, repo, "old", "new") }

	if err := db.AddToAllowlist(h.s.db, testOwner); err != nil {
		t.Fatal(err)
	}
	rename()
	h.expectPush(t)

	if err := db.RemoveFromAllowlist(h.s.db, testOwner); err != nil {
		t.Fatal(err)
	}
	rename()
	h.expectNoPush(t, "a paused owner's rename fired a webhook")

	if err := db.AddToAllowlist(h.s.db, testOwner); err != nil {
		t.Fatal(err)
	}
	rename()
	h.expectPush(t)
}
