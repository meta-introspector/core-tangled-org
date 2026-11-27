package xrpc

import (
	"bytes"
	"context"
	"encoding/json"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"net/http"
	"net/http/httptest"
	"sync"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"testing"
	"time"
)

func TestAnonymousFirstContactsDoNotUseDeclareSlots(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	const first, second, sameHost, declare = syntax.DID("did:plc:first"), syntax.DID("did:plc:second"), syntax.DID("did:plc:samehost"), syntax.DID("did:plc:declare")
	dir := &anonymousDirectory{MockDirectory: identity.NewMockDirectory(), purges: make(chan string, 8)}
	for did, host := range map[syntax.DID]string{first: "first.test", second: "second.test", sameHost: "first.test", declare: "owner.test"} {
		dir.Insert(identity.Identity{DID: did, Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: "https://" + host}}})
	}
	entering := make(chan syntax.DID, 4)
	release := make(chan struct{})
	var work sync.WaitGroup
	defer func() { close(release); work.Wait() }()
	manifest := org_tangled.RepoManifest{Spindle: new(bannedTestAudience), Declaration: &org_tangled.RepoManifest_Declaration{Owner: f.ownerDid.String(), Name: "repo"}}
	client := &http.Client{Transport: knotTestTransport(func(r *http.Request) (*http.Response, error) {
		did := syntax.DID(r.URL.Query().Get("repo"))
		if did != declare {
			entering <- did
			select {
			case <-release:
			case <-r.Context().Done():
				return nil, r.Context().Err()
			}
		}
		w := httptest.NewRecorder()
		if did == declare {
			json.NewEncoder(w).Encode(map[string]any{"value": manifest})
		} else {
			w.WriteHeader(http.StatusNotFound)
		}
		return w.Result(), nil
	})}
	f.x.Knots = knotclient.New(dir, client, false)
	f.x.Repos = &fakeRefresher{}
	router, sign := routerAs(t, f, f.ownerDid)
	read := func(did syntax.DID) int {
		r := httptest.NewRequest(http.MethodGet, "/"+org_tangled.CiQueryPipelinesNSID+"?repo="+did.String(), nil)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		return w.Code
	}
	launch := func(did syntax.DID) <-chan int {
		done := make(chan int, 1)
		work.Add(1)
		go func() { defer work.Done(); done <- read(did) }()
		return done
	}
	wait := func(did syntax.DID) {
		t.Helper()
		select {
		case got := <-entering:
			if got != did {
				t.Fatalf("got %s, want %s", got, did)
			}
		case <-time.After(time.Second):
			t.Fatal("anonymous lookup did not start")
		}
	}
	launch(first)
	wait(first)
	denied := launch(sameHost)
	select {
	case got := <-entering:
		t.Fatalf("same-host lookup reached knot: %s", got)
	case code := <-denied:
		if code != http.StatusNotFound {
			t.Fatalf("same-host lookup: %d", code)
		}
	case <-time.After(time.Second):
		t.Fatal("same-host lookup did not refuse promptly")
	}
	launch(second)
	wait(second)
	select {
	case did := <-dir.purges:
		t.Fatalf("anonymous lookup purged %s", did)
	default:
	}

	body, _ := json.Marshal(org_tangled.CiDeclareRepo_Input{Repo: declare.String()})
	r := httptest.NewRequest(http.MethodPost, "/"+org_tangled.CiDeclareRepoNSID, bytes.NewReader(body))
	r.Header.Set("Authorization", "Bearer "+sign(org_tangled.CiDeclareRepoNSID))
	w := httptest.NewRecorder()
	router.ServeHTTP(w, r)
	if w.Code != http.StatusOK {
		t.Errorf("declare behind anonymous work: %d %s", w.Code, w.Body)
	}
}

type anonymousDirectory struct {
	*identity.MockDirectory
	purges chan string
}

func (d *anonymousDirectory) Purge(ctx context.Context, id syntax.AtIdentifier) error {
	d.purges <- id.String()
	return d.MockDirectory.Purge(ctx, id)
}
