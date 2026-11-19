package deliberi

import (
	"slices"
	"testing"

	deldb "tangled.org/core/deliberi/db"
	models "tangled.org/core/deliberi/models"
	"tangled.org/core/jetstream"
)

func markPrivate(t *testing.T, i *Ingester) {
	t.Helper()
	if err := deldb.MarkPrivate(i.db, repoDid); err != nil {
		t.Fatalf("mark private: %v", err)
	}
}

func recipients(t *testing.T, i *Ingester) []string {
	t.Helper()
	rows, err := i.db.Query(`select distinct recipient_did from notifications order by 1`)
	if err != nil {
		t.Fatalf("listing recipients: %v", err)
	}
	defer rows.Close()
	var dids []string
	for rows.Next() {
		var did string
		if err := rows.Scan(&did); err != nil {
			t.Fatal(err)
		}
		dids = append(dids, did)
	}
	return dids
}

func wantRecipients(t *testing.T, i *Ingester, want ...string) {
	t.Helper()
	slices.Sort(want)
	if got := recipients(t, i); !slices.Equal(got, want) {
		t.Errorf("recipients = %v, want %v", got, want)
	}
}

func TestPrivateRepoNotifiesOnlyItsMembers(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)
	mustProcess(t, i,
		collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid),
		// subscriptions are public records, so anyone can name a private repo in one
		subscribe("did:plc:sub", "s1", repoSubject(repoDid), false),
		subscribe(otherDid, "s2", recordSubject(ticketUri), false),
		ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""),
		commentFrame("c1", "r3", ticketUri, "", otherDid),
		ticketFrame(jetstream.CommitOperationUpdate, "r4", "closed", collabDid, ""),
	)
	wantRecipients(t, i, ownerDid, collabDid)

	n := models.Notification{AtUri: "at://src", Type: models.NotificationTypeIssueCreated, ActorDid: ownerDid, RepoDid: repoDid, EntityAt: ticketUri, EntityKind: models.EntityKindIssue}
	if err := i.fanOut(i.db, n, nil, []string{"did:plc:stranger"}); err != nil {
		t.Fatal(err)
	}
	wantRecipients(t, i, ownerDid, collabDid)
}

func TestPrivateRepoStaysOutOfPosthogAndBobbin(t *testing.T) {
	var ownerCalls, authorCalls int
	i := newTestIngester(t, fakeBobbin{
		owners:      map[string]string{repoDid: ownerDid},
		ownerCalls:  &ownerCalls,
		authorCalls: &authorCalls,
	})
	client, flushed := fakePosthog(t)
	i.analytics = client
	markPrivate(t, i)
	// no manifest yet, so the owner would come from bobbin
	if _, err := i.db.Exec(`delete from repo_names`); err != nil {
		t.Fatal(err)
	}

	mustProcess(t, i,
		backfill(ticketFrame(jetstream.CommitOperationCreate, "r1", "open", editorDid, "")),
		ticketFrame(jetstream.CommitOperationUpdate, "r2", "closed", collabDid, ""),
		commentFrame("c1", "r3", ticketUri, "", otherDid),
	)

	if ownerCalls != 0 || authorCalls != 0 {
		t.Errorf("bobbin was asked %d owners and %d authors about a private repo", ownerCalls, authorCalls)
	}
	if events := flushed(); len(events) != 0 {
		t.Errorf("posthog got %v about a private repo", events)
	}
}

func TestStarOfAPrivateRepoIsIgnored(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)

	mustProcess(t, i, starFrame(editorDid, repoDid, "star1"))

	wantRecipients(t, i)
}

func TestPublicRepoStillNotifiesSubscribersAndParticipants(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	mustProcess(t, i,
		subscribe("did:plc:sub", "s1", repoSubject(repoDid), false),
		ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""),
		commentFrame("c1", "r3", ticketUri, "", otherDid),
		ticketFrame(jetstream.CommitOperationUpdate, "r4", "closed", collabDid, ""),
	)
	wantRecipients(t, i, ownerDid, editorDid, otherDid, "did:plc:sub")
}
