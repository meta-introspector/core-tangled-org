package deliberi

import (
	"context"
	"io"
	"log/slog"
	"slices"
	"strings"
	"testing"
	"testing/synctest"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/deliberi/config"
	deldb "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/models"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/idresolver"
	"tangled.org/core/jetstream"
)

func TestOnlyMembersGetAPrivateRepoByEmailWithItsContent(t *testing.T) {
	names := identity.NewMockDirectory()
	names.Insert(identity.Identity{DID: syntax.DID(ownerDid), Handle: syntax.Handle("bob.example")})
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)
	sender := &sentMail{}
	d := NewDispatcher(i.db, sender, config.ResendConfig{}, "https://tangled.test",
		idresolver.NewMockResolver(names), slog.New(slog.NewTextHandler(io.Discard, nil)), true)
	for did, address := range map[string]string{ownerDid: "owner@example.com", strangerDid: "stranger@example.com"} {
		if err := deldb.AddEmail(i.db, models.Email{Did: did, Address: address, Verified: true, Primary: true}); err != nil {
			t.Fatal(err)
		}
		prefs := models.DefaultNotificationPreferences(syntax.DID(did))
		prefs.EmailNotifications = true
		if err := deldb.UpsertNotificationPreferences(i.db, prefs); err != nil {
			t.Fatal(err)
		}
	}

	body := `"body":{"$type":"org.tangled.markup.markdown","text":"steps to reproduce the crash"},`
	mustProcess(t, i,
		subscribe(strangerDid, "s1", repoSubject(repoDid), false),
		ticketFrame(jetstream.CommitOperationCreate, "r1", "open", collabDid, body),
	)
	if _, err := i.db.Exec(`update notifications set created = ?`, time.Now().Add(-time.Hour).UTC().Format(time.RFC3339)); err != nil {
		t.Fatal(err)
	}
	d.dispatch(context.Background())

	if len(sender.sent) != 1 {
		t.Fatalf("sent %d emails, want 1: %+v", len(sender.sent), sender.sent)
	}
	mail := sender.sent[0]
	if mail.To != "owner@example.com" {
		t.Errorf("sent to %q, want the owner", mail.To)
	}
	if !strings.Contains(mail.Subject, "bob.example/my-repo") || !strings.Contains(mail.Subject, "the ticket") || !strings.Contains(mail.Text, "steps to reproduce the crash") {
		t.Errorf("the email lacks the repo, the title or the body: %q\n%s", mail.Subject, mail.Text)
	}
}

func TestMentionsInAPrivateRepoAreCountedAfterTheMemberFilter(t *testing.T) {
	names := identity.NewMockDirectory()
	handles := map[string]string{ownerDid: "bob.example", collabDid: "carol.example"}
	var text []string
	// 9 mentions exceeds maxMentions (8) unless non-members are dropped first
	for n := range 7 {
		did, handle := "did:plc:s"+string(rune('a'+n)), "s"+string(rune('a'+n))+".example"
		handles[did] = handle
		text = append(text, "@"+handle)
	}
	for did, handle := range handles {
		names.Insert(identity.Identity{DID: syntax.DID(did), Handle: syntax.Handle(handle)})
	}
	i := newTestIngester(t, fakeBobbin{})
	i.idResolver = idresolver.NewMockResolver(names)
	markPrivate(t, i)
	mustProcess(t, i, collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid))

	body := `"body":{"$type":"org.tangled.markup.markdown","text":"` + strings.Join(text, " ") + ` @carol.example @bob.example"},`
	mustProcess(t, i, ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, body))

	if n := onlyFor(t, i, collabDid); n.Type != models.NotificationTypeUserMentioned {
		t.Errorf("the collaborator got %q among nine mentions of whom two are members, want a mention", n.Type)
	}
	wantRecipients(t, i, ownerDid, collabDid)
}

func TestPrivateDigestWaitsForClaimAndCurrentMembership(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		ctx := context.Background()
		i := newTestIngester(t, fakeBobbin{})
		names := identity.NewMockDirectory()
		for _, did := range []string{ownerDid, collabDid} {
			addr := strings.TrimPrefix(did, "did:plc:") + "@example.test"
			if err := deldb.AddEmail(i.db, models.Email{Did: did, Address: addr, Verified: true, Primary: true}); err != nil {
				t.Fatal(err)
			}
			prefs := models.DefaultNotificationPreferences(syntax.DID(did))
			prefs.EmailNotifications = true
			if err := deldb.UpsertNotificationPreferences(i.db, prefs); err != nil {
				t.Fatal(err)
			}
		}
		markPrivate(t, i)
		mustProcess(t, i, collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid))
		if err := i.applyPrivate(ctx, deliveryOpen(repoDid, "1", "private-fixture"), nil); err != nil {
			t.Fatal(err)
		}
		const public = "did:plc:public"
		if err := deldb.PutRepoName(i.db, public, ownerDid, "public-repo"); err != nil {
			t.Fatal(err)
		}
		mustProcess(t, i, deliveryOpen(public, "1", "public-fixture"))

		s := newPrivateSync(i, nil, nil)
		s.handle(delxrpc.SpaceNotice{Kind: delxrpc.SpaceLapsed, Spaces: []syntax.DID{repoDid}})
		if owner, collab := countFor(t, i, ownerDid), countFor(t, i, collabDid); owner != 2 || collab != 1 {
			t.Fatalf("lapse changed stored notice counts: owner %d, collaborator %d", owner, collab)
		}

		sender := &sentMail{}
		d := NewDispatcher(i.db, sender, config.ResendConfig{}, "https://tangled.test",
			idresolver.NewMockResolver(names), i.logger, true)
		time.Sleep(time.Minute)
		tick := func(phase string, wantDid, wantBody string) {
			t.Helper()
			dids, err := deldb.GetPendingEmailDigestRecipients(i.db, time.Now().Add(-d.batchWait))
			if err != nil {
				t.Fatal(err)
			}
			d.dispatch(ctx)
			if wantDid == "" {
				if len(dids) != 0 || len(sender.sent) != 0 {
					t.Fatalf("%s: wanted no digest candidates or mail, got %v and %d mail", phase, dids, len(sender.sent))
				}
			} else if len(sender.sent) != 1 || sender.sent[0].To != strings.TrimPrefix(wantDid, "did:plc:")+"@example.test" ||
				!strings.Contains(sender.sent[0].Text, wantBody) || !slices.Equal(dids, []string{wantDid}) {
				t.Fatalf("%s: digest candidates %v, sent %d mail; want only %s's %s", phase, dids, len(sender.sent), wantDid, wantBody)
			}
			sender.sent = nil
		}
		tick("lapsed", ownerDid, "public-fixture")
		if err := deldb.PutRepoName(i.db, repoDid, ownerDid, "my-repo"); err != nil {
			t.Fatal(err)
		}
		tick("listed but not claimed", "", "")
		if err := deldb.SaveClaim(i.db, repoDid, ownerDid, "my-repo"); err != nil {
			t.Fatal(err)
		}
		tick("claimed by owner", ownerDid, "private-fixture")
		if err := d.sendPending(ctx, collabDid, time.Now().Add(-d.batchWait)); err != nil {
			t.Fatal(err)
		}
		if len(sender.sent) != 0 {
			t.Fatalf("pending rows included a former member: sent %d mail", len(sender.sent))
		}
		mustProcess(t, i, collaboratorFrame(jetstream.CommitOperationCreate, "r2", collabDid))
		tick("collaborator returns", collabDid, "private-fixture")
		tick("quiet", "", "")
	})
}
