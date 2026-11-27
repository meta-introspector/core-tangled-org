package spindle

import (
	"log/slog"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"
	"github.com/mattn/go-sqlite3"
	"tangled.org/core/spindle/identity"
	"tangled.org/core/spindle/mill"
)

func TestEveryRootRouteHasAnAccessClass(t *testing.T) {
	env := newEnsureEnv(t)
	s := env.s
	s.mill = mill.New(slog.New(slog.DiscardHandler), mill.Config{})
	s.mill.Attach(s.db, s.n, nil)
	s.identity = func(http.ResponseWriter, *http.Request) {}
	classes := map[string]string{
		"/":                   "spindle metadata",
		"/_health":            "spindle metadata",
		identity.DocumentPath: "spindle metadata",
		"/mill":               "executor token, never a repo grant",
	}
	router := s.Router()
	walked := map[string]bool{}
	walk := func(_, path string, _ http.Handler, _ ...func(http.Handler) http.Handler) error {
		walked[path] = true
		return nil
	}
	if err := chi.Walk(router.(chi.Routes), walk); err != nil {
		t.Fatal(err)
	}
	for path := range walked {
		// TestEveryRouteHasAPrivacyClass in spindle/xrpc checks /xrpc/ routes
		if _, ok := classes[path]; !ok && !strings.HasPrefix(path, "/xrpc/") {
			t.Errorf("%s has no access class", path)
		}
	}
	for path := range classes {
		if !walked[path] {
			t.Errorf("%s has an access class but isn't on the router", path)
		}
	}

	var touched []string
	s.db.SetMaxOpenConns(1)
	conn, err := s.db.Conn(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	err = conn.Raw(func(raw any) error {
		raw.(*sqlite3.SQLiteConn).RegisterAuthorizer(func(op int, table, _, _ string) int {
			switch op {
			case sqlite3.SQLITE_READ:
				if !slices.Contains([]string{"mill_executors", "mill_executor_tokens"}, table) {
					touched = append(touched, "read "+table)
				}
			case sqlite3.SQLITE_INSERT, sqlite3.SQLITE_UPDATE, sqlite3.SQLITE_DELETE:
				touched = append(touched, "write "+table)
			}
			return sqlite3.SQLITE_OK
		})
		return nil
	})
	conn.Close()
	if err != nil {
		t.Fatal(err)
	}
	for _, auth := range []string{"", "Bearer ", "Bearer not-a-token"} {
		r := httptest.NewRequest(http.MethodGet, "/mill", nil)
		if auth != "" {
			r.Header.Set("Authorization", auth)
		}
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		if w.Code != http.StatusUnauthorized {
			t.Errorf("/mill with %q: %d %s", auth, w.Code, w.Body)
		}
	}
	if len(touched) > 0 {
		t.Errorf("a refused executor reached %q", touched)
	}
}
