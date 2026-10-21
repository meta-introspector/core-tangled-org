package spindle

import (
	"context"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
)

func ticketRecord(state string) map[string]any {
	return map[string]any{
		"$type":        org_tangled.TrackTicketNSID,
		"state":        state,
		"title":        map[string]any{"$type": "org.tangled.markup.markdown#inline", "text": "fix the thing"},
		"createdAt":    "2026-02-01T00:00:00Z",
		"targetBranch": "main",
	}
}

func TestEveryStateChangeBetweenTwoSyncsFiresInOrder(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	repo := env.ensure(t)
	const rkey = "3kticket00001"
	put := func(state string, editor syntax.DID) {
		env.knot.putVersion(testRepoDid, org_tangled.TrackTicketNSID, rkey, editor, ticketRecord(state))
	}
	sync := func() {
		t.Helper()
		if _, _, err := env.s.syncPullTicket(context.Background(), env.k, repo, rkey); err != nil {
			t.Fatal(err)
		}
	}
	events := func() []string {
		t.Helper()
		due, err := env.s.db.DuePullEvents(testRepoDid, time.Now())
		if err != nil {
			t.Fatal(err)
		}
		var out []string
		for _, ev := range due {
			out = append(out, string(ev.Event)+" by "+ev.Sender.String())
		}
		return out
	}

	put("open", testBob)
	sync()

	// closed and reopened while the repo's job was stuck, so the newest state is the one spindle already has
	put("closed", testCarol)
	put("open", testBob)
	sync()

	want := []string{
		string(models.WebhookEventPullRequestClosed) + " by " + testCarol.String(),
		string(models.WebhookEventPullRequestReopened) + " by " + testBob.String(),
	}
	if got := events(); len(got) != 2 || got[0] != want[0] || got[1] != want[1] {
		t.Fatalf("pull events = %v, want %v", got, want)
	}

	sync()
	if got := events(); len(got) != 2 {
		t.Fatalf("a sync with nothing new left events %v, want the same two", got)
	}
}

func TestAFailedVersionListDoesNotSkipTheStatesInBetween(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	repo := env.ensure(t)
	const rkey = "3kticket00002"
	put := func(state string, editor syntax.DID) {
		env.knot.putVersion(testRepoDid, org_tangled.TrackTicketNSID, rkey, editor, ticketRecord(state))
	}
	sync := func() error {
		_, _, err := env.s.syncPullTicket(context.Background(), env.k, repo, rkey)
		return err
	}
	put("open", testBob)
	if err := sync(); err != nil {
		t.Fatal(err)
	}

	put("closed", testCarol)
	put("open", testBob)
	env.knot.failVersions = true
	if err := sync(); err == nil {
		t.Fatal("a sync whose version list failed reported success, so its mark would be dropped")
	}

	env.knot.failVersions = false
	if err := sync(); err != nil {
		t.Fatal(err)
	}
	due, err := env.s.db.DuePullEvents(testRepoDid, time.Now())
	if err != nil || len(due) != 2 {
		t.Fatalf("pull events = %d, %v, want the closed and the reopened that the failed sync must not skip", len(due), err)
	}
}
