package knotclient

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"slices"
	"strings"
	"sync"
	"testing"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/gitutil"
	"tangled.org/core/xrpc/serviceauth"
)

const testRepo = syntax.DID("did:plc:repo")

func testClient(t *testing.T, handler http.Handler, services map[string]identity.ServiceEndpoint) (*Client, Knot) {
	t.Helper()
	srv := httptest.NewServer(handler)
	t.Cleanup(srv.Close)
	u, _ := url.Parse(srv.URL)

	dir := identity.NewMockDirectory()
	if services == nil {
		services = map[string]identity.ServiceEndpoint{
			"tangled_knot": {Type: "TangledKnot", URL: srv.URL},
		}
	}
	dir.Insert(identity.Identity{DID: testRepo, Services: services})
	return New(dir, srv.Client(), true), Knot{Host: u.Host}
}

func TestKnotOf(t *testing.T) {
	c, want := testClient(t, http.NotFoundHandler(), nil)
	got, err := c.KnotOf(context.Background(), testRepo)
	if err != nil {
		t.Fatal(err)
	}
	if got.Scheme != "http" {
		t.Errorf("scheme = %q, want the one in the did document", got.Scheme)
	}
	if got.Host != want.Host {
		t.Errorf("host = %q, want %q", got.Host, want.Host)
	}
	if wantDid := "did:web:127.0.0.1%3A" + want.Host[len("127.0.0.1:"):]; string(got.Did) != wantDid {
		t.Errorf("did = %q, want %q", got.Did, wantDid)
	}
}

type purgeCounter struct {
	identity.Directory
	purged int
}

func (d *purgeCounter) Purge(ctx context.Context, a syntax.AtIdentifier) error {
	d.purged++
	return d.Directory.Purge(ctx, a)
}

func TestKnotOfFreshDropsTheCachedDocumentOncePerCooldown(t *testing.T) {
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: testRepo, Services: map[string]identity.ServiceEndpoint{
		"tangled_knot": {Type: "TangledKnot", URL: "https://knot.test"},
	}})
	counted := &purgeCounter{Directory: dir}
	c := New(counted, nil, false)

	for range 3 {
		if k, err := c.KnotOfFresh(context.Background(), testRepo); err != nil || k.Host != "knot.test" {
			t.Fatalf("KnotOfFresh = %+v, %v, want knot.test", k, err)
		}
	}
	if counted.purged != 1 {
		t.Fatalf("document dropped %d times, want once within the cooldown", counted.purged)
	}
}

func TestKnotOfWithoutService(t *testing.T) {
	for name, services := range map[string]map[string]identity.ServiceEndpoint{
		"none":              {},
		"wrong type":        {"tangled_knot": {Type: "Other", URL: "https://knot.test"}},
		"legacy wrong type": {"atproto_pds": {Type: "Other", URL: "https://knot.test"}},
	} {
		t.Run(name, func(t *testing.T) {
			c, _ := testClient(t, http.NotFoundHandler(), services)
			if _, err := c.KnotOf(context.Background(), testRepo); !errors.Is(err, ErrNoKnot) {
				t.Errorf("err = %v, want ErrNoKnot", err)
			}
		})
	}
}

func TestKnotOfFallsBackToTheLegacyPdsService(t *testing.T) {
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: testRepo, Services: map[string]identity.ServiceEndpoint{
		"atproto_pds": {Type: "AtprotoPersonalDataServer", URL: "https://knot1.test"},
	}})
	k, err := New(dir, nil, false).KnotOf(context.Background(), testRepo)
	if err != nil || k.Host != "knot1.test" {
		t.Errorf("knot = %+v, err %v, want the legacy pds endpoint", k, err)
	}
}

func TestKnotOfRefusesPlainHTTPUnlessDev(t *testing.T) {
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: testRepo, Services: map[string]identity.ServiceEndpoint{
		"tangled_knot": {Type: "TangledKnot", URL: "http://knot.test"},
	}})
	if _, err := New(dir, nil, false).KnotOf(context.Background(), testRepo); !errors.Is(err, ErrNoKnot) {
		t.Errorf("prod err = %v, want ErrNoKnot", err)
	}
	if k, err := New(dir, nil, true).KnotOf(context.Background(), testRepo); err != nil || k.Scheme != "http" {
		t.Errorf("dev knot = %+v, err %v, want the http endpoint", k, err)
	}
}

func TestGetRecordCapsTheResponseBody(t *testing.T) {
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		fmt.Fprintf(w, `{"cid":"bafy","value":{"pad":"%s"}}`, strings.Repeat("x", maxResponseBody))
	}), nil)
	var out map[string]string
	if err := c.GetRecord(context.Background(), k, testRepo, "org.tangled.repo", "self", &out); err == nil {
		t.Error("a body past the cap decoded")
	}
}

func TestGetRecord(t *testing.T) {
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		q := r.URL.Query()
		if r.URL.Path != "/xrpc/com.atproto.repo.getRecord" || q.Get("repo") != string(testRepo) || q.Get("collection") != "org.tangled.repo" {
			t.Errorf("unexpected request %s", r.URL)
		}
		switch q.Get("rkey") {
		case "self":
			json.NewEncoder(w).Encode(map[string]any{"uri": "at://x", "cid": "bafy", "value": map[string]any{"spindle": "spindle.test"}})
		case "gone":
			w.WriteHeader(http.StatusBadRequest)
			json.NewEncoder(w).Encode(map[string]string{"error": "RecordNotFound", "message": "nope"})
		case "proxied":
			http.NotFound(w, r)
		default:
			w.WriteHeader(http.StatusInternalServerError)
		}
	}), nil)

	var out struct{ Spindle string }
	err := c.GetRecord(context.Background(), k, testRepo, "org.tangled.repo", "self", &out)
	if err != nil || out.Spindle != "spindle.test" {
		t.Fatalf("got out=%+v err=%v", out, err)
	}
	if err := c.GetRecord(context.Background(), k, testRepo, "org.tangled.repo", "gone", &out); !errors.Is(err, ErrNotFound) {
		t.Errorf("missing record err = %v, want ErrNotFound", err)
	}
	if err := c.GetRecord(context.Background(), k, testRepo, "org.tangled.repo", "boom", &out); err == nil || errors.Is(err, ErrNotFound) {
		t.Errorf("server error err = %v, want a plain error", err)
	}
	if err := c.GetRecord(context.Background(), k, testRepo, "org.tangled.repo", "proxied", &out); err == nil || errors.Is(err, ErrNotFound) {
		t.Errorf("bare 404 err = %v, want a plain error", err)
	}
}

func TestListRecordKeysFollowsCursor(t *testing.T) {
	pages := map[string]struct {
		keys []string
		next string
	}{
		"":   {[]string{"a", "b"}, "c1"},
		"c1": {[]string{"c"}, ""},
	}
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		p := pages[r.URL.Query().Get("cursor")]
		records := []map[string]any{}
		for _, key := range p.keys {
			records = append(records, map[string]any{"uri": fmt.Sprintf("at://%s/org.tangled.collaborator/%s", testRepo, key), "value": map[string]string{"k": key}})
		}
		json.NewEncoder(w).Encode(map[string]any{"records": records, "cursor": p.next})
	}), nil)

	got, err := c.ListRecordKeys(context.Background(), k, testRepo, "org.tangled.collaborator")
	if err != nil || fmt.Sprint(got) != "[a b c]" {
		t.Errorf("got %v, err %v, want [a b c]", got, err)
	}
}

func TestListRecordKeysErrorsPastTheCapInsteadOfReturningAPartialList(t *testing.T) {
	requests := 0
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requests++
		uri := fmt.Sprintf("at://%s/org.tangled.collaborator/did:plc:c%d", testRepo, requests)
		json.NewEncoder(w).Encode(map[string]any{"records": []map[string]any{{"uri": uri}}, "cursor": "more"})
	}), nil)

	got, err := c.ListRecordKeys(context.Background(), k, testRepo, "org.tangled.collaborator")
	if err == nil || got != nil {
		t.Fatalf("got %v, err %v, want an error and no keys", got, err)
	}
	if requests != maxListPages {
		t.Errorf("requests = %d, want %d", requests, maxListPages)
	}
}

func TestASignedClientAddressesEveryKnotReadToTheRepo(t *testing.T) {
	var mu sync.Mutex
	auth := map[string]string{}
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		auth[r.URL.Path] = r.Header.Get("Authorization")
		mu.Unlock()
		w.WriteHeader(http.StatusBadRequest)
		fmt.Fprint(w, `{"error":"RecordNotFound"}`)
	}), nil)
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	signer, err := serviceauth.NewSigner("did:web:spindle.test", key.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	c.SignedBy(signer)

	ctx := context.Background()
	const collection = syntax.NSID("org.tangled.repo.manifest")
	_ = c.GetRecord(ctx, k, testRepo, collection, ManifestRkey, nil)
	_, _ = c.ListRecordKeys(ctx, k, testRepo, collection)
	_, _ = c.RepoDeleted(ctx, k, testRepo)
	_, _ = c.ListRecordVersions(ctx, k, testRepo, collection, ManifestRkey)
	_, _ = c.Git(k, testRepo).Caps(ctx)

	for path, lxm := range map[string]string{
		"/xrpc/com.atproto.repo.getRecord":          "com.atproto.repo.getRecord",
		"/xrpc/com.atproto.repo.listRecords":        "com.atproto.repo.listRecords",
		"/xrpc/com.atproto.sync.getRepoStatus":      "com.atproto.sync.getRepoStatus",
		"/xrpc/org.tangled.repo.listRecordVersions": "org.tangled.repo.listRecordVersions",
		"/" + testRepo.String() + "/info/refs":      "org.tangled.git.uploadPack",
	} {
		claims := bearerClaims(t, auth[path])
		if claims.Iss != "did:web:spindle.test" || claims.Aud != testRepo.String() || claims.Lxm != lxm {
			t.Errorf("%s token = %+v, want spindle's, for the repo and %s", path, claims, lxm)
		}
	}

	clear(auth)
	_ = c.PdsRecord(ctx, Pds{Host: k.Host, Scheme: "http"}, testRepo, collection, ManifestRkey, nil)
	if got := auth["/xrpc/com.atproto.repo.getRecord"]; got != "" {
		t.Errorf("a pds read sent %q, want no knot token on it", got)
	}
}

func TestSignGitGivesGitTheRepoToken(t *testing.T) {
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	signer, err := serviceauth.NewSigner("did:web:spindle.test", key.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	c := New(nil, nil, false).SignedBy(signer)
	cloneURL := c.CloneURL(Knot{Host: "knot.test"}, testRepo)

	env := gitutil.Command(c.SignGit(context.Background(), cloneURL), "version").Env
	key0 := "GIT_CONFIG_KEY_0=http." + cloneURL + ".extraHeader"
	i := slices.Index(env, key0)
	if i < 0 || !strings.HasPrefix(env[i+1], "GIT_CONFIG_VALUE_0=Authorization: ") {
		t.Fatalf("env = %v, want a header for %s", env, cloneURL)
	}
	header, _ := strings.CutPrefix(env[i+1], "GIT_CONFIG_VALUE_0=Authorization: ")
	if got := bearerClaims(t, header); got.Aud != testRepo.String() || got.Lxm != "org.tangled.git.uploadPack" {
		t.Errorf("token = %+v, want one for the repo's uploadPack", got)
	}

	local := gitutil.Command(c.SignGit(context.Background(), "/srv/repos/source"), "version").Env
	if slices.ContainsFunc(local, func(v string) bool { return strings.HasPrefix(v, "GIT_CONFIG_") }) {
		t.Errorf("a local path got git config %v, want none", local)
	}
}

type claims struct {
	Iss, Aud, Lxm string
}

func bearerClaims(t *testing.T, header string) claims {
	t.Helper()
	token, ok := strings.CutPrefix(header, "Bearer ")
	parts := strings.Split(token, ".")
	if !ok || len(parts) != 3 {
		t.Errorf("authorization = %q, want a bearer jwt", header)
		return claims{}
	}
	payload, err := base64.RawURLEncoding.DecodeString(parts[1])
	if err != nil {
		t.Fatal(err)
	}
	var c claims
	if err := json.Unmarshal(payload, &c); err != nil {
		t.Fatal(err)
	}
	return c
}

func TestARedirectDropsTheKnotToken(t *testing.T) {
	var got string
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/elsewhere" {
			got = r.Header.Get("Authorization")
			return
		}
		http.Redirect(w, r, "/elsewhere", http.StatusFound)
	}))
	t.Cleanup(srv.Close)
	req, _ := http.NewRequest(http.MethodGet, srv.URL, nil)
	req.Header.Set("Authorization", "Bearer token")
	resp, err := HTTPClient(true).Do(req)
	if err != nil {
		t.Fatal(err)
	}
	resp.Body.Close()
	if got != "" {
		t.Errorf("the redirect target got %q, want no token", got)
	}
}

func TestKnotSchemeBeatsDevFlag(t *testing.T) {
	k := Knot{Host: "knot.test", Scheme: "https"}
	if got := New(nil, nil, true).CloneURL(k, testRepo); got != "https://knot.test/did:plc:repo" {
		t.Errorf("clone url = %q, want the knot's own scheme", got)
	}
}

func TestHTTPClientRefusesInternalAddressesUnlessDev(t *testing.T) {
	handler := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		json.NewEncoder(w).Encode(map[string]any{"cid": "bafy", "value": map[string]string{}})
	})
	srv := httptest.NewServer(handler)
	t.Cleanup(srv.Close)
	u, _ := url.Parse(srv.URL)
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: testRepo, Services: map[string]identity.ServiceEndpoint{
		"tangled_knot": {Type: "TangledKnot", URL: srv.URL},
	}})

	for _, dev := range []bool{false, true} {
		c := New(dir, HTTPClient(dev), dev)
		k := Knot{Host: u.Host, Scheme: "http"}
		err := c.GetRecord(context.Background(), k, testRepo, "org.tangled.repo.manifest", "self", nil)
		if refused := err != nil; refused == dev {
			t.Errorf("dev=%v: err = %v, want a refusal only when not dev", dev, err)
		}
	}
}

func TestCloneURL(t *testing.T) {
	cases := []struct {
		host string
		dev  bool
		want string
	}{
		{"knot.test:8443", false, "https://knot.test:8443/did:plc:repo"},
		{"knot.test:8443", true, "https://knot.test:8443/did:plc:repo"},
		{"localhost:6000", false, "https://localhost:6000/did:plc:repo"},
		{"localhost:6000", true, "http://localhost:6000/did:plc:repo"},
		{"127.0.0.1:6000", true, "http://127.0.0.1:6000/did:plc:repo"},
		{"[::1]:6000", true, "http://[::1]:6000/did:plc:repo"},
	}
	for _, c := range cases {
		if got := New(nil, nil, c.dev).CloneURL(Knot{Host: c.host}, testRepo); got != c.want {
			t.Errorf("%s dev=%v: clone url = %q, want %q", c.host, c.dev, got, c.want)
		}
	}
}

func TestAuthorityKnotDoesNotPurgeOnHealthyResolution(t *testing.T) {
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: testRepo, Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: "https://knot.test"}}})
	counted := &purgeCounter{Directory: dir}
	c := New(counted, nil, false)
	for range 3 {
		if _, err := c.AuthorityKnot(context.Background(), testRepo); err != nil {
			t.Fatal(err)
		}
	}
	if counted.purged != 0 {
		t.Fatalf("healthy lookups purged %d documents", counted.purged)
	}
}
