//go:build linux

package microvm

import (
	"context"
	"encoding/json"
	"errors"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"

	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/quota"
)

const (
	validQuotaNarinfo     = "StorePath: /nix/store/00000000000000000000000000000000-abc\nURL: nar/abc.nar.xz\nNarHash: sha256:abc\nNarSize: 1000\n"
	validQuotaNarinfoPath = "/00000000000000000000000000000000.narinfo"
)

type mockQuotaStore struct {
	mu             sync.Mutex
	reserveCalls   []quota.ReserveRequest
	publishCalls   []string
	commitCalls    []string
	releaseCalls   []string
	allowed        bool
	reason         string
	beginCommitErr error
	releaseErr     error

	ReserveFunc     func(ctx context.Context, req quota.ReserveRequest) (quota.Reservation, error)
	BeginCommitFunc func(ctx context.Context, reservationID string) error
	CommitFunc      func(ctx context.Context, reservationID string) error
}

func newMockQuotaStore(allowed bool, reason string) *mockQuotaStore {
	return &mockQuotaStore{
		allowed: allowed,
		reason:  reason,
	}
}

func (m *mockQuotaStore) Reserve(ctx context.Context, req quota.ReserveRequest) (quota.Reservation, error) {
	m.mu.Lock()
	if m.ReserveFunc != nil {
		f := m.ReserveFunc
		m.mu.Unlock()
		return f(ctx, req)
	}
	defer m.mu.Unlock()
	m.reserveCalls = append(m.reserveCalls, req)
	if err := ctx.Err(); err != nil {
		return quota.Reservation{}, err
	}
	if m.allowed {
		return quota.Reservation{
			ID:      "res-abc",
			Allowed: true,
			Reason:  quota.ReasonWithinLimit,
		}, nil
	}
	return quota.Reservation{
		ID:      "",
		Allowed: false,
		Reason:  m.reason,
	}, nil
}

func (m *mockQuotaStore) BeginCommit(ctx context.Context, reservationID string) error {
	m.mu.Lock()
	if m.BeginCommitFunc != nil {
		f := m.BeginCommitFunc
		m.mu.Unlock()
		return f(ctx, reservationID)
	}
	defer m.mu.Unlock()
	m.publishCalls = append(m.publishCalls, reservationID)
	if err := ctx.Err(); err != nil {
		return err
	}
	return m.beginCommitErr
}

func (m *mockQuotaStore) Commit(ctx context.Context, reservationID string) error {
	m.mu.Lock()
	if m.CommitFunc != nil {
		f := m.CommitFunc
		m.mu.Unlock()
		return f(ctx, reservationID)
	}
	defer m.mu.Unlock()
	m.commitCalls = append(m.commitCalls, reservationID)
	return nil
}

func (m *mockQuotaStore) Release(ctx context.Context, reservationID string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.releaseCalls = append(m.releaseCalls, reservationID)
	return m.releaseErr
}

func TestQuotaNoBackendPublicationBeforeNarinfo(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	var httpCalled bool
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		httpCalled = true
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("some-nar-data"))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}
	if httpCalled {
		t.Fatal("http target was called before narinfo upload")
	}
}

func TestQuotaStagingBytesAreBounded(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")
	backend := newHTTPUploadProxyBackend(&url.URL{Scheme: "http", Host: "127.0.0.1:1"}, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", "http://127.0.0.1:1", slog.Default(), nil)
	sw := wrapper.(*stagingWrapper)
	sw.maxStagedBytes = 5

	rec := httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, "/nar/a.nar", strings.NewReader("four")))
	if rec.Code != http.StatusOK {
		t.Fatalf("first upload status = %d, want 200", rec.Code)
	}

	rec = httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, "/nar/b.nar", strings.NewReader("two")))
	if rec.Code != http.StatusRequestEntityTooLarge {
		t.Fatalf("second upload status = %d, want 413", rec.Code)
	}
	if sw.stagedBytes != 4 {
		t.Fatalf("staged bytes = %d, want 4", sw.stagedBytes)
	}
}

func TestQuotaExactCompressedByteReservation(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	narData := "compressed-bytes"
	expectedSize := int64(len(narData))

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader(narData))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}

	store.mu.Lock()
	defer store.mu.Unlock()
	if len(store.reserveCalls) != 1 {
		t.Fatalf("expected 1 reserve call, got %d", len(store.reserveCalls))
	}
	if store.reserveCalls[0].Resources[quota.ResourceCacheStorageBytes] != expectedSize {
		t.Errorf("expected reserved size %d, got %d", expectedSize, store.reserveCalls[0].Resources[quota.ResourceCacheStorageBytes])
	}
	if store.reserveCalls[0].Key != "nar/abc.nar.xz" {
		t.Errorf("reservation key = %q, want canonical nar path", store.reserveCalls[0].Key)
	}
}

func TestQuotaPublishOrder(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	var mu sync.Mutex
	var order []string

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		defer mu.Unlock()
		order = append(order, r.URL.Path)
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}

	mu.Lock()
	defer mu.Unlock()
	if len(order) != 2 {
		t.Fatalf("expected 2 backend calls, got %d", len(order))
	}
	if order[0] != "/nar/abc.nar.xz" {
		t.Errorf("expected first call to be nar, got %q", order[0])
	}
	if order[1] != validQuotaNarinfoPath {
		t.Errorf("expected second call to be narinfo, got %q", order[1])
	}
}

func TestQuotaSkipReturnsSuccessAndCleansStaging(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(false, "user_limit")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("some-nar-data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}

	narPath := filepath.Join(staging, "nar/abc.nar.xz")
	if _, err := os.Stat(narPath); !errors.Is(err, os.ErrNotExist) {
		t.Error("staged nar file was not cleaned up after quota skip")
	}
}

func TestQuotaSuccessfulCommit(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}

	store.mu.Lock()
	defer store.mu.Unlock()
	if len(store.commitCalls) != 1 || store.commitCalls[0] != "res-abc" {
		t.Errorf("expected commit call with res-abc, got %v", store.commitCalls)
	}
}

func TestQuotaHTTPFailureRetention(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusForbidden)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	store.mu.Lock()
	if len(store.releaseCalls) != 1 || store.releaseCalls[0] != "res-abc" {
		store.mu.Unlock()
		t.Fatalf("HTTP refusal release calls: %v", store.releaseCalls)
	}
	store.mu.Unlock()
	sw := wrapper.(*stagingWrapper)
	sw.mu.Lock()
	defer sw.mu.Unlock()
	if len(sw.pendingCommits) != 0 {
		t.Errorf("pending commits = %v, want none", sw.pendingCommits)
	}
}

func TestQuotaUncertainFailureRetention(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hj, ok := w.(http.Hijacker)
		if ok {
			conn, _, _ := hj.Hijack()
			conn.Close()
		}
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	store.mu.Lock()
	if len(store.releaseCalls) != 0 {
		store.mu.Unlock()
		t.Errorf("expected 0 release calls on uncertain failure, got %v", store.releaseCalls)
	}
	store.mu.Unlock()
	sw := wrapper.(*stagingWrapper)
	sw.mu.Lock()
	defer sw.mu.Unlock()
	if len(sw.pendingCommits) != 1 || sw.pendingCommits[0] != "res-abc" {
		t.Errorf("pending commits = %v, want [res-abc] so the possibly published bytes stay charged", sw.pendingCommits)
	}
}

func TestQuotaIdentityPropagation(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-xyz", "repo-123", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}

	store.mu.Lock()
	defer store.mu.Unlock()
	if len(store.reserveCalls) != 1 {
		t.Fatalf("expected 1 reserve call, got %d", len(store.reserveCalls))
	}
	gotOwner := store.reserveCalls[0].Identity.OwnerDID
	gotRepo := store.reserveCalls[0].Identity.RepoDID
	if gotOwner != "owner-xyz" {
		t.Errorf("owner did not propagate: got %q, want owner-xyz", gotOwner)
	}
	if gotRepo != "repo-123" {
		t.Errorf("repo did not propagate: got %q, want repo-123", gotRepo)
	}
}

func TestQuotaTraversalAndSizeGuards(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/../../evil.nar.xz", strings.NewReader("evil"))
	wrapper.ServeHTTP(rec, req)
	if rec.Code == http.StatusOK {
		t.Error("expected traversal nar path to be blocked")
	}

	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, "/../evil.narinfo", strings.NewReader("evil"))
	wrapper.ServeHTTP(rec, req)
	if rec.Code == http.StatusOK {
		t.Error("expected traversal narinfo path to be blocked")
	}

	oversizedBody := strings.Repeat("a", maxNarinfoSize+10)
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(oversizedBody))
	wrapper.ServeHTTP(rec, req)
	if rec.Code == http.StatusOK {
		t.Error("expected oversized narinfo body to be blocked")
	}
}

func TestQuotaSecondStageFailure(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	var mu sync.Mutex
	var order []string

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		defer mu.Unlock()
		order = append(order, r.URL.Path)
		if strings.HasSuffix(r.URL.Path, ".narinfo") {
			w.WriteHeader(http.StatusForbidden)
		} else {
			w.WriteHeader(http.StatusOK)
		}
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	if rec.Code == http.StatusOK {
		t.Fatal("expected publish to fail but got success")
	}

	store.mu.Lock()
	defer store.mu.Unlock()

	if len(store.releaseCalls) != 0 {
		t.Errorf("expected no release calls on second stage failure, got %v", store.releaseCalls)
	}
}

func TestQuotaNixStoreSecondStageFailure(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	runner := &fakeRunner{nextErr: errors.New("nix copy failed")}
	backend, err := newNixStoreUploadBackend("ssh-ng://cache-host", staging, nil, slog.Default(), runner, "cache.example:test-key")
	if err != nil {
		t.Fatalf("failed to create nix store backend: %v", err)
	}

	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", "", slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	if rec.Code == http.StatusOK {
		t.Fatal("expected publish to fail but got success")
	}

	store.mu.Lock()
	defer store.mu.Unlock()

	if len(store.releaseCalls) != 1 || store.releaseCalls[0] != "res-abc" {
		t.Errorf("expected release on nix import failure, got %v", store.releaseCalls)
	}
}

func TestActivationConfigRepoDid(t *testing.T) {
	dir := t.TempDir()

	spec := validImageSpec()
	spec.BaseConfigHash = "abcdef"
	specData, _ := json.Marshal(spec)
	_ = os.WriteFile(filepath.Join(dir, "nixos.json"), specData, 0o644)

	e := &Engine{
		l: slog.Default(),
		cfg: &config.Config{
			MicroVMPipelines: config.MicroVMPipelines{
				ImageDir:     dir,
				DefaultImage: "nixos",
			},
		},
	}

	twf := tangled.Pipeline_Workflow{
		Raw: `
image: nixos
services:
  dummy:
    command: true
`,
	}

	repoDidVal := "did:web:repo-1"
	tpl := tangled.Pipeline{
		TriggerMetadata: &tangled.Pipeline_TriggerMetadata{
			Repo: &tangled.Pipeline_TriggerRepo{
				Did:     "did:web:owner-1",
				RepoDid: &repoDidVal,
			},
		},
	}

	wf, err := e.InitWorkflow(twf, tpl)
	if err != nil {
		t.Fatalf("InitWorkflow failed: %v", err)
	}

	state, ok := wf.Data.(*workflowState)
	if !ok || state == nil {
		t.Fatal("workflowstate not initialized")
	}

	expectedKey, err := buildConfigKey(state.ImageSpec, state.Config, repoDidVal)
	if err != nil {
		t.Fatalf("buildConfigKey failed: %v", err)
	}

	if state.ConfigKey != expectedKey {
		t.Errorf("ConfigKey mismatch: got %q, want %q", state.ConfigKey, expectedKey)
	}
}

func TestQuotaMetricsRecord(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	m := observability.NewMetrics()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), m)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	narinfoBody := validQuotaNarinfo
	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(narinfoBody))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}

	g, err := m.Registry().Gather()
	if err != nil {
		t.Fatalf("gather failed: %v", err)
	}

	var foundDecision, foundUpload, foundBytes bool
	for _, metricFamily := range g {
		switch metricFamily.GetName() {
		case "spindle_quota_decisions_total":
			foundDecision = true
		case "spindle_cache_uploads_total":
			foundUpload = true
		case "spindle_cache_upload_bytes_total":
			foundBytes = true
		}
	}

	if !foundDecision {
		t.Error("expected to find spindle_quota_decisions_total metric")
	}
	if !foundUpload {
		t.Error("expected to find spindle_cache_uploads_total metric")
	}
	if !foundBytes {
		t.Error("expected to find spindle_cache_upload_bytes_total metric")
	}
}

func TestQuotaCanceledContext(t *testing.T) {
	t.Run("canceled_before_begin_publish", func(t *testing.T) {
		staging := t.TempDir()
		store := newMockQuotaStore(true, "")

		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			w.WriteHeader(http.StatusOK)
		}))
		defer srv.Close()

		u, _ := url.Parse(srv.URL)
		backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
		wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

		rec := httptest.NewRecorder()
		req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
		wrapper.ServeHTTP(rec, req)

		ctx, cancel := context.WithCancel(context.Background())

		cancel()

		rec = httptest.NewRecorder()
		req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo))
		req = req.WithContext(ctx)
		wrapper.ServeHTTP(rec, req)

		store.mu.Lock()
		released := len(store.releaseCalls) > 0
		store.mu.Unlock()

		if !released {
			t.Fatal("expected reservation to be released if context was canceled before BeginCommit")
		}
	})

	t.Run("canceled_during_publish", func(t *testing.T) {
		staging := t.TempDir()
		store := newMockQuotaStore(true, "")
		ctx, cancel := context.WithCancel(context.Background())
		defer cancel()

		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if strings.HasSuffix(r.URL.Path, ".nar.xz") {
				cancel()
				return
			}
			w.WriteHeader(http.StatusOK)
		}))
		defer srv.Close()

		u, _ := url.Parse(srv.URL)
		backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
		wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

		rec := httptest.NewRecorder()
		req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
		wrapper.ServeHTTP(rec, req)

		rec = httptest.NewRecorder()
		req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo)).WithContext(ctx)
		wrapper.ServeHTTP(rec, req)

		store.mu.Lock()
		defer store.mu.Unlock()
		if len(store.releaseCalls) != 0 {
			t.Fatalf("ambiguous publication released reservations: %v", store.releaseCalls)
		}
	})
}

func TestQuotaLocalStagingFailure(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("stage nar: got %d, want 200", rec.Code)
	}

	dstDir := filepath.Join(staging, "00000000000000000000000000000000.narinfo")
	if err := os.MkdirAll(dstDir, 0755); err != nil {
		t.Fatalf("failed to create directory at destination: %v", err)
	}

	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo))
	wrapper.ServeHTTP(rec, req)

	if rec.Code == http.StatusOK {
		t.Fatal("expected request to fail due to local staging error")
	}

	store.mu.Lock()
	defer store.mu.Unlock()
	if len(store.releaseCalls) != 1 || store.releaseCalls[0] != "res-abc" {
		t.Fatalf("expected 1 release call on local staging failure, got %v", store.releaseCalls)
	}
}

func TestQuotaBeginCommitFailure(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")
	store.beginCommitErr = errors.New("begin publish failed")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("expected 503, got %d", rec.Code)
	}

	store.mu.Lock()
	if len(store.releaseCalls) != 1 || store.releaseCalls[0] != "res-abc" {
		store.mu.Unlock()
		t.Fatalf("failed publishing transition leaked the reservation: %v", store.releaseCalls)
	}
	store.mu.Unlock()

	sw := wrapper.(*stagingWrapper)
	sw.stageMu.Lock()
	defer sw.stageMu.Unlock()
	for path, staged := range sw.stagedNARs {
		if staged.reservationID != "" {
			t.Fatalf("staged nar %s kept reservation %q after a failed publishing transition", path, staged.reservationID)
		}
	}
}

func TestQuotaTransientReleaseFailure(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")
	store.releaseErr = errors.New("transient release failure")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusForbidden)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo))
	wrapper.ServeHTTP(rec, req)

	store.mu.Lock()
	if len(store.releaseCalls) != 1 || store.releaseCalls[0] != "res-abc" {
		store.mu.Unlock()
		t.Fatalf("expected 1 release call, got %v", store.releaseCalls)
	}
	store.mu.Unlock()

	store.mu.Lock()
	store.releaseErr = nil
	store.mu.Unlock()

	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodGet, "/nix-cache-info", nil)
	wrapper.ServeHTTP(rec, req)

	store.mu.Lock()
	if len(store.releaseCalls) != 2 {
		store.mu.Unlock()
		t.Fatalf("expected 2 release calls after retry, got %v", store.releaseCalls)
	}
	store.mu.Unlock()

	store.mu.Lock()
	store.releaseErr = errors.New("transient release failure")
	store.mu.Unlock()

	sw := wrapper.(*stagingWrapper)
	sw.mu.Lock()
	sw.pendingReleases = append(sw.pendingReleases, "res-xyz")
	sw.mu.Unlock()

	store.mu.Lock()
	store.releaseErr = nil
	store.mu.Unlock()

	if err := wrapper.Close(); err != nil {
		t.Fatalf("Close failed: %v", err)
	}

	store.mu.Lock()
	defer store.mu.Unlock()
	foundXYZ := false
	for _, call := range store.releaseCalls {
		if call == "res-xyz" {
			foundXYZ = true
			break
		}
	}
	if !foundXYZ {
		t.Fatal("expected Close to retry pending release for res-xyz")
	}
}

func TestQuotaServerErrorPublishKeepsCharge(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusBadGateway)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data")))

	rec = httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo)))
	if rec.Code != http.StatusBadGateway {
		t.Fatalf("narinfo status = %d, want 502", rec.Code)
	}

	store.mu.Lock()
	if len(store.releaseCalls) != 0 {
		store.mu.Unlock()
		t.Fatalf("expected no release after a 5xx publish failure, got %v", store.releaseCalls)
	}
	store.mu.Unlock()

	sw := wrapper.(*stagingWrapper)
	sw.mu.Lock()
	defer sw.mu.Unlock()
	if len(sw.pendingCommits) != 1 || sw.pendingCommits[0] != "res-abc" {
		t.Fatalf("pending commits = %v, want [res-abc]", sw.pendingCommits)
	}
}

func TestQuotaLateReservationDenialSkipsUpload(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")
	store.beginCommitErr = errors.New("begin publish failed")

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data")))
	if rec.Code != http.StatusOK {
		t.Fatalf("nar upload status = %d, want 200", rec.Code)
	}

	rec = httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo)))
	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("failed publishing transition status = %d, want 503", rec.Code)
	}

	store.mu.Lock()
	store.beginCommitErr = nil
	store.allowed = false
	store.reason = quota.ReasonUserLimit
	store.mu.Unlock()

	rec = httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo)))
	if rec.Code != http.StatusOK {
		t.Fatalf("denied late reservation status = %d, want 200", rec.Code)
	}

	if _, err := os.Stat(filepath.Join(staging, "nar", "abc.nar.xz")); !errors.Is(err, os.ErrNotExist) {
		t.Errorf("staged nar survived a denied late reservation: %v", err)
	}
	if _, err := os.Stat(filepath.Join(staging, "00000000000000000000000000000000.narinfo")); !errors.Is(err, os.ErrNotExist) {
		t.Errorf("staged narinfo survived a denied late reservation: %v", err)
	}

	sw := wrapper.(*stagingWrapper)
	sw.stageMu.Lock()
	defer sw.stageMu.Unlock()
	if !sw.skippedNARs["nar/abc.nar.xz"] {
		t.Fatal("denied late reservation did not mark the nar skipped")
	}
}

func TestQuotaCommitFailureRetriesOnNextRequest(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	var commitMu sync.Mutex
	commitCalls := 0
	store.CommitFunc = func(context.Context, string) error {
		commitMu.Lock()
		defer commitMu.Unlock()
		commitCalls++
		if commitCalls == 1 {
			return errors.New("transient commit failure")
		}
		return nil
	}

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo))
	wrapper.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("narinfo upload status = %d, want 200", rec.Code)
	}

	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodGet, "/nix-cache-info", nil)
	wrapper.ServeHTTP(rec, req)

	commitMu.Lock()
	defer commitMu.Unlock()
	if commitCalls != 2 {
		t.Fatalf("commit calls = %d, want 2", commitCalls)
	}
	sw := wrapper.(*stagingWrapper)
	sw.mu.Lock()
	defer sw.mu.Unlock()
	if len(sw.pendingCommits) != 0 {
		t.Fatalf("pending commits = %v, want none", sw.pendingCommits)
	}
}

func TestQuotaPublishingStateOrdering(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")

	var mu sync.Mutex
	var trace []string

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		defer mu.Unlock()
		trace = append(trace, "backend_"+r.URL.Path)
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()

	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, staging, store, "owner-1", "repo-1", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data"))
	wrapper.ServeHTTP(rec, req)

	store.mu.Lock()
	store.BeginCommitFunc = func(ctx context.Context, id string) error {
		mu.Lock()
		trace = append(trace, "begin_publish")
		mu.Unlock()

		expectedPath := filepath.Join(staging, "00000000000000000000000000000000.narinfo")
		if _, err := os.Stat(expectedPath); err == nil {
			mu.Lock()
			trace = append(trace, "local_narinfo_exists")
			mu.Unlock()
		}
		return nil
	}
	store.CommitFunc = func(ctx context.Context, id string) error {
		mu.Lock()
		trace = append(trace, "commit")
		mu.Unlock()
		return nil
	}
	store.mu.Unlock()

	rec = httptest.NewRecorder()
	req = httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo))
	wrapper.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200, got %d", rec.Code)
	}

	mu.Lock()
	defer mu.Unlock()

	expectedTrace := []string{
		"begin_publish",
		"local_narinfo_exists",
		"backend_/nar/abc.nar.xz",
		"backend_" + validQuotaNarinfoPath,
		"commit",
	}

	if len(trace) != len(expectedTrace) {
		t.Fatalf("expected trace length %d, got %d. Trace: %v", len(expectedTrace), len(trace), trace)
	}

	for i, v := range expectedTrace {
		if trace[i] != v {
			t.Errorf("trace mismatch at step %d: got %q, want %q", i, trace[i], v)
		}
	}
}

func TestStagingWrapperCapsObjectCount(t *testing.T) {
	target, err := url.Parse("http://127.0.0.1:1")
	if err != nil {
		t.Fatal(err)
	}
	wrapper := NewStagingWrapper(newHTTPUploadProxyBackend(target, nil, slog.Default()), t.TempDir(), nil, "", "", target.String(), slog.Default(), nil)
	staging := wrapper.(*stagingWrapper)
	staging.maxStagedObjects = 1

	first := httptest.NewRecorder()
	wrapper.ServeHTTP(first, httptest.NewRequest(http.MethodPut, "/nar/first.nar", strings.NewReader("first")))
	if first.Code != http.StatusOK {
		t.Fatalf("first upload status = %d", first.Code)
	}
	second := httptest.NewRecorder()
	wrapper.ServeHTTP(second, httptest.NewRequest(http.MethodPut, "/nar/second.nar", strings.NewReader("second")))
	if second.Code != http.StatusTooManyRequests {
		t.Fatalf("second upload status = %d, want 429", second.Code)
	}
}

func TestStagingWrapperIdempotentNarReupload(t *testing.T) {
	staging := t.TempDir()
	store := newMockQuotaStore(true, "")
	target, err := url.Parse("http://127.0.0.1:1")
	if err != nil {
		t.Fatal(err)
	}
	wrapper := NewStagingWrapper(newHTTPUploadProxyBackend(target, nil, slog.Default()), staging, store, "owner-1", "repo-1", target.String(), slog.Default(), nil)

	for attempt := range 2 {
		rec := httptest.NewRecorder()
		wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("data")))
		if rec.Code != http.StatusOK {
			t.Fatalf("upload %d status = %d, want 200", attempt, rec.Code)
		}
	}

	store.mu.Lock()
	defer store.mu.Unlock()
	if len(store.reserveCalls) != 1 {
		t.Fatalf("reserve calls = %d, want 1", len(store.reserveCalls))
	}

	sw := wrapper.(*stagingWrapper)
	sw.stageMu.Lock()
	defer sw.stageMu.Unlock()
	if sw.stagedBytes != int64(len("data")) {
		t.Fatalf("staged bytes = %d, want %d", sw.stagedBytes, len("data"))
	}
}

func TestStagingWrapperRejectsUploadRequestBypass(t *testing.T) {
	var hits int
	srv := httptest.NewServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) { hits++ }))
	defer srv.Close()
	target, err := url.Parse(srv.URL)
	if err != nil {
		t.Fatal(err)
	}
	wrapper := NewStagingWrapper(newHTTPUploadProxyBackend(target, nil, slog.Default()), t.TempDir(), nil, "", "", srv.URL, slog.Default(), nil)
	cacheInfo := httptest.NewRecorder()
	wrapper.ServeHTTP(cacheInfo, httptest.NewRequest(http.MethodGet, "/nix-cache-info", nil))
	if cacheInfo.Code != http.StatusOK || cacheInfo.Body.String() != nixStoreCacheInfo {
		t.Fatalf("local cache info: status=%d body=%q", cacheInfo.Code, cacheInfo.Body.String())
	}
	narProbe := httptest.NewRecorder()
	wrapper.ServeHTTP(narProbe, httptest.NewRequest(http.MethodHead, "/nar/object.nar", nil))
	if narProbe.Code != http.StatusNotFound {
		t.Fatalf("local NAR probe: status=%d, want 404", narProbe.Code)
	}
	tests := []struct {
		method string
		target string
		status int
	}{
		{http.MethodDelete, "/nar/object.nar", http.StatusMethodNotAllowed},
		{http.MethodPut, "/nix-cache-info", http.StatusNotFound},
		{http.MethodPut, "/nar/object.nar?delete=1", http.StatusNotFound},
	}
	for _, test := range tests {
		rec := httptest.NewRecorder()
		wrapper.ServeHTTP(rec, httptest.NewRequest(test.method, test.target, strings.NewReader("body")))
		if rec.Code != test.status {
			t.Errorf("%s %s = %d, want %d", test.method, test.target, rec.Code, test.status)
		}
	}
	if hits != 0 {
		t.Fatalf("rejected requests reached upload destination %d times", hits)
	}
}
