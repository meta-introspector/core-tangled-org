package deliberi

import (
	"context"
	"io"
	"log/slog"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/deliberi/config"
	deldb "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/models"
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
