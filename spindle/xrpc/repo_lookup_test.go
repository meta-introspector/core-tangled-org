package xrpc

import (
	"context"
	"errors"
	"log/slog"
	"net/http/httptest"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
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

func TestAuthorizeRepoPrincipalEnrollsAnUnknownRepoOnDemand(t *testing.T) {
	const repoDid, owner = syntax.DID("did:plc:newrepo"), syntax.DID("did:plc:newowner")

	tests := map[string]struct {
		knotKnowsIt  bool
		refreshErr   error
		noRefresher  bool
		wantTag      string
		wantRefreshs int
	}{
		"knot knows the repo":     {knotKnowsIt: true, wantRefreshs: 1},
		"knot doesn't serve it":   {wantTag: "RepoNotFound", wantRefreshs: 1},
		"repo names no knot":      {refreshErr: knotclient.ErrNoKnot, wantTag: "RepoNotFound", wantRefreshs: 1},
		"knot can't be reached":   {refreshErr: errors.New("down"), wantTag: "Generic", wantRefreshs: 1},
		"no refresher configured": {noRefresher: true, wantTag: "RepoNotFound"},
	}
	for name, tt := range tests {
		t.Run(name, func(t *testing.T) {
			d, e := newTestXrpcDB(t)
			refresher := &fakeRefresher{err: tt.refreshErr}
			if tt.knotKnowsIt {
				refresher.do = func() {
					if err := d.AddRepo(db.Repo{Knot: "knot.test", Owner: owner, Rkey: "new", RepoDid: repoDid}); err != nil {
						t.Error(err)
					}
					if err := e.AddRepo(owner.String(), rbac.ThisServer, repoDid.String()); err != nil {
						t.Error(err)
					}
				}
			}
			x := &Xrpc{Logger: slog.Default(), Db: d, Enforcer: e}
			if !tt.noRefresher {
				x.Repos = refresher
			}
			r := httptest.NewRequest("POST", "/", nil)
			r = r.WithContext(context.WithValue(r.Context(), ActorDid, owner))

			xerr, ok := x.authorizeRepoPrincipal(r, repoDid, x.settingsCheck)
			if ok != (tt.wantTag == "") || xerr.Tag != tt.wantTag {
				t.Fatalf("authorize = %+v, %v; want tag %q", xerr, ok, tt.wantTag)
			}
			if refresher.calls != tt.wantRefreshs {
				t.Fatalf("refresher called %d times, want %d", refresher.calls, tt.wantRefreshs)
			}
		})
	}
}

func TestAuthorizeRepoPrincipalSkipsTheKnotForKnownRepos(t *testing.T) {
	const repoDid, owner = syntax.DID("did:plc:knownrepo"), syntax.DID("did:plc:knownowner")
	d, e := newTestXrpcDB(t)
	if err := d.AddRepo(db.Repo{Knot: "knot.test", Owner: owner, Rkey: "known", RepoDid: repoDid}); err != nil {
		t.Fatal(err)
	}
	if err := e.AddRepo(owner.String(), rbac.ThisServer, repoDid.String()); err != nil {
		t.Fatal(err)
	}
	refresher := &fakeRefresher{}
	x := &Xrpc{Logger: slog.Default(), Db: d, Enforcer: e, Repos: refresher}
	r := httptest.NewRequest("POST", "/", nil)
	r = r.WithContext(context.WithValue(r.Context(), ActorDid, owner))

	if xerr, ok := x.authorizeRepoPrincipal(r, repoDid, x.settingsCheck); !ok {
		t.Fatalf("authorize = %+v", xerr)
	}
	if refresher.calls != 0 {
		t.Fatalf("known repo cost %d knot lookups", refresher.calls)
	}
}

func TestUnknownReposAreOnlyAskedAboutOncePerMinute(t *testing.T) {
	const repoDid, actor = syntax.DID("did:plc:madeup"), syntax.DID("did:plc:caller")
	d, e := newTestXrpcDB(t)
	refresher := &fakeRefresher{}
	x := &Xrpc{Logger: slog.Default(), Db: d, Enforcer: e, Repos: refresher}
	r := httptest.NewRequest("POST", "/", nil)
	r = r.WithContext(context.WithValue(r.Context(), ActorDid, actor))

	for range 3 {
		if xerr, ok := x.authorizeRepoPrincipal(r, repoDid, x.pushCheck); ok || xerr.Tag != "RepoNotFound" {
			t.Fatalf("authorize = %+v, %v", xerr, ok)
		}
	}
	if refresher.calls != 1 {
		t.Fatalf("an unknown repo cost %d knot lookups, want 1", refresher.calls)
	}
}
