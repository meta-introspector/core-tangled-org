package repoaccess

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"sync"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

type laneTransport func(*http.Request) (*http.Response, error)

func (f laneTransport) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }

func TestAnonymousTarpitDoesNotStarvePrivateAuthority(t *testing.T) {
	d, repo := projectedTestRepo(t)
	if err := d.SetRepoPrivate(repo.RepoDid, true); err != nil {
		t.Fatal(err)
	}
	if err := d.DeclareRepo(repo.RepoDid, repo.Owner); err != nil {
		t.Fatal(err)
	}
	srv := config.Server{Hostname: "spindle.test", Admission: config.AdmissionOpen}
	dir := identity.NewMockDirectory()
	put := func(did syntax.DID, host string) {
		dir.Insert(identity.Identity{DID: did, Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: "https://" + host}}})
	}
	put(repo.RepoDid, "fast.test")
	entered, done := make(chan struct{}, 32), make(chan struct{}, 32)
	release := make(chan struct{})
	var wg sync.WaitGroup
	defer func() { close(release); wg.Wait() }()
	client := &http.Client{Transport: laneTransport(func(r *http.Request) (*http.Response, error) {
		if r.URL.Host == "slow.test" {
			entered <- struct{}{}
			select {
			case <-release:
			case <-r.Context().Done():
				return nil, r.Context().Err()
			}
		}
		w := httptest.NewRecorder()
		private, spindle := "private", srv.Did().String()
		json.NewEncoder(w).Encode(map[string]any{"value": org_tangled.RepoManifest{Visibility: &private, Spindle: &spindle, Declaration: &org_tangled.RepoManifest_Declaration{Owner: repo.Owner.String(), Name: "repo"}}})
		return w.Result(), nil
	})}
	a := New(d, knotclient.New(dir, client, false), srv, nil, nil)
	for i := range 32 {
		did := syntax.DID(fmt.Sprintf("did:plc:slow%d", i))
		put(did, "slow.test")
		if err := d.AddRepo(db.Repo{Knot: "slow.test", Owner: repo.Owner, Rkey: syntax.RecordKey(fmt.Sprintf("slow%d", i)), RepoDid: did}); err != nil {
			t.Fatal(err)
		}
		wg.Add(1)
		go func() {
			defer wg.Done()
			_, _ = a.Read(context.Background(), did, Principal{}, org_tangled.CiQueryPipelinesNSID)
			done <- struct{}{}
		}()
	}
	deadline := time.After(3 * time.Second)
	for range 32 {
		select {
		case <-entered:
		case <-done:
		case <-deadline:
			t.Fatal("anonymous pressure not staged")
		}
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	for _, ctx := range []context.Context{ctx, WithRenewal(ctx)} {
		if _, err := a.authority(ctx, repo.RepoDid, repo.Owner, true); err != nil {
			t.Fatalf("other knot starved: %v", err)
		}
	}
}
