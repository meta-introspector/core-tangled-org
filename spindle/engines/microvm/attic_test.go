//go:build linux

package microvm

import (
	"context"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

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

	got, _, err := e.operatorReadURLs(wf)
	if err != nil {
		t.Fatal(err)
	}
	if want := []string{"https://cnix.example"}; !slices.Equal(got, want) {
		t.Fatalf("read urls without attic = %q, want %q", got, want)
	}

	e.cfg.NixCache.AtticURL = "https://attic.example"
	got, _, err = e.operatorReadURLs(wf)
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
		urls, _, err := e.operatorReadURLs(&models.Workflow{NixCache: atticTestGrant(cache)})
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

func TestToplevelCheckGivesUpOnAHangingAttic(t *testing.T) {
	release := make(chan struct{})
	hang := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-release:
		case <-r.Context().Done():
		}
	}))
	t.Cleanup(hang.Close)
	t.Cleanup(func() { close(release) })
	old := toplevelProbeTimeout
	toplevelProbeTimeout = 50 * time.Millisecond
	t.Cleanup(func() { toplevelProbeTimeout = old })

	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.AtticURL = hang.URL
	urls, _, err := e.operatorReadURLs(&models.Workflow{NixCache: atticTestGrant("plc-a")})
	if err != nil {
		t.Fatal(err)
	}
	found := make(chan bool, 1)
	go func() {
		found <- e.anySubstituterHasPath(t.Context(), &workflowState{OperatorReadURLs: urls}, atticTestToplevel)
	}()
	select {
	case got := <-found:
		if got {
			t.Fatal("hanging attic reported the toplevel as present")
		}
	case <-time.After(5 * time.Second):
		t.Fatal("toplevel check still waiting on a hanging attic")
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
	urls, _, err := e.operatorReadURLs(&models.Workflow{NixCache: atticTestGrant("plc-a")})
	if err != nil {
		t.Fatal(err)
	}
	if got := cacheURLForLog(urls[len(urls)-1]); strings.Contains(got, "plc-a-pull") {
		t.Fatalf("log url %q has the pull token", got)
	}
}

type recordingQuotaStore struct {
	*mockQuotaStore
	mu   sync.Mutex
	uses map[string][]string
}

func (r *recordingQuotaStore) RecordNixUse(_ context.Context, cache string, hashes []string) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.uses == nil {
		r.uses = map[string][]string{}
	}
	r.uses[cache] = append(r.uses[cache], hashes...)
	return nil
}

func (r *recordingQuotaStore) used(cache string) []string {
	r.mu.Lock()
	defer r.mu.Unlock()
	return slices.Clone(r.uses[cache])
}

func narinfoServer(t *testing.T, status int) *httptest.Server {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(status)
	}))
	t.Cleanup(srv.Close)
	return srv
}

func getNarinfo(t *testing.T, upstreams []SubstituterUpstream, hash string) int {
	t.Helper()
	req := httptest.NewRequest(http.MethodGet, "http://guest/"+hash+".narinfo", nil)
	rec := httptest.NewRecorder()
	cacheProxyHandler(upstreams, slog.Default()).ServeHTTP(rec, req)
	return rec.Code
}

func atticUseFixture(t *testing.T, atticStatus int) (*Engine, *recordingQuotaStore, *workflowState, []SubstituterUpstream) {
	t.Helper()
	attic := narinfoServer(t, atticStatus)
	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.AtticURL = attic.URL
	wf := &models.Workflow{NixCache: atticTestGrant("plc-a")}
	store := &recordingQuotaStore{mockQuotaStore: newMockQuotaStore(true, "")}
	state := &workflowState{QuotaStore: store}
	var err error
	if state.OperatorReadURLs, state.AtticReadURL, err = e.operatorReadURLs(wf); err != nil {
		t.Fatal(err)
	}
	state.NixUse = e.newNixUseBatcher(wf, state.QuotaStore, slog.Default())
	if state.NixUse == nil {
		t.Fatal("no batcher for a run with an attic cache and a recording store")
	}
	upstreams, err := BuildSubstituterUpstreams(state.OperatorReadURLs, nil)
	if err != nil {
		t.Fatal(err)
	}
	trackAtticUse(upstreams, state.AtticReadURL, state.NixUse)
	return e, store, state, upstreams
}

func TestAtticNarinfoHitsAreReportedAtTeardown(t *testing.T) {
	for _, tt := range []struct {
		status int
		want   []string
	}{
		{http.StatusOK, []string{atticTestHash}},
		{http.StatusNotFound, nil},
	} {
		_, store, state, upstreams := atticUseFixture(t, tt.status)
		for range 2 {
			if code := getNarinfo(t, upstreams, atticTestHash); code != tt.status {
				t.Fatalf("status = %d, want %d", code, tt.status)
			}
		}
		if got := store.used("plc-a"); len(got) != 0 {
			t.Fatalf("reported before teardown: %v", got)
		}
		if err := closeIO(&state.NixUse); err != nil {
			t.Fatal(err)
		}
		if got := store.used("plc-a"); !slices.Equal(got, tt.want) {
			t.Fatalf("status %d: reported %v, want %v", tt.status, got, tt.want)
		}
	}
}

func TestOperatorAndGuardedHitsAreNotReported(t *testing.T) {
	operator := narinfoServer(t, http.StatusOK)
	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.ReadURLs = []string{operator.URL}
	e.cfg.NixCache.AtticURL = "https://attic.example"
	wf := &models.Workflow{NixCache: atticTestGrant("plc-a")}
	store := &recordingQuotaStore{mockQuotaStore: newMockQuotaStore(true, "")}
	batcher := e.newNixUseBatcher(wf, store, slog.Default())
	operatorURLs, atticURL, err := e.operatorReadURLs(wf)
	if err != nil {
		t.Fatal(err)
	}
	upstreams, err := BuildSubstituterUpstreams(operatorURLs, []string{"https://attic.example/plc-a"})
	if err != nil {
		t.Fatal(err)
	}
	trackAtticUse(upstreams, atticURL, batcher)
	for _, u := range upstreams {
		if tracked := u.onHit != nil; tracked != (u.url.String() == atticURL) {
			t.Fatalf("upstream %s tracked = %v", cacheURLForLog(u.url.String()), tracked)
		}
	}

	if code := getNarinfo(t, upstreams[:1], atticTestHash); code != http.StatusOK {
		t.Fatalf("status = %d, want 200", code)
	}
	batcher.Close()
	if got := store.used("plc-a"); len(got) != 0 {
		t.Fatalf("reported %v for an operator cache hit", got)
	}
}

func TestToplevelFoundInAtticIsReported(t *testing.T) {
	e, store, state, _ := atticUseFixture(t, http.StatusOK)

	if !e.anySubstituterHasPath(t.Context(), state, atticTestToplevel) {
		t.Fatal("toplevel not found")
	}
	closeIO(&state.NixUse)
	if got, want := store.used("plc-a"), []string{atticTestHash}; !slices.Equal(got, want) {
		t.Fatalf("reported %v, want %v", got, want)
	}
}

func TestNoBatcherWithoutARecordingStoreOrAtticCache(t *testing.T) {
	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.AtticURL = "https://attic.example"
	wf := &models.Workflow{NixCache: atticTestGrant("plc-a")}
	if b := e.newNixUseBatcher(wf, newMockQuotaStore(true, ""), slog.Default()); b != nil {
		t.Fatal("batcher for a store that cannot record")
	}
	store := &recordingQuotaStore{mockQuotaStore: newMockQuotaStore(true, "")}
	if b := e.newNixUseBatcher(&models.Workflow{}, store, slog.Default()); b != nil {
		t.Fatal("batcher for a run without an attic cache")
	}
}
