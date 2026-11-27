package repoaccess

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

type projectOnRefresh struct {
	d     *db.DB
	repos map[syntax.DID]db.Repo
	actor syntax.DID
}

func (p projectOnRefresh) RefreshRepo(_ context.Context, did syntax.DID) error {
	if err := p.d.ConfirmPublicRepo(p.repos[did]); err != nil {
		return err
	}
	return p.d.AddKnotCollaborator(did, p.actor)
}

// the knot holds each manifest until all four are asked. one at a time would take 8 seconds
func TestCollaboratorsOnOneKnotDontWaitOnEachOther(t *testing.T) {
	const n = 4
	d, _ := projectedTestRepo(t)
	srv := config.Server{Hostname: "spindle.test", Admission: config.AdmissionOpen}
	dir := identity.NewMockDirectory()
	actor, owner := syntax.DID("did:plc:collab"), syntax.DID("did:plc:owner")
	repos := map[syntax.DID]db.Repo{}
	for i := range n {
		did := syntax.DID(fmt.Sprintf("did:plc:unprojected%d", i))
		dir.Insert(identity.Identity{DID: did, Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: "https://shared.test"}}})
		repo := db.Repo{Knot: "shared.test", Owner: owner, Rkey: syntax.RecordKey(fmt.Sprintf("r%d", i)), RepoDid: did}
		if err := d.AddRepo(repo); err != nil {
			t.Fatal(err)
		}
		repos[did] = repo
	}
	var asked atomic.Int32
	everyone := make(chan struct{})
	var once sync.Once
	client := &http.Client{Transport: laneTransport(func(r *http.Request) (*http.Response, error) {
		w := httptest.NewRecorder()
		if strings.Contains(r.URL.RawQuery, org_tangled.RepoManifestNSID) {
			if asked.Add(1) == n {
				once.Do(func() { close(everyone) })
			}
			select {
			case <-everyone:
			case <-time.After(2 * time.Second):
			}
			spindle, name := srv.Did().String(), repos[syntax.DID(r.URL.Query().Get("repo"))].Rkey.String()
			json.NewEncoder(w).Encode(map[string]any{"value": org_tangled.RepoManifest{Spindle: &spindle, Declaration: &org_tangled.RepoManifest_Declaration{Owner: owner.String(), Name: name}}})
			return w.Result(), nil
		}
		json.NewEncoder(w).Encode(map[string]any{"cid": "bafy", "value": map[string]string{}})
		return w.Result(), nil
	})}
	a := New(d, knotclient.New(dir, client, false), srv, projectOnRefresh{d: d, repos: repos, actor: actor}, nil)
	start := time.Now()
	errs := make([]error, 0, n)
	var mu sync.Mutex
	var wg sync.WaitGroup
	for did := range repos {
		wg.Go(func() {
			_, err := a.authority(context.Background(), did, actor, true)
			mu.Lock()
			errs = append(errs, err)
			mu.Unlock()
		})
	}
	wg.Wait()
	if took := time.Since(start); took > 3*time.Second {
		t.Fatalf("%d collaborators on one knot took %v: %v", n, took, errs)
	}
	for _, err := range errs {
		if err != nil {
			t.Fatalf("a collaborator on one knot was refused: %v", errs)
		}
	}
}
