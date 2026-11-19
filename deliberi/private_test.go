package deliberi

import (
	"context"
	"database/sql"
	"errors"
	"reflect"
	"slices"
	"strings"
	"sync"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/idresolver"

	deldb "tangled.org/core/deliberi/db"
	models "tangled.org/core/deliberi/models"
	"tangled.org/core/jetstream"
)

func markPrivate(t *testing.T, i *Ingester) {
	t.Helper()
	if err := deldb.MarkPrivate(i.db, repoDid); err != nil {
		t.Fatalf("mark private: %v", err)
	}
	if err := deldb.SaveClaim(i.db, repoDid, ownerDid, "my-repo"); err != nil {
		t.Fatalf("claim: %v", err)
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
	// clear repo_names seeded by newTestIngester or repoOwner skips the bobbin check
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

type spyDirectory struct {
	*identity.MockDirectory
	mu    sync.Mutex
	asked []string
}

func (d *spyDirectory) Lookup(ctx context.Context, a syntax.AtIdentifier) (*identity.Identity, error) {
	d.mu.Lock()
	d.asked = append(d.asked, a.String())
	d.mu.Unlock()
	return d.MockDirectory.Lookup(ctx, a)
}

func TestPrivateMentionsOnlyReachMembersAndNeverResolveStrangers(t *testing.T) {
	dir := &spyDirectory{MockDirectory: identity.NewMockDirectory()}
	for did, handle := range map[string]string{ownerDid: "bob.example", collabDid: "carol.example", otherDid: "stranger.example"} {
		dir.Insert(identity.Identity{DID: syntax.DID(did), Handle: syntax.Handle(handle)})
	}
	i := newTestIngester(t, fakeBobbin{})
	i.idResolver = idresolver.NewMockResolver(dir)
	markPrivate(t, i)
	mustProcess(t, i, collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid))

	body := `"body":{"$type":"org.tangled.markup.markdown","text":"cc @Carol.example and @stranger.example"},`
	mustProcess(t, i, ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, body))

	if n := onlyFor(t, i, collabDid); n.Type != models.NotificationTypeUserMentioned {
		t.Errorf("member got %q, want a mention", n.Type)
	}
	wantRecipients(t, i, ownerDid, collabDid)
	if slices.Contains(dir.asked, "stranger.example") {
		t.Errorf("resolver was asked for a stranger's handle: %v", dir.asked)
	}
}

func manifestJSON(owner string) string {
	return `{"$type":"org.tangled.repo.manifest","createdAt":"2026-01-01T00:00:00Z","declaration":{"owner":"` + owner + `","name":"my-repo"}}`
}

func manifestFrame(rev, owner string) *jetstream.Event {
	return frame(repoDid, jetstream.CommitOperationUpdate, repoManifestNSID, "self", rev, manifestJSON(owner))
}

func TestPrivateRepoDropsNoticesOfAMemberWhoLeaves(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)
	mustProcess(t, i,
		collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid),
		ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""),
	)
	wantRecipients(t, i, ownerDid, collabDid)

	mustProcess(t, i, collaboratorFrame(jetstream.CommitOperationDelete, "r3", collabDid))

	wantRecipients(t, i, ownerDid)
}

func TestPrivateRepoDropsNoticesOfAnOwnerWhoIsReplaced(t *testing.T) {
	const newOwner = "did:plc:erin"
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)
	mustProcess(t, i,
		collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid),
		ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""),
	)

	// use applyPrivate because mustProcess treats any manifest as going public
	if err := i.applyPrivate(context.Background(), manifestFrame("r3", newOwner), nil); err != nil {
		t.Fatal(err)
	}
	wantRecipients(t, i, collabDid)

	if err := i.applyPrivate(context.Background(), manifestFrame("r4", newOwner), nil); err != nil {
		t.Fatal(err)
	}
	wantRecipients(t, i, collabDid)
}

func TestPublicRepoKeepsNoticesOfACollaboratorWhoLeaves(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	mustProcess(t, i,
		collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid),
		ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""),
		collaboratorFrame(jetstream.CommitOperationDelete, "r3", collabDid),
	)
	wantRecipients(t, i, ownerDid, collabDid)
}

func tablesNaming(t *testing.T, i *Ingester, did string) []string {
	t.Helper()
	tables, err := i.db.Query(`select name from sqlite_master where type = 'table'`)
	if err != nil {
		t.Fatal(err)
	}
	var names []string
	for tables.Next() {
		var name string
		if err := tables.Scan(&name); err != nil {
			t.Fatal(err)
		}
		names = append(names, name)
	}
	tables.Close()

	var naming []string
	for _, table := range names {
		cols, err := i.db.Query(`select name from pragma_table_info(?)`, table)
		if err != nil {
			t.Fatal(err)
		}
		var any []string
		for cols.Next() {
			var col string
			if err := cols.Scan(&col); err != nil {
				t.Fatal(err)
			}
			any = append(any, `instr(cast("`+col+`" as text), ?1) > 0`)
		}
		cols.Close()
		var found bool
		if err := i.db.QueryRow(`select exists (select 1 from "`+table+`" where `+strings.Join(any, " or ")+`)`, did).Scan(&found); err != nil {
			t.Fatal(err)
		}
		if found {
			naming = append(naming, table)
		}
	}
	slices.Sort(naming)
	return naming
}

func busyPrivateRepo(t *testing.T) *Ingester {
	t.Helper()
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)
	mustProcess(t, i,
		collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid),
		subscribe("did:plc:sub", "s1", repoSubject(repoDid), false),
		subscribe("did:plc:sub", "s2", recordSubject(ticketUri), false),
		ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""),
		commentFrame("c1", "r3", ticketUri, "", otherDid),
		frame(repoDid, jetstream.CommitOperationCreate, patchNSID, "p1", "r4", `{"ticket":"1"}`),
	)
	want := []string{"comments", "entity_titles", "notifications", "patches", "private_spaces", "record_revs", "repo_collaborators", "repo_names", "subscriptions"}
	if got := tablesNaming(t, i, repoDid); !slices.Equal(got, want) {
		t.Fatalf("setup: tables naming the repo = %v, want %v", got, want)
	}
	return i
}

func TestLapsedPrivateRepoKeepsItsNoticesAndForgetsItsRecords(t *testing.T) {
	i := busyPrivateRepo(t)
	owners, collabs := notifsFor(t, i, ownerDid), notifsFor(t, i, collabDid)
	if len(owners) == 0 || len(collabs) == 0 {
		t.Fatalf("setup: owner has %d notifications, collaborator %d", len(owners), len(collabs))
	}

	if err := deldb.LapsePrivateRepo(i.db, repoDid); err != nil {
		t.Fatal(err)
	}

	if got := notifsFor(t, i, ownerDid); !reflect.DeepEqual(got, owners) {
		t.Errorf("owner's notifications changed across the lapse")
	}
	if got := notifsFor(t, i, collabDid); !reflect.DeepEqual(got, collabs) {
		t.Errorf("collaborator's notifications changed across the lapse")
	}
	want := []string{"notifications", "private_spaces", "subscriptions"}
	if got := tablesNaming(t, i, repoDid); !slices.Equal(got, want) {
		t.Errorf("tables naming the lapsed repo = %v, want %v", got, want)
	}

	mustProcess(t, i, ticketFrame(jetstream.CommitOperationCreate, "r9", "open", editorDid, ""))
	if got := notifsFor(t, i, ownerDid); !reflect.DeepEqual(got, owners) {
		t.Errorf("a lapsed repo's event reached the owner")
	}
	wantRecipients(t, i, ownerDid, collabDid)
}

func TestDeletedPrivateRepoLeavesNothingBehind(t *testing.T) {
	i := busyPrivateRepo(t)
	// lapse first to check wipe on an already-lapsed repo
	if err := deldb.LapsePrivateRepo(i.db, repoDid); err != nil {
		t.Fatal(err)
	}

	if err := deldb.WipePrivateRepo(i.db, repoDid); err != nil {
		t.Fatal(err)
	}

	if got := tablesNaming(t, i, repoDid); len(got) != 0 {
		t.Errorf("tables naming the deleted repo = %v", got)
	}
	if _, _, err := deldb.GetIngested(i.db, ticketUri); !errors.Is(err, sql.ErrNoRows) {
		t.Errorf("ingested ticket = %v, want sql.ErrNoRows", err)
	}
	wantRecipients(t, i)
}

func TestLapseLeavesTheRecordsOfADidThatStartsTheSameAlone(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)
	neighbour := "at://" + repoDid + "2/" + ticketNSID + "/1"
	mustProcess(t, i, frame(repoDid+"2", jetstream.CommitOperationCreate, ticketNSID, "1", "r1", ticketJSON("open", editorDid, "")))

	if err := deldb.LapsePrivateRepo(i.db, repoDid); err != nil {
		t.Fatal(err)
	}

	if _, _, err := deldb.GetIngested(i.db, neighbour); err != nil {
		t.Errorf("the lapse took %s: %v", neighbour, err)
	}
}

func TestARepoGoingPublicStopsBeingPrivateWhateverItHadSeen(t *testing.T) {
	for name, lapsedFirst := range map[string]bool{"before the mirror lets go": false, "after the mirror let go": true} {
		t.Run(name, func(t *testing.T) {
			i := busyPrivateRepo(t)
			ctx := context.Background()
			// feed r5 through applyPrivate first to make the public backfill hit the rev guard
			if err := i.applyPrivate(ctx, manifestFrame("r5", ownerDid), nil); err != nil {
				t.Fatal(err)
			}
			if lapsedFirst {
				if err := deldb.LapsePrivateRepo(i.db, repoDid); err != nil {
					t.Fatal(err)
				}
			}
			owners, collabs := notifsFor(t, i, ownerDid), notifsFor(t, i, collabDid)

			mustProcess(t, i,
				backfill(manifestFrame("r5", ownerDid)),
				backfill(ticketFrame(jetstream.CommitOperationCreate, "r6", "open", editorDid, "")),
			)

			if private, _ := deldb.IsPrivate(i.db, repoDid); private {
				t.Error("a repo published on the public stream is still private")
			}
			if !reflect.DeepEqual(notifsFor(t, i, ownerDid), owners) || !reflect.DeepEqual(notifsFor(t, i, collabDid), collabs) {
				t.Error("going public changed who was told what")
			}
			mustProcess(t, i, ticketFrame(jetstream.CommitOperationUpdate, "r7", "closed", collabDid, ""))
			if got := countFor(t, i, "did:plc:sub"); got != 1 {
				t.Errorf("subscriber has %d notices after a write to a public repo, want 1", got)
			}
		})
	}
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
