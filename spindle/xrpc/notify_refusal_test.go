package xrpc

import (
	"bytes"
	"encoding/json"
	"fmt"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/xrpc/serviceauth"
)

// the knot's push notice and a user's manual trigger share the route, and both must refuse alike
func TestNotifyRefusalsAnswerLikeAMissingRepo(t *testing.T) {
	const (
		otherKnot = syntax.DID("did:web:other-knot.test")
		stranger  = syntax.DID("did:plc:stranger")
		missing   = syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
		held1     = syntax.DID("did:plc:held1")
		held2     = syntax.DID("did:plc:held2")
	)
	variants := map[string]struct {
		issuer syntax.DID
		body   func(syntax.DID) []byte
	}{
		"knot notice": {otherKnot, func(repo syntax.DID) []byte {
			body, _ := json.Marshal(pushBody(repo))
			return body
		}},
		"manual trigger": {stranger, triggerInput},
	}
	cases := map[string]func(f *repoPrincipalFixture) (repo syntax.DID, saturate bool){
		"private":  func(f *repoPrincipalFixture) (syntax.DID, bool) { return f.repoDid, false },
		"unhosted": func(*repoPrincipalFixture) (syntax.DID, bool) { return notifyUnhosted, false },
		"knot outage": func(f *repoPrincipalFixture) (syntax.DID, bool) {
			f.knot.down = true
			return f.repoDid, false
		},
		"saturated": func(f *repoPrincipalFixture) (syntax.DID, bool) {
			knot, knots := newFakeSecretsKnot(t, f.ownerDid, f.repoDid, held1, held2)
			knot.private = func(did syntax.DID) bool { return did == f.repoDid }
			f.x.Knots = knots
			return f.repoDid, true
		},
		"identity outage": func(f *repoPrincipalFixture) (syntax.DID, bool) {
			f.knot.dir.down[f.repoDid], f.knot.dir.down[missing] = true, true
			return f.repoDid, false
		},
	}
	for name, variant := range variants {
		for situation, setup := range cases {
			t.Run(name+"/"+situation, func(t *testing.T) {
				f := newRepoPrincipalFixture(t)
				if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
					t.Fatal(err)
				}
				events := &fakeNotifier{}
				f.x.Events = events
				priv, dir := newKeyDirectory(t, stranger)
				dir.Insert(knotDocument(otherKnot, priv, "https://other-knot.test"))
				f.x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), dir, bannedTestAudience)
				repo, saturate := setup(f)
				running, release := make(chan struct{}, 2), make(chan struct{})
				defer close(release)
				if saturate {
					f.x.Repos = blockingRefresher{running, release}
				}
				router := f.x.Router()
				post := func(issuer, repo syntax.DID, body []byte) string {
					lxm := syntax.NSID(org_tangled.EventNotifyEventNSID)
					token, err := auth.SignServiceAuth(issuer, bannedTestAudience, time.Minute, &lxm, priv)
					if err != nil {
						t.Error(err)
						return ""
					}
					req := httptest.NewRequest(http.MethodPost, "/"+org_tangled.EventNotifyEventNSID, bytes.NewReader(body))
					req.Header.Set("Authorization", "Bearer "+token)
					w := httptest.NewRecorder()
					router.ServeHTTP(w, req)
					return fmt.Sprintf("%d %v %s", w.Code, w.Header(), w.Body.String())
				}
				if saturate {
					for _, did := range []syntax.DID{held1, held2} {
						go post(stranger, did, triggerInput(did))
						select {
						case <-running:
						case <-time.After(5 * time.Second):
							t.Fatal("the held lookup never started")
						}
					}
				}
				absent, got := post(variant.issuer, missing, variant.body(missing)), post(variant.issuer, repo, variant.body(repo))
				if got != absent || situation != "identity outage" && absent[:4] != "404 " {
					t.Errorf("%s answered %s\na missing repo answered %s", repo, got, absent)
				}
				if len(events.calls) != 0 {
					t.Errorf("a refused notice reached the spindle %d times", len(events.calls))
				}
			})
		}
	}
}

const hostingKnot = syntax.DID("did:web:knot.test")

func knotRouter(t *testing.T, f *repoPrincipalFixture, knot syntax.DID) (http.Handler, func(repo syntax.DID) *httptest.ResponseRecorder) {
	t.Helper()
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	dir := identity.NewMockDirectory()
	dir.Insert(knotDocument(knot, key, "https://"+strings.TrimPrefix(knot.String(), "did:web:")))
	f.x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), dir, bannedTestAudience)
	router := f.x.Router()
	return router, func(repo syntax.DID) *httptest.ResponseRecorder {
		lxm := syntax.NSID(org_tangled.EventNotifyEventNSID)
		token, err := auth.SignServiceAuth(knot, bannedTestAudience, time.Minute, &lxm, key)
		if err != nil {
			t.Fatal(err)
		}
		body, _ := json.Marshal(pushBody(repo))
		req := httptest.NewRequest(http.MethodPost, "/"+org_tangled.EventNotifyEventNSID, bytes.NewReader(body))
		req.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, req)
		return w
	}
}

func TestTheHostingKnotsNoticeReachesTheSpindle(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	events := &fakeNotifier{}
	f.x.Events = events
	_, notify := knotRouter(t, f, hostingKnot)
	if w := notify(f.repoDid); w.Code != http.StatusOK || len(events.calls) != 1 || events.calls[0].repo != f.repoDid {
		t.Fatalf("hosting knot's notice: %d %s, %d calls", w.Code, w.Body, len(events.calls))
	}
}

// knot2 drops notices on 4xx (except 408 and 429) and retries on 503
func TestTheHostingKnotsNoticeIsRetriedThroughAnIdentityOutage(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	events := &fakeNotifier{}
	f.x.Events = events
	_, notify := knotRouter(t, f, hostingKnot)
	f.knot.dir.down[f.repoDid] = true
	if w := notify(f.repoDid); w.Code != http.StatusServiceUnavailable || len(events.calls) != 0 {
		t.Fatalf("notice during an identity outage: %d %s, %d calls", w.Code, w.Body, len(events.calls))
	}
	f.knot.dir.down[f.repoDid] = false
	if w := notify(f.repoDid); w.Code != http.StatusOK || len(events.calls) != 1 {
		t.Fatalf("notice after the outage: %d %s, %d calls", w.Code, w.Body, len(events.calls))
	}
}
