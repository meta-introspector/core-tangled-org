package deliberi

import (
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"reflect"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/deliberi/config"
	deldb "tangled.org/core/deliberi/db"
	models "tangled.org/core/deliberi/models"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/idresolver"
	"tangled.org/core/jetstream"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	strangerDid     = "did:plc:stranger"
	notifAudience   = "did:web:deliberi.test"
	listNotifsNSID  = "org.tangled.temp.notification.listNotifications"
	unreadCountNSID = "org.tangled.temp.notification.getUnreadCount"
)

type viewers struct {
	dir  *identity.MockDirectory
	keys map[string]atcrypto.PrivateKey
}

func newViewers(t *testing.T, dids ...string) *viewers {
	t.Helper()
	v := &viewers{dir: identity.NewMockDirectory(), keys: map[string]atcrypto.PrivateKey{}}
	for _, did := range dids {
		priv, err := atcrypto.GeneratePrivateKeyP256()
		if err != nil {
			t.Fatal(err)
		}
		pub, err := priv.PublicKey()
		if err != nil {
			t.Fatal(err)
		}
		v.dir.Insert(identity.Identity{
			DID:  syntax.DID(did),
			Keys: map[string]identity.VerificationMethod{"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()}},
		})
		v.keys[did] = priv
	}
	return v
}

type answer struct {
	status int
	header http.Header
	body   string
}

func (v *viewers) ask(t *testing.T, router http.Handler, did, nsid, query string) answer {
	t.Helper()
	lxm := syntax.NSID(nsid)
	token, err := auth.SignServiceAuth(syntax.DID(did), notifAudience, time.Minute, &lxm, v.keys[did])
	if err != nil {
		t.Fatal(err)
	}
	req := httptest.NewRequest(http.MethodGet, "/"+nsid+query, nil)
	req.Header.Set("Authorization", "Bearer "+token)
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, req)
	return answer{rec.Code, rec.Header(), rec.Body.String()}
}

func (v *viewers) router(i *Ingester) http.Handler {
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	x := &delxrpc.Xrpc{
		DB:          i.db,
		Config:      &config.Config{},
		Logger:      logger,
		ServiceAuth: serviceauth.NewServiceAuth(logger, v.dir, notifAudience),
	}
	return x.Router()
}

func giveStrangerANotice(t *testing.T, i *Ingester) {
	t.Helper()
	err := deldb.CreateNotification(i.db, &models.Notification{
		RecipientDid: strangerDid,
		AtUri:        "at://" + editorDid + "/org.tangled.graph.follow/" + strangerDid,
		Type:         models.NotificationTypeFollowed,
		ActorDid:     editorDid,
		Created:      time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC),
	})
	if err != nil {
		t.Fatal(err)
	}
}

func TestAStrangerHearsNothingOfAPrivateRepoOverHTTP(t *testing.T) {
	people := newViewers(t, strangerDid, ownerDid)
	names := identity.NewMockDirectory()
	for did, handle := range map[string]string{ownerDid: "bob.example", collabDid: "carol.example", strangerDid: "stranger.example"} {
		names.Insert(identity.Identity{DID: syntax.DID(did), Handle: syntax.Handle(handle)})
	}

	withRepo := newTestIngester(t, fakeBobbin{})
	withRepo.idResolver = idresolver.NewMockResolver(names)
	markPrivate(t, withRepo)
	giveStrangerANotice(t, withRepo)
	body := `"body":{"$type":"org.tangled.markup.markdown","text":"cc @stranger.example"},`
	mustProcess(t, withRepo,
		collaboratorFrame(jetstream.CommitOperationCreate, "r1", collabDid),
		subscribe(strangerDid, "s1", repoSubject(repoDid), false),
		subscribe(strangerDid, "s2", recordSubject(ticketUri), false),
		ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, body),
		commentFrame("c1", "r3", ticketUri, "", strangerDid),
		commentFrame("c2", "r4", ticketUri, commentUri("c1"), editorDid),
		ticketFrame(jetstream.CommitOperationUpdate, "r5", "closed", collabDid, body),
	)
	without := newTestIngester(t, fakeBobbin{})
	giveStrangerANotice(t, without)

	a, b := people.router(withRepo), people.router(without)
	for _, query := range []string{"", "?read=unread", "?category=work", "?category=social", "?limit=1"} {
		got, want := people.ask(t, a, strangerDid, listNotifsNSID, query), people.ask(t, b, strangerDid, listNotifsNSID, query)
		if !reflect.DeepEqual(got, want) {
			t.Errorf("listNotifications%s: %+v, want what a world without the repo says: %+v", query, got, want)
		}
	}
	if got, want := people.ask(t, a, strangerDid, unreadCountNSID, ""), people.ask(t, b, strangerDid, unreadCountNSID, ""); !reflect.DeepEqual(got, want) {
		t.Errorf("getUnreadCount: %+v, want %+v", got, want)
	}

	if owner := people.ask(t, a, ownerDid, unreadCountNSID, ""); owner.body == people.ask(t, b, ownerDid, unreadCountNSID, "").body {
		t.Errorf("the owner's count is the same with and without the repo: %s", owner.body)
	}
}
