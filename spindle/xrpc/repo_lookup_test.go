package xrpc

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
)

type fakeRefresher struct {
	calls int
	err   error
	do    func()
}

func (f *fakeRefresher) RefreshRepo(context.Context, syntax.DID) error {
	f.calls++
	if f.do != nil {
		f.do()
	}
	return f.err
}

func TestRefreshRequiresPublicProof(t *testing.T) {
	const did = syntax.DID("did:plc:newrepo")
	const owner = syntax.DID("did:plc:owner")
	for _, test := range []struct {
		name          string
		down, private bool
		refreshErr    error
		calls, code   int
	}{
		{"public", false, false, nil, 1, http.StatusOK},
		{"refresh failed", false, false, errors.New("refresh failed"), 1, http.StatusNotFound},
		{"unable to prove visibility", true, false, nil, 0, http.StatusNotFound},
		{"undeclared private", false, true, nil, 0, http.StatusNotFound},
	} {
		t.Run(test.name, func(t *testing.T) {
			d, _ := newTestXrpcDB(t)
			knot, knots := newFakeSecretsKnot(t, owner, did)
			knot.down = test.down
			knot.private = func(syntax.DID) bool { return test.private }
			refresh := &fakeRefresher{err: test.refreshErr, do: func() {
				if test.refreshErr == nil {
					addTestPublicRepo(t, d, db.Repo{RepoDid: did, Owner: owner, Knot: "knot.test", Rkey: "repo"})
				}
			}}
			x := &testXrpc{Db: d, Knots: knots, Repos: refresh}
			rec := httptest.NewRecorder()
			x.WebhookList(rec, withActor(httptest.NewRequest(http.MethodGet, "/"+org_tangled.WebhookListWebhooksNSID+"?repo="+did.String(), nil), owner))
			if refresh.calls != test.calls || rec.Code != test.code {
				t.Fatalf("refreshes %d, response %d %q; want %d, %d", refresh.calls, rec.Code, rec.Body, test.calls, test.code)
			}
		})
	}
}

type blockingRefresher struct {
	running chan<- struct{}
	release <-chan struct{}
}

func (b blockingRefresher) RefreshRepo(context.Context, syntax.DID) error {
	b.running <- struct{}{}
	<-b.release
	return nil
}

func TestLegacyPublicRepoServesItsFirstRequest(t *testing.T) {
	d, _ := newTestXrpcDB(t)
	const did, owner = syntax.DID("did:plc:legacy"), syntax.DID("did:plc:owner")
	repo := db.Repo{RepoDid: did, Owner: owner, Rkey: "repo", Knot: "knot.test"}
	if err := d.AddRepo(repo); err != nil {
		t.Fatal(err)
	}
	_, knots := newFakeSecretsKnot(t, owner, did)
	refresher := &fakeRefresher{do: func() {
		if err := d.ConfirmPublicRepo(repo); err != nil {
			t.Fatal(err)
		}
	}}
	x := &testXrpc{Db: d, Knots: knots, Repos: refresher}
	router := x.Router()
	for range 2 {
		result := httptest.NewRecorder()
		req := httptest.NewRequest(http.MethodGet, "/"+org_tangled.CiQueryPipelinesNSID+"?repo="+did.String(), nil)
		router.ServeHTTP(result, req)
		if result.Code != http.StatusOK {
			t.Fatalf("legacy public repo: %d %s", result.Code, result.Body)
		}
	}
	if refresher.calls != 1 {
		t.Fatalf("refreshes = %d, want 1", refresher.calls)
	}
}
