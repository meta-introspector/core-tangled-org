package xrpc

import (
	"log/slog"
	"net/http"
	"net/http/httptest"
	"testing"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/xrpc/serviceauth"
)

func corsRouter(origins ...string) http.Handler {
	cfg := &config.Config{}
	cfg.Server.CorsOrigins = origins
	x := &testXrpc{
		Config:      cfg,
		ServiceAuth: serviceauth.NewServiceAuth(slog.Default(), nil, "did:web:spindle.test"),
	}
	return x.Router()
}

func preflight(router http.Handler, origin, nsid, method string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(http.MethodOptions, "/"+nsid, nil)
	req.Header.Set("Origin", origin)
	req.Header.Set("Access-Control-Request-Method", method)
	req.Header.Set("Access-Control-Request-Headers", "authorization")
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, req)
	return rec
}

func TestCorsOffWithNoOrigins(t *testing.T) {
	rec := preflight(corsRouter(), "https://tangled.org", org_tangled.SecretListSecretsNSID, http.MethodGet)
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "" {
		t.Errorf("allow-origin %q with no origins configured", got)
	}
}

func TestCorsAnyOrigin(t *testing.T) {
	router := corsRouter("*")

	for _, tc := range []struct{ nsid, method string }{
		{org_tangled.SecretListSecretsNSID, http.MethodGet},
		{org_tangled.SecretAddSecretNSID, http.MethodPost},
	} {
		rec := preflight(router, "https://tangled.org", tc.nsid, tc.method)
		if rec.Code >= 300 {
			t.Errorf("%s preflight: status %d", tc.nsid, rec.Code)
		}
		if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "*" {
			t.Errorf("%s preflight: allow-origin %q", tc.nsid, got)
		}
		if got := rec.Header().Get("Access-Control-Allow-Headers"); got == "" {
			t.Errorf("%s preflight: no allow-headers", tc.nsid)
		}
	}
}

func TestCorsListedOrigins(t *testing.T) {
	router := corsRouter("https://tangled.org")

	rec := preflight(router, "https://tangled.org", org_tangled.SecretListSecretsNSID, http.MethodGet)
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "https://tangled.org" {
		t.Errorf("listed origin: allow-origin %q", got)
	}

	rec = preflight(router, "https://evil.example", org_tangled.SecretListSecretsNSID, http.MethodGet)
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "" {
		t.Errorf("unlisted origin: allow-origin %q", got)
	}
}

func TestCorsHeadersOnRejectedRequests(t *testing.T) {
	req := httptest.NewRequest(http.MethodGet, "/"+org_tangled.SecretListSecretsNSID, nil)
	req.Header.Set("Origin", "https://tangled.org")
	req.Header.Set("Authorization", "Bearer not.a.jwt")
	rec := httptest.NewRecorder()
	corsRouter("*").ServeHTTP(rec, req)

	// without the header the browser hides the xrpc error body and the web app only sees a network error
	if got := rec.Header().Get("Access-Control-Allow-Origin"); got != "*" {
		t.Errorf("allow-origin %q on a %d", got, rec.Code)
	}
}
