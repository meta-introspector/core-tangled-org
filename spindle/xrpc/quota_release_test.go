package xrpc

import (
	"bytes"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
)

func sendReleaseNars(h http.HandlerFunc, actor syntax.DID, nars []string) *httptest.ResponseRecorder {
	body, _ := json.Marshal(org_tangled.TempSpindleQuotaReleaseNars_Input{Nars: nars})
	req := httptest.NewRequest(http.MethodPost, "/"+org_tangled.TempSpindleQuotaReleaseNarsNSID, bytes.NewReader(body))
	if actor != "" {
		req = withActor(req, actor)
	}
	w := httptest.NewRecorder()
	h(w, req)
	return w
}

func seedNixAllocation(t *testing.T, x *testXrpc, key string, amount int64) {
	t.Helper()
	if _, err := x.Db.Exec(`insert into quota_allocations (repo_did, resource, kind, key, amount) values ('did:plc:r', 'cache_storage_bytes', 'nix_cache', ?, ?)`, key, amount); err != nil {
		t.Fatal(err)
	}
}

func allocationsLeft(t *testing.T, x *testXrpc) int {
	t.Helper()
	var left int
	if err := x.Db.QueryRow(`select count(*) from quota_allocations`).Scan(&left); err != nil {
		t.Fatal(err)
	}
	return left
}

func TestReleaseNarsGivesBackWhatMatchesAndReportsTheRest(t *testing.T) {
	x, owner, _ := setupQuotaTestXrpc(t)
	seedNixAllocation(t, x, "nar/a.nar.xz", 70)

	w := sendReleaseNars(x.ReleaseNars, owner, []string{"a.nar.xz", "nar/unknown.nar.xz"})
	if w.Code != http.StatusOK {
		t.Fatalf("status = %d: %s", w.Code, w.Body.String())
	}
	var out org_tangled.TempSpindleQuotaReleaseNars_Output
	if err := json.Unmarshal(w.Body.Bytes(), &out); err != nil {
		t.Fatal(err)
	}
	if out.Released != 1 || out.Bytes != 70 || len(out.Unmatched) != 1 || out.Unmatched[0] != "nar/unknown.nar.xz" {
		t.Fatalf("output = %+v, want 1 released, 70 bytes and the unknown nar unmatched", out)
	}
	if left := allocationsLeft(t, x); left != 0 {
		t.Fatalf("allocations left = %d", left)
	}
}

func TestReleaseNarsIsForAdminsOnly(t *testing.T) {
	x, _, other := setupQuotaTestXrpc(t)
	seedNixAllocation(t, x, "nar/a.nar.xz", 70)

	if w := sendReleaseNars(x.ReleaseNars, other, []string{"nar/a.nar.xz"}); w.Code != http.StatusUnauthorized {
		t.Fatalf("non-admin status = %d, want 401", w.Code)
	}
	if w := sendReleaseNars(x.ReleaseNars, "", []string{"nar/a.nar.xz"}); w.Code != http.StatusUnauthorized {
		t.Fatalf("anonymous status = %d, want 401", w.Code)
	}
	if left := allocationsLeft(t, x); left != 1 {
		t.Fatalf("a refused call released the allocation, left = %d", left)
	}
}

func TestReleaseNarsRefusesABannedAdmin(t *testing.T) {
	x, owner, _ := setupQuotaTestXrpc(t)
	seedNixAllocation(t, x, "nar/a.nar.xz", 70)
	if err := x.Db.PutBan(db.BanEntry{SubjectDid: owner}); err != nil {
		t.Fatal(err)
	}

	if w := sendReleaseNars(x.refuseBanned(http.HandlerFunc(x.ReleaseNars)).ServeHTTP, owner, []string{"nar/a.nar.xz"}); w.Code != http.StatusForbidden {
		t.Fatalf("banned admin status = %d, want 403", w.Code)
	}
	if left := allocationsLeft(t, x); left != 1 {
		t.Fatalf("a banned admin released the allocation, left = %d", left)
	}
}

func TestReleaseNarsRefusesMoreThanItTakes(t *testing.T) {
	x, owner, _ := setupQuotaTestXrpc(t)
	many := make([]string, 1001)
	for i := range many {
		many[i] = fmt.Sprintf("nar/%d.nar.xz", i)
	}
	for name, nars := range map[string][]string{
		"too many": many,
		"none":     nil,
		"empty":    {""},
		"long":     {strings.Repeat("x", 513)},
	} {
		if w := sendReleaseNars(x.ReleaseNars, owner, nars); w.Code != http.StatusBadRequest {
			t.Errorf("%s: status = %d, want 400", name, w.Code)
		}
	}
}
