//go:build linux

package microvm

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"reflect"
	"slices"
	"strconv"
	"strings"
	"sync"
	"testing"

	"github.com/klauspost/compress/zstd"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/nixcache"
	"tangled.org/core/spindle/quota"
)

const (
	atticUploadHash    = "00000000000000000000000000000000"
	atticUploadNarPath = "/nar/abc.nar.zst"
	atticUploadRawNar  = "raw nar bytes"
)

type atticUpload struct {
	auth string
	info nixcache.NarInfo
	body []byte
}

func fakeAtticUpload(t *testing.T, status int) (*httptest.Server, func() []atticUpload) {
	t.Helper()
	var mu sync.Mutex
	var uploads []atticUpload
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPut || r.URL.Path != "/_api/v1/upload-path" {
			t.Errorf("attic got %s %s", r.Method, r.URL.Path)
		}
		var up atticUpload
		up.auth = r.Header.Get("Authorization")
		body, err := io.ReadAll(r.Body)
		if err != nil {
			return // the client gave up mid-body
		}
		size, err := strconv.Atoi(r.Header.Get("X-Attic-Nar-Info-Preamble-Size"))
		if err != nil || size < 0 || size > len(body) {
			t.Errorf("X-Attic-Nar-Info-Preamble-Size = %q for a %d byte body", r.Header.Get("X-Attic-Nar-Info-Preamble-Size"), len(body))
			return
		}
		if err := json.Unmarshal(body[:size], &up.info); err != nil {
			t.Errorf("narinfo preamble: %v", err)
		}
		up.body = body[size:]
		mu.Lock()
		uploads = append(uploads, up)
		mu.Unlock()
		w.WriteHeader(status)
		io.WriteString(w, `{"kind":"Uploaded"}`)
	}))
	t.Cleanup(srv.Close)
	return srv, func() []atticUpload {
		mu.Lock()
		defer mu.Unlock()
		return slices.Clone(uploads)
	}
}

func atticUploadWrapper(t *testing.T, attic *httptest.Server, readUpstreams []SubstituterUpstream) *stagingWrapper {
	t.Helper()
	backend := newAtticUploadBackend(attic.URL, atticTestGrant("plc-a"), readUpstreams, slog.Default())
	return NewStagingWrapper(backend, t.TempDir(), nil, "", "", "", slog.Default(), nil).(*stagingWrapper)
}

func atticQuotaWrapper(t *testing.T, attic *httptest.Server, store quota.ReservationStore, logs *bytes.Buffer) *stagingWrapper {
	t.Helper()
	l := slog.Default()
	if logs != nil {
		l = slog.New(slog.NewTextHandler(logs, nil))
	}
	backend := newAtticUploadBackend(attic.URL, atticTestGrant("plc-a"), nil, l)
	return NewStagingWrapper(backend, t.TempDir(), store, "owner", "repo", "", l, nil).(*stagingWrapper)
}

func putStaged(t *testing.T, h http.Handler, narPath, narinfoPath, narinfo string, nar []byte) *httptest.ResponseRecorder {
	t.Helper()
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, narPath, bytes.NewReader(nar)))
	if rec.Code != http.StatusOK {
		t.Fatalf("PUT %s = %d %s", narPath, rec.Code, rec.Body)
	}
	rec = httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, narinfoPath, strings.NewReader(narinfo)))
	return rec
}

func zstdNar(t *testing.T, raw string) []byte {
	t.Helper()
	var buf bytes.Buffer
	w, err := zstd.NewWriter(&buf)
	if err != nil {
		t.Fatal(err)
	}
	io.WriteString(w, raw)
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func atticUploadNarinfo() string {
	return "StorePath: /nix/store/" + atticUploadHash + "-abc\n" +
		"URL: nar/abc.nar.zst\n" +
		"Compression: zstd\n" +
		"NarHash: sha256:1b8m03r63zqhnjf7l5wnldhh7c134ap5vpj0850ymkq1iyzicy5s\n" +
		"NarSize: 13\n" +
		"References: " + atticTestHash + "-dep\n" +
		"Sig: guest-key:c2ln\n"
}

func TestAtticUploadSendsTheRawNarWithThePushToken(t *testing.T) {
	attic, uploads := fakeAtticUpload(t, http.StatusOK)
	h := atticUploadWrapper(t, attic, nil)

	rec := putStaged(t, h, atticUploadNarPath, "/"+atticUploadHash+".narinfo", atticUploadNarinfo(), zstdNar(t, atticUploadRawNar))
	if rec.Code != http.StatusOK {
		t.Fatalf("PUT narinfo = %d %s", rec.Code, rec.Body)
	}

	got := uploads()
	if len(got) != 1 {
		t.Fatalf("attic got %d uploads, want 1", len(got))
	}
	up := got[0]
	if up.auth != "Bearer plc-a-push" {
		t.Errorf("Authorization = %q, want the push token", up.auth)
	}
	if string(up.body) != atticUploadRawNar {
		t.Errorf("attic got body %q, want the raw nar %q", up.body, atticUploadRawNar)
	}
	want := nixcache.NarInfo{
		Cache:         "plc-a",
		StorePathHash: atticUploadHash,
		StorePath:     "/nix/store/" + atticUploadHash + "-abc",
		References:    []string{atticTestHash + "-dep"},
		Sigs:          []string{},
		NarHash:       "sha256:1b8m03r63zqhnjf7l5wnldhh7c134ap5vpj0850ymkq1iyzicy5s",
		NarSize:       int64(len(atticUploadRawNar)),
	}
	if !reflect.DeepEqual(up.info, want) {
		t.Errorf("narinfo = %+v, want %+v (no sigs)", up.info, want)
	}
}

func TestAtticUploadReadsTheStorePathLikeNix(t *testing.T) {
	attic, uploads := fakeAtticUpload(t, http.StatusOK)
	h := atticUploadWrapper(t, attic, nil)

	narinfo := "StorePath: /nix/store/" + atticTestHash + "-abc\n" + strings.Replace(atticUploadNarinfo(), "StorePath:", "StorePath :", 1)
	rec := putStaged(t, h, atticUploadNarPath, "/"+atticUploadHash+".narinfo", narinfo, zstdNar(t, atticUploadRawNar))
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("PUT narinfo = %d %s, want 400: nix reads the first StorePath, which is not the file's", rec.Code, rec.Body)
	}
	if got := uploads(); len(got) != 0 {
		t.Fatalf("attic got %+v, want no upload", got)
	}
}

type storePathRecordingStore struct {
	*mockQuotaStore
	recorded []string
}

func (s *storePathRecordingStore) RecordNixStorePath(_ context.Context, _, key, _ string) error {
	s.recorded = append(s.recorded, key)
	return nil
}

func TestAtticUploadDoesNotRecordAStorePathUnderTheNarKey(t *testing.T) {
	attic, _ := fakeAtticUpload(t, http.StatusOK)
	store := &storePathRecordingStore{mockQuotaStore: newMockQuotaStore(true, "")}
	h := atticQuotaWrapper(t, attic, store, nil)

	rec := putStaged(t, h, atticUploadNarPath, "/"+atticUploadHash+".narinfo", atticUploadNarinfo(), zstdNar(t, atticUploadRawNar))
	if rec.Code != http.StatusOK {
		t.Fatalf("PUT narinfo = %d %s", rec.Code, rec.Body)
	}
	if len(store.commitCalls) != 1 {
		t.Fatalf("commits = %v, want the upload committed", store.commitCalls)
	}
	if len(store.recorded) != 0 {
		t.Fatalf("recorded store paths under %v, want none: attic allocations are keyed by cache and hash", store.recorded)
	}
}

func TestAtticUploadRefusesANarPastTheStagingLimit(t *testing.T) {
	attic, uploads := fakeAtticUpload(t, http.StatusOK)
	h := atticUploadWrapper(t, attic, nil)
	h.maxStagedBytes = 100

	narinfo := strings.Replace(atticUploadNarinfo(), "NarSize: 13", "NarSize: 1000", 1)
	rec := putStaged(t, h, atticUploadNarPath, "/"+atticUploadHash+".narinfo", narinfo, zstdNar(t, atticUploadRawNar))
	if rec.Code != http.StatusRequestEntityTooLarge {
		t.Fatalf("PUT narinfo = %d, want 413", rec.Code)
	}
	if len(uploads()) != 0 {
		t.Fatal("attic got an upload")
	}
}

func TestAtticUploadFailsANarPastItsNarSize(t *testing.T) {
	attic, _ := fakeAtticUpload(t, http.StatusOK)
	h := atticUploadWrapper(t, attic, nil)

	narinfo := strings.Replace(atticUploadNarinfo(), "NarSize: 13", "NarSize: 5", 1)
	rec := putStaged(t, h, atticUploadNarPath, "/"+atticUploadHash+".narinfo", narinfo, zstdNar(t, atticUploadRawNar))
	if rec.Code != http.StatusBadGateway {
		t.Fatalf("PUT narinfo = %d, want 502", rec.Code)
	}
}

func TestAtticUploadReservesTheObjectUnderTheCacheKey(t *testing.T) {
	attic, _ := fakeAtticUpload(t, http.StatusOK)
	store := newMockQuotaStore(true, "")
	h := atticQuotaWrapper(t, attic, store, nil)

	rec := putStaged(t, h, atticUploadNarPath, "/"+atticUploadHash+".narinfo", atticUploadNarinfo(), zstdNar(t, atticUploadRawNar))
	if rec.Code != http.StatusOK {
		t.Fatalf("PUT narinfo = %d %s", rec.Code, rec.Body)
	}

	if len(store.reserveCalls) != 1 || len(store.releaseCalls) != 0 {
		t.Fatalf("reserve calls %d, release calls %d; want one charge, made at the narinfo", len(store.reserveCalls), len(store.releaseCalls))
	}
	got := store.reserveCalls[0]
	if charged := got.Resources[quota.ResourceCacheStorageBytes]; charged != int64(len(atticUploadRawNar)) {
		t.Errorf("published nar charged %d, want the raw size %d", charged, len(atticUploadRawNar))
	}
	want := &quota.NixObject{
		Cache:      "plc-a",
		StoreHash:  atticUploadHash,
		StorePath:  "/nix/store/" + atticUploadHash + "-abc",
		NarSize:    int64(len(atticUploadRawNar)),
		References: []string{atticTestHash + "-dep"},
	}
	if !reflect.DeepEqual(got.NixObject, want) {
		t.Errorf("object = %+v, want %+v", got.NixObject, want)
	}
	if got.Key != "plc-a/"+atticUploadHash {
		t.Errorf("key = %q, want the cache and store hash", got.Key)
	}
}

func TestAtticUploadSkipsAPathWithTooManyReferences(t *testing.T) {
	attic, uploads := fakeAtticUpload(t, http.StatusOK)
	store := newMockQuotaStore(true, "")
	var logs bytes.Buffer
	h := atticQuotaWrapper(t, attic, store, &logs)

	for _, n := range []int{quota.MaxNixReferences, quota.MaxNixReferences + 1} {
		refs := strings.Repeat(atticTestHash+"-dep ", n)
		narinfo := strings.Replace(atticUploadNarinfo(), "References: "+atticTestHash+"-dep", "References: "+refs, 1)
		rec := putStaged(t, h, atticUploadNarPath, "/"+atticUploadHash+".narinfo", narinfo, zstdNar(t, atticUploadRawNar))
		if rec.Code != http.StatusOK {
			t.Fatalf("refs=%d: PUT narinfo = %d %s, want 200", n, rec.Code, rec.Body)
		}
	}
	if got := uploads(); len(got) != 1 || len(got[0].info.References) != quota.MaxNixReferences {
		t.Fatalf("attic got %d uploads, want only the %d-ref path", len(got), quota.MaxNixReferences)
	}
	if len(store.reserveCalls) != 1 || len(store.releaseCalls) != 0 {
		t.Fatalf("reserve calls %d, release calls %d; want 1 and 0", len(store.reserveCalls), len(store.releaseCalls))
	}
	if out := logs.String(); !strings.Contains(out, "too many references") || !strings.Contains(out, "references=1025") {
		t.Fatalf("log = %q, want a warning with the count", out)
	}
}

func TestAtticUploadChargesOnlyAtTheNarinfoSoThePutNarIsNeverRefused(t *testing.T) {
	attic, uploads := fakeAtticUpload(t, http.StatusOK)
	store := newMockQuotaStore(false, quota.ReasonRepoLimit)
	var logs bytes.Buffer
	h := atticQuotaWrapper(t, attic, store, &logs)

	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, atticUploadNarPath, bytes.NewReader(zstdNar(t, atticUploadRawNar))))

	if rec.Code != http.StatusOK || len(store.reserveCalls) != 0 {
		t.Fatalf("PUT nar = %d with %d reservations, want 200 and none (the hard check would skip the soft one)", rec.Code, len(store.reserveCalls))
	}
	rec = httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, "/"+atticUploadHash+".narinfo", strings.NewReader(atticUploadNarinfo())))
	if rec.Code != http.StatusOK || len(store.reserveCalls) != 1 || store.reserveCalls[0].NixObject == nil {
		t.Fatalf("PUT narinfo = %d with reservations %+v, want the soft one reserved", rec.Code, store.reserveCalls)
	}
	if len(uploads()) != 0 {
		t.Fatal("a denied reservation still uploaded")
	}
	if out := logs.String(); !strings.Contains(out, "over its cache quota") || !strings.Contains(out, "reason="+string(quota.ReasonRepoLimit)) {
		t.Fatalf("log = %q, want a warning with the reason", out)
	}
}

func TestAtticUploadStopsAtTheRunsUploadCap(t *testing.T) {
	attic, uploads := fakeAtticUpload(t, http.StatusOK)
	grant := atticTestGrant("plc-a")
	grant.MaxUploadBytes = int64(len(atticUploadRawNar)) + 1
	var logs bytes.Buffer
	backend := newAtticUploadBackend(attic.URL, grant, nil, slog.New(slog.NewTextHandler(&logs, nil)))
	h := NewStagingWrapper(backend, t.TempDir(), nil, "", "", "", slog.Default(), nil)

	for i, hash := range []string{atticUploadHash, "11111111111111111111111111111111", "22222222222222222222222222222222"} {
		narinfo := strings.ReplaceAll(atticUploadNarinfo(), atticUploadHash, hash)
		narinfo = strings.Replace(narinfo, "nar/abc.nar.zst", "nar/"+hash+".nar.zst", 1)
		rec := putStaged(t, h, "/nar/"+hash+".nar.zst", "/"+hash+".narinfo", narinfo, zstdNar(t, atticUploadRawNar))
		if rec.Code != http.StatusOK {
			t.Fatalf("PUT narinfo %d = %d %s, want 200 past the cap too", i, rec.Code, rec.Body)
		}
	}
	if got := uploads(); len(got) != 1 || got[0].info.StorePathHash != atticUploadHash {
		t.Fatalf("attic got %d uploads, want only the first path under the cap", len(got))
	}
	if n := strings.Count(logs.String(), "upload cap"); n != 1 {
		t.Fatalf("logged the cap %d times, want once: %q", n, logs.String())
	}
}

func TestAtticUploadFailureFailsTheNarinfoPut(t *testing.T) {
	attic, uploads := fakeAtticUpload(t, http.StatusForbidden)
	h := atticUploadWrapper(t, attic, nil)

	rec := putStaged(t, h, atticUploadNarPath, "/"+atticUploadHash+".narinfo", atticUploadNarinfo(), zstdNar(t, atticUploadRawNar))
	if rec.Code != http.StatusBadGateway {
		t.Fatalf("PUT narinfo = %d, want 502", rec.Code)
	}
	if len(uploads()) != 1 {
		t.Fatalf("attic got %d uploads, want 1", len(uploads()))
	}
}

func TestAtticUploadExistenceCheckAsksTheReadUpstreams(t *testing.T) {
	read := func(have string) *httptest.Server {
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if strings.Contains(r.URL.Path, have) {
				return
			}
			http.NotFound(w, r)
		}))
		t.Cleanup(srv.Close)
		return srv
	}
	cnix := read(atticUploadHash)
	repoCache := read(atticTestHash)
	attic, uploads := fakeAtticUpload(t, http.StatusOK)

	upstreams, err := BuildSubstituterUpstreams([]string{cnix.URL, repoCache.URL}, nil)
	if err != nil {
		t.Fatal(err)
	}
	h := atticUploadWrapper(t, attic, upstreams)

	for hash, want := range map[string]int{atticUploadHash: http.StatusOK, atticTestHash: http.StatusOK, "11111111111111111111111111111111": http.StatusNotFound} {
		rec := httptest.NewRecorder()
		h.ServeHTTP(rec, httptest.NewRequest(http.MethodHead, "/"+hash+".narinfo", nil))
		if rec.Code != want {
			t.Errorf("HEAD %s.narinfo = %d, want %d", hash, rec.Code, want)
		}
	}
	if len(uploads()) != 0 {
		t.Errorf("an existence check uploaded something")
	}
}

func TestAtticPushGrantOnlyForTrustedRunsWithAPushToken(t *testing.T) {
	e := testEngine(t, t.TempDir())
	e.cfg.NixCache.AtticURL = "https://attic.example"
	pull := &models.NixCacheGrant{Cache: "plc-a", PullToken: "pull"}

	tests := []struct {
		name string
		wf   *models.Workflow
		want *models.NixCacheGrant
	}{
		{"trusted", &models.Workflow{TrustedSource: true, NixCache: atticTestGrant("plc-a")}, atticTestGrant("plc-a")},
		{"untrusted", &models.Workflow{NixCache: atticTestGrant("plc-a")}, nil},
		{"no push token", &models.Workflow{TrustedSource: true, NixCache: pull}, nil},
		{"no grant", &models.Workflow{TrustedSource: true}, nil},
	}
	for _, tt := range tests {
		got := e.atticPushGrant(tt.wf)
		if (got == nil) != (tt.want == nil) || (got != nil && *got != *tt.want) {
			t.Errorf("%s: grant = %+v, want %+v", tt.name, got, tt.want)
		}
	}

	e.cfg.NixCache.AtticURL = ""
	if got := e.atticPushGrant(&models.Workflow{TrustedSource: true, NixCache: atticTestGrant("plc-a")}); got != nil {
		t.Errorf("grant without an attic = %+v", got)
	}
}
