package spindle

import (
	"context"
	"net/http"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"tangled.org/core/api/org_tangled"
)

// two refreshes of a public repo spindle doesn't know yet. the first must not return while
// the second is still writing the repo, or it answers as if the repo were missing
func TestRefreshesOfOneRepoShareOneResult(t *testing.T) {
	m := newAccessScenario(t)
	ctx := context.Background()
	owner := m.facts(accessRepoB).owner
	m.setPublicManifest(accessRepoB, owner, "did:web:other-spindle.example")
	m.deliver(t, len(m.feed)-1)
	m.setPublicManifest(accessRepoB, owner, m.env.spindleDid())
	m.feed = nil

	var manifests, listings atomic.Int32
	firstManifest, firstListing := make(chan struct{}), make(chan struct{})
	listing := make(chan struct{}, 1)
	m.knotHook = func(r *http.Request) {
		q := r.URL.Query()
		switch {
		case q.Get("repo") != accessRepoB.String():
		case strings.HasSuffix(r.URL.Path, "getRecord") && q.Get("collection") == org_tangled.RepoManifestNSID:
			if manifests.Add(1) == 1 {
				<-firstManifest
			}
		case strings.HasSuffix(r.URL.Path, "listRecords") && q.Get("collection") == org_tangled.GraphCollaboratorNSID:
			if listings.Add(1) == 1 {
				listing <- struct{}{}
				<-firstListing
			}
		}
	}
	results := make(chan error, 2)
	refresh := func() {
		err := m.env.s.RefreshRepo(ctx, accessRepoB)
		if err == nil {
			_, err = m.env.s.db.PublicRepo(ctx, accessRepoB)
		}
		results <- err
	}
	go refresh()
	for manifests.Load() == 0 {
		time.Sleep(time.Millisecond)
	}
	go refresh()
	// the second refresh registers the repo, then stalls on its collaborators. wait for that first
	select {
	case <-listing:
	case <-time.After(500 * time.Millisecond):
	}
	close(firstManifest)
	var errs []error
	select {
	case err := <-results:
		errs = append(errs, err)
	case <-time.After(500 * time.Millisecond):
	}
	close(firstListing)
	for len(errs) < 2 {
		errs = append(errs, <-results)
	}
	for _, err := range errs {
		if err != nil {
			t.Fatalf("a refresh returned before the repo was public: %v", err)
		}
	}
}
