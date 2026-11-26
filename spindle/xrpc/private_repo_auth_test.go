package xrpc

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"testing/synctest"
	"time"

	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/go-chi/chi/v5"
	"github.com/golang-jwt/jwt/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/xrpc/serviceauth"
)

type privacyKind int

const (
	noRepo privacyKind = iota
	privateRead
	repoPrincipal
	decidedElsewhere
)

type privacyClass struct {
	kind   privacyKind
	fields map[string]any
	query  string
	body   func(repo syntax.DID) map[string]any
	reason string
}

func privacyClasses() map[string]privacyClass {
	pipeline := map[string]any{"pipeline": "3lzzzzzzzzzzz"}
	webhook := map[string]any{"webhook": "1"}
	admin := privacyClass{kind: noRepo, reason: "spindle admins only, and it takes no repo"}
	manual := func(repo syntax.DID) map[string]any {
		var body map[string]any
		json.Unmarshal(triggerInput(repo), &body)
		return body
	}
	return map[string]privacyClass{
		org_tangled.SpindleDescribeSpindleNSID: {kind: noRepo, reason: "describes the spindle"},

		org_tangled.CiGetWorkflowDefinitionNSID:   {kind: privateRead},
		org_tangled.CiListWorkflowDefinitionsNSID: {kind: privateRead},
		org_tangled.CiSubscribePipelineLogsNSID:   {kind: privateRead},
		org_tangled.CiQueryPipelinesNSID:          {kind: privateRead},
		org_tangled.CiGetPipelineNSID:             {kind: privateRead},

		org_tangled.EventNotifyEventNSID:             {kind: repoPrincipal, body: manual},
		org_tangled.CiApprovePipelineNSID:            {kind: repoPrincipal, fields: pipeline},
		org_tangled.CiCancelPipelineNSID:             {kind: repoPrincipal, fields: pipeline},
		org_tangled.CiRetryPipelineNSID:              {kind: repoPrincipal, fields: pipeline},
		org_tangled.SecretAddSecretNSID:              {kind: repoPrincipal, fields: map[string]any{"key": "KEY", "value": "v"}},
		org_tangled.SecretRemoveSecretNSID:           {kind: repoPrincipal, fields: map[string]any{"key": "KEY"}},
		org_tangled.SecretListSecretsNSID:            {kind: repoPrincipal},
		org_tangled.WebhookCreateWebhookNSID:         {kind: repoPrincipal, fields: map[string]any{"url": "https://example.com/hook", "events": []string{"push"}}},
		org_tangled.WebhookUpdateWebhookNSID:         {kind: repoPrincipal, fields: webhook},
		org_tangled.WebhookDeleteWebhookNSID:         {kind: repoPrincipal, fields: webhook},
		org_tangled.WebhookRetryWebhookDeliveryNSID:  {kind: repoPrincipal, fields: map[string]any{"webhook": "1", "delivery": "1"}},
		org_tangled.WebhookListWebhooksNSID:          {kind: repoPrincipal},
		org_tangled.WebhookListWebhookDeliveriesNSID: {kind: repoPrincipal, query: "&webhooks=1"},

		org_tangled.CiDeclareRepoNSID: {kind: decidedElsewhere, reason: "only the owner the private manifest names can declare, anyone else gets knotclient.ErrNotFound (spindle/declare_repo_test.go)"},

		org_tangled.TempSpindleQuotaSetNSID:           admin,
		org_tangled.TempSpindleQuotaUnsetNSID:         admin,
		org_tangled.TempSpindleQuotaGetNSID:           admin,
		org_tangled.TempSpindleQuotaListNSID:          admin,
		org_tangled.TempSpindleQuotaUsageNSID:         admin,
		org_tangled.TempSpindleQuotaReleaseNarsNSID:   admin,
		org_tangled.TempSpindleModerationBanNSID:      admin,
		org_tangled.TempSpindleModerationUnbanNSID:    admin,
		org_tangled.TempSpindleModerationGetBanNSID:   admin,
		org_tangled.TempSpindleModerationListBansNSID: admin,
		org_tangled.TempSpindleAllowListAddNSID:       admin,
		org_tangled.TempSpindleAllowListRemoveNSID:    admin,
		org_tangled.TempSpindleAllowListListNSID:      admin,
		org_tangled.TempServerCreateInviteCodeNSID:    admin,
		org_tangled.TempServerRedeemInviteCodeNSID:    {kind: noRepo, reason: "takes an invite code"},
	}
}

type walkedRoute struct{ method, nsid string }

func walkRoutes(t *testing.T, router http.Handler) []walkedRoute {
	t.Helper()
	var routes []walkedRoute
	walk := func(method, path string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		routes = append(routes, walkedRoute{method, strings.TrimPrefix(path, "/")})
		return nil
	}
	if err := chi.Walk(router.(chi.Routes), walk); err != nil {
		t.Fatal(err)
	}
	return routes
}

func TestEveryRouteHasAPrivacyClass(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	_, dir := newKeyDirectory(t)
	f.x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), dir, bannedTestAudience)
	classes := privacyClasses()
	walked := map[string]bool{}
	for _, route := range walkRoutes(t, f.x.Router()) {
		walked[route.nsid] = true
		if _, ok := classes[route.nsid]; !ok {
			t.Errorf("%s %s has no privacy class", route.method, route.nsid)
		}
	}
	for nsid := range classes {
		if !walked[nsid] {
			t.Errorf("%s has a privacy class but isn't on the router", nsid)
		}
	}
}

func (f *repoPrincipalFixture) answerAs(t *testing.T, router http.Handler, sign func(string) string, route walkedRoute, class privacyClass, repo syntax.DID) string {
	t.Helper()
	target := "/" + route.nsid
	var body []byte
	switch {
	case route.method == http.MethodGet:
		target += "?repo=" + repo.String() + class.query
	case class.body != nil:
		body, _ = json.Marshal(class.body(repo))
	default:
		fields := map[string]any{"repo": repo.String()}
		maps.Copy(fields, class.fields)
		body, _ = json.Marshal(fields)
	}
	req := httptest.NewRequest(route.method, target, bytes.NewReader(body))
	req.Header.Set("Authorization", "Bearer "+sign(route.nsid))
	w := httptest.NewRecorder()
	router.ServeHTTP(w, req)
	return fmt.Sprintf("%d %v %s", w.Code, w.Header(), w.Body.String())
}

func strangerRouter(t *testing.T, f *repoPrincipalFixture) (http.Handler, func(nsid string) string) {
	t.Helper()
	return routerAs(t, f, "did:plc:stranger")
}

func routerAs(t *testing.T, f *repoPrincipalFixture, actor syntax.DID) (http.Handler, func(nsid string) string) {
	t.Helper()
	priv, dir := newKeyDirectory(t, actor)
	f.x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), dir, bannedTestAudience)
	sign := func(nsid string) string {
		t.Helper()
		lxm := syntax.NSID(nsid)
		token, err := auth.SignServiceAuth(actor, bannedTestAudience, time.Minute, &lxm, priv)
		if err != nil {
			t.Fatal(err)
		}
		return token
	}
	return f.x.Router(), sign
}

func TestAStrangerOnAPrivateRepoGetsWhatAMissingRepoGets(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	const ghost = syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
	router, sign := strangerRouter(t, f)
	classes := privacyClasses()
	for _, route := range walkRoutes(t, router) {
		class := classes[route.nsid]
		if class.kind != repoPrincipal {
			continue
		}
		want := f.answerAs(t, router, sign, route, class, ghost)
		if got := f.answerAs(t, router, sign, route, class, f.repoDid); got != want {
			t.Errorf("%s: a stranger on a private repo got %s, a missing repo gets %s", route.nsid, got, want)
		}
	}
}

func TestPrivateCollaboratorRemovalIsRefusedLikeAMissingRepo(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	const ghost = syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
	router, sign := routerAs(t, f, f.pusherDid)
	synctest.Test(t, func(t *testing.T) {
		route := walkedRoute{http.MethodPost, org_tangled.EventNotifyEventNSID}
		classes := privacyClasses()
		if got := f.answerAs(t, router, sign, route, classes[route.nsid], f.repoDid); !strings.HasPrefix(got, "200 ") {
			t.Fatalf("member before removal: %s", got)
		}
		delete(f.knot.collaborators, f.pusherDid)
		time.Sleep(time.Minute)

		for _, route := range walkRoutes(t, router) {
			class := classes[route.nsid]
			if class.kind != repoPrincipal {
				continue
			}
			want := f.answerAs(t, router, sign, route, class, ghost)
			if got := f.answerAs(t, router, sign, route, class, f.repoDid); got != want {
				t.Errorf("%s: removed collaborator got %s, missing gets %s", route.nsid, got, want)
			}
		}
	})
}

func TestPrivateRepoTokenControllerLosesAccessAfterRemoval(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	key, dir := newKeyDirectory(t, f.repoDid)
	f.x.ServiceAuth = serviceauth.NewServiceAuth(f.x.Logger, dir, bannedTestAudience)
	router := f.x.Router()
	route := walkedRoute{http.MethodPost, org_tangled.EventNotifyEventNSID}
	class := privacyClasses()[route.nsid]
	synctest.Test(t, func(t *testing.T) {
		claims := jwt.MapClaims{
			"iss": f.repoDid.String(), "aud": bannedTestAudience, "lxm": route.nsid,
			"exp": time.Now().Add(time.Minute).Unix(), "iat": time.Now().Unix(),
			"act": map[string]string{"sub": f.pusherDid.String()},
		}
		token, err := jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(key)
		if err != nil {
			t.Fatal(err)
		}
		sign := func(string) string { return token }
		if got := f.answerAs(t, router, sign, route, class, f.repoDid); !strings.HasPrefix(got, "200 ") {
			t.Fatalf("member's repo token before removal: %s", got)
		}
		delete(f.knot.collaborators, f.pusherDid)
		time.Sleep(31 * time.Second)
		const ghost = syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
		want := f.answerAs(t, router, sign, route, class, ghost)
		if got := f.answerAs(t, router, sign, route, class, f.repoDid); got != want {
			t.Errorf("removed controller's held repo token got %s, missing gets %s", got, want)
		}
	})
}

func TestBannedControllerCannotUseARepoToken(t *testing.T) {
	for _, private := range []bool{false, true} {
		t.Run(fmt.Sprintf("private=%v", private), func(t *testing.T) {
			f := newRepoPrincipalFixture(t)
			if err := f.d.SetRepoPrivate(f.repoDid, private); err != nil {
				t.Fatal(err)
			}
			if err := f.d.PutBan(db.BanEntry{SubjectDid: f.pusherDid}); err != nil {
				t.Fatal(err)
			}
			key, dir := newKeyDirectory(t, f.repoDid)
			f.x.ServiceAuth = serviceauth.NewServiceAuth(f.x.Logger, dir, bannedTestAudience)
			route := walkedRoute{http.MethodPost, org_tangled.EventNotifyEventNSID}
			sign := func(method string) string {
				claims := jwt.MapClaims{"iss": f.repoDid.String(), "aud": bannedTestAudience, "lxm": method,
					"exp": time.Now().Add(time.Minute).Unix(), "act": map[string]string{"sub": f.pusherDid.String()}}
				token, err := jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(key)
				if err != nil {
					t.Fatal(err)
				}
				return token
			}
			if got := f.answerAs(t, f.x.Router(), sign, route, privacyClasses()[route.nsid], f.repoDid); !strings.HasPrefix(got, "403 ") {
				t.Errorf("banned repo-token controller got %s, want 403", got)
			}
		})
	}
}

func TestPrivateOwnerAuthorityFollowsTheKnot(t *testing.T) {
	const newOwner = syntax.DID("did:plc:newowner")
	for _, tc := range []struct {
		name            string
		change          func(*fakeSecretsKnot)
		newOwnerAllowed bool
	}{
		{"owner changed", func(k *fakeSecretsKnot) { k.owner = newOwner }, true},
		{"knot refused", func(k *fakeSecretsKnot) { k.down = true }, false},
		{"another spindle", func(k *fakeSecretsKnot) { k.spindle = "did:web:other-spindle.test" }, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			f := newRepoPrincipalFixture(t)
			if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
				t.Fatal(err)
			}
			route := walkedRoute{http.MethodPost, org_tangled.EventNotifyEventNSID}
			class := privacyClasses()[route.nsid]
			router, sign := routerAs(t, f, f.ownerDid)
			newRouter, newSign := routerAs(t, f, newOwner)
			synctest.Test(t, func(t *testing.T) {
				if got := f.answerAs(t, router, sign, route, class, f.repoDid); !strings.HasPrefix(got, "200 ") {
					t.Fatalf("owner before change got %s", got)
				}
				tc.change(f.knot)
				time.Sleep(31 * time.Second)
				const ghost = syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
				want := f.answerAs(t, router, sign, route, class, ghost)
				if got := f.answerAs(t, router, sign, route, class, f.repoDid); got != want {
					t.Errorf("old owner got %s, missing gets %s", got, want)
				}
				if got := f.answerAs(t, newRouter, newSign, route, class, f.repoDid); strings.HasPrefix(got, "200 ") != tc.newOwnerAllowed {
					t.Errorf("new owner got %s, want access = %v", got, tc.newOwnerAllowed)
				}
			})
		})
	}
}

func TestPrivateCollaboratorAdditionDoesNotNeedARefresh(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	const added = syntax.DID("did:plc:added")
	f.knot.collaborators[added] = true
	router, sign := routerAs(t, f, added)
	route := walkedRoute{http.MethodPost, org_tangled.EventNotifyEventNSID}
	if got := f.answerAs(t, router, sign, route, privacyClasses()[route.nsid], f.repoDid); !strings.HasPrefix(got, "200 ") {
		t.Errorf("newly added member got %s, want 200", got)
	}
}

func TestCollaboratorCheckWhenTheKnotIsDown(t *testing.T) {
	for _, private := range []bool{true, false} {
		t.Run(fmt.Sprintf("private=%v", private), func(t *testing.T) {
			f := newRepoPrincipalFixture(t)
			if err := f.d.SetRepoPrivate(f.repoDid, private); err != nil {
				t.Fatal(err)
			}
			f.knot.down = true
			refresher := &fakeRefresher{err: errors.New("knot down")}
			f.x.Repos = refresher
			router, sign := routerAs(t, f, f.pusherDid)
			route := walkedRoute{http.MethodPost, org_tangled.EventNotifyEventNSID}
			class := privacyClasses()[route.nsid]
			got := f.answerAs(t, router, sign, route, class, f.repoDid)
			if private {
				const ghost = syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
				if want := f.answerAs(t, router, sign, route, class, ghost); got != want {
					t.Errorf("knot down: private collaborator got %s, missing gets %s", got, want)
				}
			} else if !strings.HasPrefix(got, "200 ") {
				t.Errorf("knot down: public collaborator got %s, want 200", got)
			}
		})
	}
}

func TestPrivateCollaboratorNeedsAnActualKnotRecord(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	f.knot.malformedGrant = true
	router, sign := routerAs(t, f, f.pusherDid)
	route := walkedRoute{http.MethodPost, org_tangled.EventNotifyEventNSID}
	class := privacyClasses()[route.nsid]
	const ghost = syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
	want := f.answerAs(t, router, sign, route, class, ghost)
	if got := f.answerAs(t, router, sign, route, class, f.repoDid); got != want {
		t.Errorf("knot returned no record: got %s, missing gets %s", got, want)
	}
}

func TestACollaboratorOnAPrivateRepoGetsTheOwnersAnswers(t *testing.T) {
	answer := func(as func(*repoPrincipalFixture) syntax.DID, route walkedRoute, class privacyClass) string {
		f := newRepoPrincipalFixture(t)
		if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
			t.Fatal(err)
		}
		router, sign := routerAs(t, f, as(f))
		return f.answerAs(t, router, sign, route, class, f.repoDid)
	}
	owner := func(f *repoPrincipalFixture) syntax.DID { return f.ownerDid }
	collaborator := func(f *repoPrincipalFixture) syntax.DID { return f.pusherDid }
	f := newRepoPrincipalFixture(t)
	router, _ := strangerRouter(t, f)
	classes := privacyClasses()
	for _, route := range walkRoutes(t, router) {
		class := classes[route.nsid]
		if class.kind != repoPrincipal {
			continue
		}
		want := answer(owner, route, class)
		if got := answer(collaborator, route, class); got != want {
			t.Errorf("%s: a collaborator got %s, the owner gets %s", route.nsid, got, want)
		}
	}
}

func TestAStrangerOnAPublicRepoIsStillRefused(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	router, sign := strangerRouter(t, f)
	classes := privacyClasses()
	for _, route := range walkRoutes(t, router) {
		class := classes[route.nsid]
		if class.kind != repoPrincipal {
			continue
		}
		if got := f.answerAs(t, router, sign, route, class, f.repoDid); got[:3] != "403" {
			t.Errorf("%s: a stranger on a public repo got %s, want a 403", route.nsid, got)
		}
	}
}

func TestAStrangerOnAPrivateRepoCostsTheKnotLookupsAMissingRepoDoes(t *testing.T) {
	const stranger, ghost = syntax.DID("did:plc:stranger"), syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
	lookups := func(repo func(*repoPrincipalFixture) syntax.DID) (int, []string) {
		f := newRepoPrincipalFixture(t)
		if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
			t.Fatal(err)
		}
		refresher := &fakeRefresher{}
		f.x.Repos = refresher
		var tags []string
		for range 3 {
			r := withActor(httptest.NewRequest(http.MethodPost, "/", nil), stranger)
			xerr, _ := f.x.authorizeRepoPrincipal(r, repo(f), f.x.pushCheck)
			tags = append(tags, xerr.Tag)
		}
		return refresher.calls, tags
	}
	wantCalls, wantTags := lookups(func(*repoPrincipalFixture) syntax.DID { return ghost })
	gotCalls, gotTags := lookups(func(f *repoPrincipalFixture) syntax.DID { return f.repoDid })
	if gotCalls != wantCalls || fmt.Sprint(gotTags) != fmt.Sprint(wantTags) {
		t.Fatalf("a private repo cost %d knot lookups and answered %v, a missing one %d and %v", gotCalls, gotTags, wantCalls, wantTags)
	}
}

func TestAStrangerOnAPrivateRepoIsBusyWhenAMissingRepoWouldBe(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	release := make(chan struct{})
	running := make(chan struct{}, lookupSlots)
	f.x.Repos = blockingRefresher{running, release}
	f.knot.down = true
	r := withActor(httptest.NewRequest(http.MethodPost, "/", nil), syntax.DID("did:plc:stranger"))
	done := make(chan struct{})
	for i := range lookupSlots {
		go func() {
			defer func() { done <- struct{}{} }()
			f.x.authorizeRepoPrincipal(r, syntax.DID(fmt.Sprintf("did:plc:held%d", i)), f.x.pushCheck)
		}()
		<-running
	}
	missing, _ := f.x.authorizeRepoPrincipal(r, "did:plc:onetoomany", f.x.pushCheck)
	private, _ := f.x.authorizeRepoPrincipal(r, f.repoDid, f.x.pushCheck)
	close(release)
	for range lookupSlots {
		<-done
	}
	if private != missing {
		t.Fatalf("with the lookups full a private repo answered %+v, a missing one %+v", private, missing)
	}
}
