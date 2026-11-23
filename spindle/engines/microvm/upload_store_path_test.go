//go:build linux

package microvm

import (
	"context"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/url"
	"path/filepath"
	"strings"
	"testing"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/quota"
)

func TestUploadedNarCanBeReleasedByItsStorePath(t *testing.T) {
	ctx := context.Background()
	database, err := db.Make(ctx, filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { database.Close() })
	store := db.NewQuotaStore(database, quota.Defaults{})

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
	}))
	defer srv.Close()
	u, _ := url.Parse(srv.URL)
	backend := newHTTPUploadProxyBackend(u, nil, slog.Default())
	wrapper := NewStagingWrapper(backend, t.TempDir(), store, "did:web:owner.example", "did:web:owner.example/repo", srv.URL, slog.Default(), nil)

	rec := httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, "/nar/abc.nar.xz", strings.NewReader("compressed-bytes")))
	if rec.Code != http.StatusOK {
		t.Fatalf("nar upload = %d: %s, want 200", rec.Code, rec.Body.String())
	}
	rec = httptest.NewRecorder()
	wrapper.ServeHTTP(rec, httptest.NewRequest(http.MethodPut, validQuotaNarinfoPath, strings.NewReader(validQuotaNarinfo)))
	if rec.Code != http.StatusOK {
		t.Fatalf("narinfo upload = %d, want 200", rec.Code)
	}

	released, bytes, unmatched, err := store.ReleaseNixObjects(ctx, []string{"/nix/store/00000000000000000000000000000000-abc"})
	if err != nil {
		t.Fatal(err)
	}
	if released != 1 || bytes != int64(len("compressed-bytes")) || len(unmatched) != 0 {
		t.Fatalf("release by store path = %d allocations, %d bytes, unmatched %v, want the uploaded nar", released, bytes, unmatched)
	}
	var left int
	if err := database.QueryRow(`select count(*) from quota_allocations`).Scan(&left); err != nil || left != 0 {
		t.Fatalf("allocations left = %d, %v", left, err)
	}
}
