//go:build linux

package microvm

import (
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync"
	"testing"

	"tangled.org/core/spindle/models"
)

const (
	atticTestHash     = "0123456789abcdfghijklmnpqrsvwxyz"
	atticTestToplevel = "/nix/store/" + atticTestHash + "-nixos-system"
)

func atticTestGrant(cache string) *models.NixCacheGrant {
	return &models.NixCacheGrant{Cache: cache, PublicKey: cache + ":pub", PullToken: cache + "-pull", PushToken: cache + "-push"}
}

type atticRequest struct {
	path     string
	user     string
	password string
}

func fakeAtticRead(t *testing.T) (*httptest.Server, func() []atticRequest) {
	t.Helper()
	var mu sync.Mutex
	var seen []atticRequest
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		user, password, _ := r.BasicAuth()
		mu.Lock()
		seen = append(seen, atticRequest{r.URL.Path, user, password})
		mu.Unlock()
	}))
	t.Cleanup(srv.Close)
	return srv, func() []atticRequest {
		mu.Lock()
		defer mu.Unlock()
		return slices.Clone(seen)
	}
}

func TestOperatorReadURLsAddTheRunsAtticCache(t *testing.T) {
	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.ReadURLs = []string{"https://cnix.example"}
	wf := &models.Workflow{NixCache: atticTestGrant("plc-a")}

	got, err := e.operatorReadURLs(wf)
	if err != nil {
		t.Fatal(err)
	}
	if want := []string{"https://cnix.example"}; !slices.Equal(got, want) {
		t.Fatalf("read urls without attic = %q, want %q", got, want)
	}

	e.cfg.NixCache.AtticURL = "https://attic.example"
	got, err = e.operatorReadURLs(wf)
	if err != nil {
		t.Fatal(err)
	}
	if want := []string{"https://cnix.example", "https://x:plc-a-pull@attic.example/plc-a"}; !slices.Equal(got, want) {
		t.Fatalf("read urls = %q, want %q", got, want)
	}
}

func TestToplevelCheckAsksOnlyTheRunsOwnAtticCache(t *testing.T) {
	attic, seen := fakeAtticRead(t)
	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.AtticURL = attic.URL

	for _, cache := range []string{"plc-a", "plc-b"} {
		urls, err := e.operatorReadURLs(&models.Workflow{NixCache: atticTestGrant(cache)})
		if err != nil {
			t.Fatal(err)
		}
		if !e.anySubstituterHasPath(t.Context(), &workflowState{OperatorReadURLs: urls}, atticTestToplevel) {
			t.Fatalf("%s: toplevel not found in its attic cache", cache)
		}
	}
	want := []atticRequest{
		{"/plc-a/" + atticTestHash + ".narinfo", "x", "plc-a-pull"},
		{"/plc-b/" + atticTestHash + ".narinfo", "x", "plc-b-pull"},
	}
	if got := seen(); !slices.Equal(got, want) {
		t.Fatalf("attic saw %v, want %v", got, want)
	}
}

func TestGuestTrustsOperatorKeysAndTheRunsCacheKey(t *testing.T) {
	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.TrustedPublicKeys = []string{"operator:key"}
	e.cfg.NixCache.AtticURL = "https://attic.example"
	state := &workflowState{SubstituterTrustedPublicKeys: []string{"workflow:key"}}

	got := e.guestTrustedPublicKeys(&models.Workflow{NixCache: atticTestGrant("plc-a")}, state)
	if want := []string{"operator:key", "plc-a:pub", "workflow:key"}; !slices.Equal(got, want) {
		t.Fatalf("trusted keys = %q, want %q", got, want)
	}
	got = e.guestTrustedPublicKeys(&models.Workflow{}, state)
	if want := []string{"operator:key", "workflow:key"}; !slices.Equal(got, want) {
		t.Fatalf("trusted keys without a grant = %q, want %q", got, want)
	}
	for _, key := range got {
		if strings.Contains(key, "pull") || strings.Contains(key, "push") {
			t.Fatalf("key %q carries a token", key)
		}
	}
}

func TestAtticReadURLTokenIsRedactedInLogs(t *testing.T) {
	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.AtticURL = "https://attic.example"
	urls, err := e.operatorReadURLs(&models.Workflow{NixCache: atticTestGrant("plc-a")})
	if err != nil {
		t.Fatal(err)
	}
	if got := cacheURLForLog(urls[len(urls)-1]); strings.Contains(got, "plc-a-pull") {
		t.Fatalf("log url %q has the pull token", got)
	}
}
