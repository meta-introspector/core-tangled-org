package xrpc

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
)

type repoRoute struct {
	name    string
	handler func(*Xrpc) http.HandlerFunc
	method  string
	target  func(repo syntax.DID) string
	body    func(repo syntax.DID) map[string]any
}

func repoRoutes() []repoRoute {
	post := func(nsid string, fields map[string]any) (func(syntax.DID) string, func(syntax.DID) map[string]any) {
		return func(syntax.DID) string { return "/" + nsid },
			func(repo syntax.DID) map[string]any {
				body := map[string]any{"repo": repo.String()}
				for k, v := range fields {
					body[k] = v
				}
				return body
			}
	}
	get := func(nsid, query string) func(syntax.DID) string {
		return func(repo syntax.DID) string { return "/" + nsid + "?repo=" + repo.String() + query }
	}
	var routes []repoRoute
	add := func(name, method string, handler func(*Xrpc) http.HandlerFunc, target func(syntax.DID) string, body func(syntax.DID) map[string]any) {
		routes = append(routes, repoRoute{name, handler, method, target, body})
	}
	pipeline := map[string]any{"pipeline": "3lzzzzzzzzzzz"}
	webhook := map[string]any{"webhook": "1"}
	for _, r := range []struct {
		nsid    string
		handler func(*Xrpc) http.HandlerFunc
		fields  map[string]any
	}{
		{org_tangled.CiApprovePipelineNSID, func(x *Xrpc) http.HandlerFunc { return x.handleOrgTangledCiApprovePipeline }, pipeline},
		{org_tangled.CiCancelPipelineNSID, func(x *Xrpc) http.HandlerFunc { return x.handleOrgTangledCiCancelPipeline }, pipeline},
		{org_tangled.CiRetryPipelineNSID, func(x *Xrpc) http.HandlerFunc { return x.handleOrgTangledCiRetryPipeline }, pipeline},
		{org_tangled.SecretAddSecretNSID, func(x *Xrpc) http.HandlerFunc { return x.handleOrgTangledSecretAddSecret }, map[string]any{"key": "KEY", "value": "v"}},
		{org_tangled.SecretRemoveSecretNSID, func(x *Xrpc) http.HandlerFunc { return x.handleOrgTangledSecretRemoveSecret }, map[string]any{"key": "KEY"}},
		{org_tangled.WebhookCreateWebhookNSID, func(x *Xrpc) http.HandlerFunc { return x.WebhookCreate }, map[string]any{"url": "https://example.com/hook", "events": []string{"push"}}},
		{org_tangled.WebhookUpdateWebhookNSID, func(x *Xrpc) http.HandlerFunc { return x.WebhookUpdate }, webhook},
		{org_tangled.WebhookDeleteWebhookNSID, func(x *Xrpc) http.HandlerFunc { return x.WebhookDelete }, webhook},
		{org_tangled.WebhookRetryWebhookDeliveryNSID, func(x *Xrpc) http.HandlerFunc { return x.WebhookRetryDelivery }, map[string]any{"webhook": "1", "delivery": "1"}},
	} {
		target, body := post(r.nsid, r.fields)
		add(r.nsid, http.MethodPost, r.handler, target, body)
	}
	manual := func(repo syntax.DID) map[string]any {
		var body map[string]any
		json.Unmarshal(triggerInput(repo), &body)
		return body
	}
	add("notifyEvent manual", http.MethodPost, func(x *Xrpc) http.HandlerFunc { return x.handleOrgTangledEventNotifyEvent }, func(syntax.DID) string { return "/" + org_tangled.EventNotifyEventNSID }, manual)
	add(org_tangled.SecretListSecretsNSID, http.MethodGet, func(x *Xrpc) http.HandlerFunc { return x.handleOrgTangledSecretListSecrets }, get(org_tangled.SecretListSecretsNSID, ""), nil)
	add(org_tangled.WebhookListWebhooksNSID, http.MethodGet, func(x *Xrpc) http.HandlerFunc { return x.WebhookList }, get(org_tangled.WebhookListWebhooksNSID, ""), nil)
	add(org_tangled.WebhookListWebhookDeliveriesNSID, http.MethodGet, func(x *Xrpc) http.HandlerFunc { return x.WebhookGetDeliveriesForWebhooks }, get(org_tangled.WebhookListWebhookDeliveriesNSID, "&webhooks=1"), nil)
	return routes
}

func (f *repoPrincipalFixture) answer(route repoRoute, actor, repo syntax.DID) string {
	var body []byte
	if route.body != nil {
		body, _ = json.Marshal(route.body(repo))
	}
	w := f.call(route.handler(f.x), route.method, route.target(repo), actor, body)
	return fmt.Sprintf("%d %v %s", w.Code, w.Header(), w.Body.String())
}

func TestAStrangerOnAPrivateRepoGetsWhatAMissingRepoGets(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	const stranger, ghost = syntax.DID("did:plc:stranger"), syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
	routes := repoRoutes()
	if len(routes) != 13 {
		t.Fatalf("%d routes, want 13", len(routes))
	}
	for _, route := range routes {
		want := f.answer(route, stranger, ghost)
		if got := f.answer(route, stranger, f.repoDid); got != want {
			t.Errorf("%s: a stranger on a private repo got %s, a missing repo gets %s", route.name, got, want)
		}
	}
}

func TestAStrangerOnAPublicRepoIsStillRefused(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	for _, route := range repoRoutes() {
		if got := f.answer(route, "did:plc:stranger", f.repoDid); got[:3] != "403" {
			t.Errorf("%s: a stranger on a public repo got %s, want a 403", route.name, got)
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
