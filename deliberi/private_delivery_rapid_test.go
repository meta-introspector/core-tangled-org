package deliberi

import (
	"cmp"
	"context"
	"errors"
	"io"
	"log/slog"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"pgregory.net/rapid"
	"tangled.org/core/deliberi/config"
	deldb "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/mailer"
	"tangled.org/core/deliberi/models"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/idresolver"
	"tangled.org/core/jetstream"
	"tangled.org/core/log"
	"tangled.org/core/pbt"
)

func privateDeliveryWorld(t *rapid.T, path string) (*Ingester, *spyDirectory) {
	t.Helper()
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	db, err := deldb.Make(log.IntoContext(context.Background(), logger), path)
	deliveryOK(t, err)
	t.Cleanup(func() {
		deliveryOK(t, db.Close())
		deliveryOK(t, os.Remove(path))
	})
	dir := &spyDirectory{MockDirectory: identity.NewMockDirectory()}
	return NewIngester(db, fakeBobbin{}, idresolver.NewMockResolver(dir), "", logger), dir
}

func deliveryOK(t *rapid.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func privateDeliveryRepo(t *rapid.T, i *Ingester, repo string) {
	t.Helper()
	deliveryOK(t, deldb.MarkPrivate(i.db, repo))
	deliveryOK(t, deldb.PutRepoName(i.db, repo, ownerDid, "my-repo"))
	deliveryOK(t, deldb.SaveClaim(i.db, repo, ownerDid, "my-repo"))
}

func deliveryOpen(repo, key, body string) *jetstream.Event {
	e := frame(repo, jetstream.CommitOperationCreate, ticketNSID, key, "r2", ticketJSON("open", editorDid,
		`"body":{"$type":"org.tangled.markup.markdown","text":`+strconv.Quote(body)+`},`))
	e.TimeUS = time.Now().UnixMicro()
	return e
}

type deliveryPerson struct {
	did, handle                          string
	member, mentioned                    bool
	repoSub, ticketSub                   string
	open, mention, email, verified, read bool
}

func (p deliveryPerson) address() string { return p.handle + "@example.test" }

func (p deliveryPerson) notice() models.NotificationType {
	if !p.member || p.did == editorDid {
		return ""
	}
	if p.mentioned {
		if p.mention {
			return models.NotificationTypeUserMentioned
		}
		return ""
	}
	if p.open && p.repoSub != "mute" && p.ticketSub != "mute" {
		return models.NotificationTypeIssueCreated
	}
	return ""
}

func assertDeliveryRows(t *rapid.T, i *Ingester, uri string, want map[string]models.NotificationType) {
	t.Helper()
	rows, err := i.db.Query(`select recipient_did, type from notifications where at_uri = ?`, uri)
	deliveryOK(t, err)
	defer rows.Close()
	got := make(map[string]models.NotificationType)
	for rows.Next() {
		var did string
		var kind models.NotificationType
		deliveryOK(t, rows.Scan(&did, &kind))
		got[did] = kind
	}
	deliveryOK(t, rows.Err())
	if !maps.Equal(got, want) {
		t.Fatalf("enqueued notices for %s = %v, model wants %v", uri, got, want)
	}
}

type deliveryProbe struct {
	sentMail
	reject   deliveryMail
	rejected int
}

func (s *deliveryProbe) Send(m mailer.Message) error {
	if s.rejected == 0 && m.To == s.reject.to && strings.Contains(m.Text, s.reject.body) {
		s.rejected++
		return errors.New("synthetic send failure")
	}
	return s.sentMail.Send(m)
}

type deliveryMail struct{ to, body string }

func assertDeliveryMail(t *rapid.T, s *sentMail, bodies []string, want ...deliveryMail) {
	t.Helper()
	var got []deliveryMail
	for _, m := range s.sent {
		var found []string
		for _, body := range bodies {
			inText, inHTML := strings.Contains(m.Text, body), strings.Contains(m.Html, body)
			if inText != inHTML {
				t.Fatalf("mail to %s only carried %q in one format", m.To, body)
			}
			if inText {
				found = append(found, body)
			}
		}
		if len(found) != 1 {
			t.Fatalf("mail to %s carried fixture bodies %v, want one", m.To, found)
		}
		got = append(got, deliveryMail{m.To, found[0]})
	}
	sortMail := func(ms []deliveryMail) {
		slices.SortFunc(ms, func(a, b deliveryMail) int {
			return cmp.Or(strings.Compare(a.to, b.to), strings.Compare(a.body, b.body))
		})
	}
	sortMail(got)
	sortMail(want)
	if !slices.Equal(got, want) {
		t.Fatalf("digest deliveries = %v, model wants %v", got, want)
	}
	s.sent = nil
}

func (p deliveryPerson) register(t *rapid.T, i *Ingester, dir *spyDirectory) {
	t.Helper()
	did := syntax.DID(p.did)
	dir.Insert(identity.Identity{DID: did, Handle: syntax.Handle(p.handle + ".example")})
	deliveryOK(t, deldb.AddEmail(i.db, models.Email{Did: p.did, Address: p.address(), Verified: p.verified, Primary: p.verified}))
	prefs := models.DefaultNotificationPreferences(did)
	prefs.IssueCreated, prefs.UserMentioned, prefs.EmailNotifications = p.open, p.mention, p.email
	deliveryOK(t, deldb.UpsertNotificationPreferences(i.db, prefs))
}

func privateDeliveryCheck(t *testing.T, checks int, check func(*rapid.T, *Ingester, *spyDirectory)) {
	t.Helper()
	path := filepath.Join(t.TempDir(), "delivery.db")
	pbt.Check(t, checks, func(t *rapid.T) {
		rapid.SyncTest(t, func(t *rapid.T) {
			i, dir := privateDeliveryWorld(t, path)
			check(t, i, dir)
		})
	})
}

func TestPrivateIssueRecipientsMatchModel(t *testing.T) {
	privateDeliveryCheck(t, 30, func(t *rapid.T, i *Ingester, dir *spyDirectory) {
		sub := rapid.SampledFrom([]string{"", "watch", "mute"})
		people := []deliveryPerson{
			{did: ownerDid, handle: "owner", member: true, open: true, email: true, verified: true},
			{did: collabDid, handle: "collab", member: true, mentioned: true, ticketSub: "mute", mention: true, email: true, verified: true},
			{did: editorDid, handle: "editor", member: true, mentioned: true, open: true, mention: true, email: true, verified: true},
			{did: strangerDid, handle: "stranger", mentioned: true, repoSub: "watch", ticketSub: "watch", open: true, mention: true, email: true, verified: true},
			{
				did: otherDid, handle: "other", member: rapid.Bool().Draw(t, "member"), mentioned: rapid.Bool().Draw(t, "mentioned"),
				repoSub: sub.Draw(t, "repo subscription"), ticketSub: sub.Draw(t, "ticket subscription"),
				open: rapid.Bool().Draw(t, "open notices"), mention: rapid.Bool().Draw(t, "mention notices"),
				email: rapid.Bool().Draw(t, "email enabled"), verified: rapid.Bool().Draw(t, "email verified"), read: rapid.Bool().Draw(t, "already read"),
			},
		}
		ctx := context.Background()
		privateDeliveryRepo(t, i, repoDid)
		const marker = "fixture-opening"
		var handles []string
		rows := make(map[string]models.NotificationType)
		var mail []deliveryMail
		for _, p := range people {
			p.register(t, i, dir)
			if p.member && p.did != ownerDid {
				deliveryOK(t, i.applyPrivate(ctx, collaboratorFrame(jetstream.CommitOperationCreate, "r1", p.did), nil))
			}
			if p.repoSub != "" {
				deliveryOK(t, i.process(ctx, subscribe(p.did, "s1", repoSubject(repoDid), p.repoSub == "mute")))
			}
			if p.ticketSub != "" {
				deliveryOK(t, i.process(ctx, subscribe(p.did, "s2", recordSubject(ticketUri), p.ticketSub == "mute")))
			}
			if p.mentioned {
				handles = append(handles, "@"+p.handle+".example")
			}
			if kind := p.notice(); kind != "" {
				rows[p.did] = kind
				if p.email && p.verified && !p.read {
					mail = append(mail, deliveryMail{p.address(), marker})
				}
			}
		}
		deliveryOK(t, i.applyPrivate(ctx, deliveryOpen(repoDid, "1", marker+" "+strings.Join(handles, " ")), nil))
		assertDeliveryRows(t, i, ticketUri, rows)
		for _, asked := range dir.asked {
			if !slices.ContainsFunc(people, func(p deliveryPerson) bool {
				return p.member && p.did == asked
			}) {
				t.Fatalf("private mention resolved %q instead of a member DID", asked)
			}
		}
		for _, p := range people {
			if p.read {
				deliveryOK(t, deldb.MarkRead(i.db, p.did, ticketUri, true))
			}
		}
		sender := &sentMail{}
		d := NewDispatcher(i.db, sender, config.ResendConfig{}, "https://tangled.test", i.idResolver, i.logger, true)
		d.dispatch(ctx)
		assertDeliveryMail(t, sender, []string{marker})
		time.Sleep(time.Minute)
		d.dispatch(ctx)
		assertDeliveryMail(t, sender, []string{marker}, mail...)
	})
}

func TestPrivatePendingDigestMatchesModel(t *testing.T) {
	privateDeliveryCheck(t, 30, func(t *rapid.T, i *Ingester, dir *spyDirectory) {
		change := rapid.SampledFrom([]string{"remove", "delete", "lapse then delete"}).Draw(t, "change")
		repos := []string{repoDid, repoDid + "2"}
		if rapid.Bool().Draw(t, "reverse repos") {
			slices.Reverse(repos)
		}
		leaving := rapid.SampledFrom([]string{collabDid, otherDid}).Draw(t, "leaving member")
		ctx := context.Background()
		people := []deliveryPerson{
			{did: ownerDid, handle: "owner", open: true, email: true, verified: true},
			{did: collabDid, handle: "collab", open: true, email: true, verified: true},
			{did: otherDid, handle: "other", open: true, email: true, verified: true},
		}
		bodies := []string{"fixture-target", "fixture-control"}
		for _, p := range people {
			p.register(t, i, dir)
		}
		initial := make(map[string]models.NotificationType)
		for _, p := range people {
			initial[p.did] = models.NotificationTypeIssueCreated
		}
		for idx, repo := range repos {
			privateDeliveryRepo(t, i, repo)
			for _, p := range people[1:] {
				e := collaboratorFrame(jetstream.CommitOperationCreate, "r1", p.did)
				e.Did = repo
				deliveryOK(t, i.applyPrivate(ctx, e, nil))
			}
			deliveryOK(t, i.applyPrivate(ctx, deliveryOpen(repo, "1", bodies[idx]), nil))
			assertDeliveryRows(t, i, "at://"+repo+"/"+ticketNSID+"/1", initial)
		}

		target := repos[0]
		sync := newPrivateSync(i, nil, nil)
		notice := func(kind delxrpc.SpaceNoticeKind) {
			sync.handle(delxrpc.SpaceNotice{Kind: kind, Spaces: []syntax.DID{syntax.DID(target)}})
		}
		if change == "lapse then delete" {
			notice(delxrpc.SpaceLapsed)
			assertDeliveryRows(t, i, "at://"+target+"/"+ticketNSID+"/1", initial)
			deliveryOK(t, i.process(ctx, subscribe(otherDid, "w1", repoSubject(target), false)))
			deliveryOK(t, i.applyPrivate(ctx, deliveryOpen(target, "2", "fixture-during-lapse"), nil))
			assertDeliveryRows(t, i, "at://"+target+"/"+ticketNSID+"/2", nil)
		}
		var retained map[string]models.NotificationType
		if change == "remove" {
			retained = maps.Clone(initial)
			delete(retained, leaving)
			e := collaboratorFrame(jetstream.CommitOperationDelete, "r3", leaving)
			e.Did = target
			deliveryOK(t, i.applyPrivate(ctx, e, nil))
		} else {
			notice(delxrpc.SpaceDeleted)
		}
		assertDeliveryRows(t, i, "at://"+target+"/"+ticketNSID+"/1", retained)

		failed := deliveryMail{people[0].address(), bodies[1]}
		sender := &deliveryProbe{reject: failed}
		d := NewDispatcher(i.db, sender, config.ResendConfig{}, "https://tangled.test", i.idResolver, i.logger, true)
		var first []deliveryMail
		for _, p := range people {
			if p.did != ownerDid {
				first = append(first, deliveryMail{p.address(), bodies[1]})
			}
			if change == "remove" && p.did != leaving {
				first = append(first, deliveryMail{p.address(), bodies[0]})
			}
		}
		time.Sleep(time.Minute)
		d.dispatch(ctx)
		if sender.rejected != 1 {
			t.Fatal("digest did not attempt the failing control thread")
		}
		assertDeliveryMail(t, &sender.sentMail, bodies, first...)
		d.dispatch(ctx)
		assertDeliveryMail(t, &sender.sentMail, bodies, failed)
		d.dispatch(ctx)
		assertDeliveryMail(t, &sender.sentMail, bodies)
	})
}
