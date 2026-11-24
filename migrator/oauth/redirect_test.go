package oauth

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	indigooauth "github.com/bluesky-social/indigo/atproto/auth/oauth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/log"
	"tangled.org/core/migrator/config"
)

func newTestClient(t *testing.T, dir identity.Directory) *Client {
	t.Helper()
	store, database := testStore(t)
	serviceKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	cfg := &config.Config{
		Hostname:   "migrator.example.com",
		AppURL:     "https://app.example.test",
		PrivateKey: serviceKey.Multibase(),
		MasterKey:  base64.StdEncoding.EncodeToString(make([]byte, 32)),
		WorkDir:    t.TempDir(),
	}
	if err := cfg.Validate(); err != nil {
		t.Fatal(err)
	}
	client, err := NewClient(cfg, database, dir, log.New("oauth-redirect-test"))
	if err != nil {
		t.Fatal(err)
	}
	client.store = store
	client.app.Store = store
	return client
}

func TestSanitizeReturnTo(t *testing.T) {
	valid := []string{
		"/repo/migrate",
		"/repo/migrate?did=did:plc:alice",
		"/repo/migrate?back=a,b;c=d",
	}
	for _, raw := range valid {
		if got, ok := sanitizeReturnTo(raw); !ok || got != raw {
			t.Errorf("sanitizeReturnTo(%q) = %q, %t; want accepted as-is", raw, got, ok)
		}
	}

	attempts := []string{
		"https://evil.test",
		"http://evil.test/path",
		"//evil.test",
		"/\\evil.test",
		"\\\\evil.test",
		"javascript:alert(1)",
		"/repo\\evil.test",
		"/path\r\nSet-Cookie: session=x",
		"/path\n",
		"repo/import",
	}
	for _, raw := range attempts {
		if got, ok := sanitizeReturnTo(raw); ok {
			t.Errorf("sanitizeReturnTo(%q) = %q, accepted; want refused", raw, got)
		}
	}
}

func TestStartStoresReturnToCookie(t *testing.T) {
	client := newTestClient(t, identity.NewMockDirectory())

	req := httptest.NewRequest(http.MethodGet, "/oauth/start?did=did:plc:alice&return_to=/repo/migrate", nil)
	rec := httptest.NewRecorder()
	client.Routes().ServeHTTP(rec, req)

	if rec.Code != http.StatusBadGateway {
		t.Fatalf("start with an unresolvable did = %d, want 502", rec.Code)
	}
	var cookie *http.Cookie
	for _, c := range rec.Result().Cookies() {
		if c.Name == returnToCookie {
			cookie = c
		}
	}
	if cookie == nil {
		t.Fatal("start did not store a return-to cookie")
	}
	value, err := url.PathUnescape(cookie.Value)
	if err != nil || value != "/repo/migrate" {
		t.Fatalf("cookie value = %q (err %v), want /repo/migrate", cookie.Value, err)
	}
	if !cookie.HttpOnly || !cookie.Secure || cookie.SameSite != http.SameSiteLaxMode {
		t.Fatalf("cookie flags = HttpOnly %t Secure %t SameSite %v", cookie.HttpOnly, cookie.Secure, cookie.SameSite)
	}
	if cookie.Path != "/oauth" {
		t.Fatalf("cookie path = %q, want /oauth", cookie.Path)
	}
	if cookie.MaxAge != returnToMaxAge {
		t.Fatalf("cookie max-age = %d, want %d", cookie.MaxAge, returnToMaxAge)
	}
}

func TestStartRefusesOpenRedirectAttempts(t *testing.T) {
	client := newTestClient(t, identity.NewMockDirectory())

	for _, raw := range []string{"//evil.test", "https://evil.test", "javascript:alert(1)"} {
		req := httptest.NewRequest(http.MethodGet,
			"/oauth/start?did=did:plc:alice&return_to="+url.QueryEscape(raw), nil)
		rec := httptest.NewRecorder()
		client.Routes().ServeHTTP(rec, req)
		for _, c := range rec.Result().Cookies() {
			if c.Name == returnToCookie && c.MaxAge > 0 {
				t.Fatalf("return_to %q was stored as %q", raw, c.Value)
			}
		}
	}
}

func seedGrant(t *testing.T, client *Client) (state, authserver string) {
	t.Helper()
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/oauth/token" {
			_ = json.NewEncoder(w).Encode(indigooauth.TokenResponse{
				Subject: "did:plc:alice", Scope: strings.Join(client.scopes, " "),
				AccessToken: "access", RefreshToken: "refresh",
			})
			return
		}
		http.NotFound(w, r)
	}))
	t.Cleanup(server.Close)
	client.app.Client = server.Client()

	userDID := syntax.DID("did:plc:alice")
	dpopKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	info := indigooauth.AuthRequestData{
		State:                   "state-1",
		AuthServerURL:           server.URL,
		AccountDID:              &userDID,
		Scopes:                  client.scopes,
		RequestURI:              "request-uri",
		AuthServerTokenEndpoint: server.URL + "/oauth/token",
		PKCEVerifier:            "verifier",
		DPoPPrivateKeyMultibase: dpopKey.Multibase(),
	}
	if err := client.store.SaveAuthRequestInfo(context.Background(), info); err != nil {
		t.Fatal(err)
	}
	return info.State, server.URL
}

func TestCallbackRedirectsBackIntoTheApp(t *testing.T) {
	cases := []struct {
		name     string
		returnTo string
		wantPath string
	}{
		{"remembered path", "/repo/migrate", "/repo/migrate?migrator=granted"},
		{"no cookie falls back to the default path", "", config.DefaultReturnPath + "?migrator=granted"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			dir := identity.NewMockDirectory()
			dir.Insert(identity.Identity{
				DID: "did:plc:alice",
				Services: map[string]identity.ServiceEndpoint{
					"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: "https://pds.example"},
				},
			})
			client := newTestClient(t, dir)
			state, authserver := seedGrant(t, client)

			req := httptest.NewRequest(http.MethodGet,
				"/oauth/callback?state="+state+"&iss="+url.QueryEscape(authserver)+"&code=xyz", nil)
			if tc.returnTo != "" {
				req.AddCookie(&http.Cookie{Name: returnToCookie, Value: url.PathEscape(tc.returnTo)})
			}
			rec := httptest.NewRecorder()
			client.Routes().ServeHTTP(rec, req)

			if rec.Code != http.StatusSeeOther {
				t.Fatalf("callback = %d %s, want 303", rec.Code, rec.Body.String())
			}
			if got := rec.Header().Get("Location"); got != "https://app.example.test"+tc.wantPath {
				t.Fatalf("Location = %q, want https://app.example.test%s", got, tc.wantPath)
			}
		})
	}
}

func TestFailedGrantRedirectsWithAnErrorSignal(t *testing.T) {
	cases := []struct {
		name     string
		returnTo string
		want     string
	}{
		{"no cookie", "", "https://app.example.test" + config.DefaultReturnPath + "?oauth_error=grant_failed"},
		{"remembered path", "/repo/migrate", "https://app.example.test/repo/migrate?oauth_error=grant_failed"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			client := newTestClient(t, identity.NewMockDirectory())

			req := httptest.NewRequest(http.MethodGet, "/oauth/callback", nil)
			if tc.returnTo != "" {
				req.AddCookie(&http.Cookie{Name: returnToCookie, Value: url.PathEscape(tc.returnTo)})
			}
			rec := httptest.NewRecorder()
			client.Routes().ServeHTTP(rec, req)

			if rec.Code != http.StatusSeeOther {
				t.Fatalf("failed callback = %d %s, want 303", rec.Code, rec.Body.String())
			}
			if got := rec.Header().Get("Location"); got != tc.want {
				t.Fatalf("Location = %q, want %q", got, tc.want)
			}
		})
	}
}
