package nixcache

import (
	"context"
	"crypto/rsa"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/golang-jwt/jwt/v5"

	"tangled.org/core/spindle/quota"
)

const (
	testRepoDID  = "did:plc:z72i7hdynmk6r22z27h6tvur"
	testOwnerDID = "did:plc:ownerxxxxxxxxxxxxxxxxxxx"
	testRun      = "3m2abc/build"
)

type fakeAttic struct {
	mu         sync.Mutex
	creates    map[string]int
	retentions map[string]string
	setupPerms []map[string]map[string]any
}

func newIssuer(t *testing.T) (*Issuer, *fakeAttic, *rsa.PrivateKey) {
	t.Helper()
	key := testKey(t)
	fake := &fakeAttic{creates: map[string]int{}, retentions: map[string]string{}}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(r.Body)
		name := strings.TrimPrefix(r.URL.Path, "/_api/v1/cache-config/")
		token := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
		if _, err := jwt.Parse(token, func(*jwt.Token) (any, error) { return &key.PublicKey, nil }); err != nil {
			http.Error(w, err.Error(), http.StatusUnauthorized)
			return
		}
		perms := atticPerms(t, key, token)
		fake.mu.Lock()
		defer fake.mu.Unlock()
		fake.setupPerms = append(fake.setupPerms, perms)
		switch r.Method {
		case http.MethodPost:
			fake.creates[name]++
		case http.MethodPatch:
			fake.retentions[name] = string(body)
		case http.MethodGet:
			io.WriteString(w, `{"public_key":"`+name+`:AAAA="}`)
		}
	}))
	t.Cleanup(srv.Close)
	return &Issuer{Client: Client{BaseURL: srv.URL, HTTP: srv.Client()}, Key: key}, fake, key
}

func atticPerms(t *testing.T, key *rsa.PrivateKey, token string) map[string]map[string]any {
	t.Helper()
	attic := parseClaims(t, key, token)["https://jwt.attic.rs/v1"].(map[string]any)["caches"].(map[string]any)
	perms := map[string]map[string]any{}
	for name, p := range attic {
		perms[name] = p.(map[string]any)
	}
	return perms
}

func TestIssuerGrantTokens(t *testing.T) {
	issuer, _, key := newIssuer(t)
	exp := time.Now().Add(time.Hour).Truncate(time.Second)

	grant, err := issuer.Grant(context.Background(), testRepoDID, testOwnerDID, testRun, true, exp)
	if err != nil {
		t.Fatal(err)
	}
	if grant.Cache != "plc-z72i7hdynmk6r22z27h6tvur" || grant.PublicKey != grant.Cache+":AAAA=" {
		t.Errorf("grant = %+v", grant)
	}
	for name, token := range map[string]string{"pull": grant.PullToken, "push": grant.PushToken} {
		perms := atticPerms(t, key, token)
		if len(perms) != 1 || perms[grant.Cache] == nil {
			t.Fatalf("%s token caches = %v, want only %s", name, perms, grant.Cache)
		}
		if got := parseClaims(t, key, token)["sub"]; got != testRun {
			t.Errorf("%s token sub = %v, want the run %s", name, got, testRun)
		}
		if got := int64(parseClaims(t, key, token)["exp"].(float64)); got != exp.Unix() {
			t.Errorf("%s token exp = %d, want %d", name, got, exp.Unix())
		}
	}
	if p := atticPerms(t, key, grant.PullToken)[grant.Cache]; len(p) != 1 || p["r"] != 1.0 {
		t.Errorf("pull token perms = %v, want r only", p)
	}
	if p := atticPerms(t, key, grant.PushToken)[grant.Cache]; len(p) != 2 || p["r"] != 1.0 || p["w"] != 1.0 {
		t.Errorf("push token perms = %v, want r and w", p)
	}

	untrusted, err := issuer.Grant(context.Background(), testRepoDID, testOwnerDID, testRun, false, exp)
	if err != nil {
		t.Fatal(err)
	}
	if untrusted.PushToken != "" {
		t.Error("untrusted grant carries a push token")
	}
	if p := atticPerms(t, key, untrusted.PullToken)[untrusted.Cache]; len(p) != 1 || p["r"] != 1.0 {
		t.Errorf("untrusted pull token perms = %v, want r only", p)
	}
}

type scopedLimits map[quota.Scope]map[string]int64

func (l scopedLimits) LimitFor(_ context.Context, scope quota.Scope, did, resource string) (*int64, error) {
	if limit, ok := l[scope][did]; ok && resource == quota.ResourceCacheStorageBytes {
		return &limit, nil
	}
	return nil, nil
}

type recordedGrants struct {
	liveGrants
	expires []time.Time
	lives   []time.Duration
}

func (g *recordedGrants) RecordNixGrant(_ context.Context, expires time.Time, life time.Duration) error {
	g.expires = append(g.expires, expires)
	g.lives = append(g.lives, life)
	return nil
}

func TestIssuerRecordsEachGrantsLife(t *testing.T) {
	issuer, _, _ := newIssuer(t)
	grants := &recordedGrants{}
	issuer.Grants = grants
	exp := time.Now().Add(20 * time.Minute)
	for _, trusted := range []bool{true, false} {
		if _, err := issuer.Grant(context.Background(), testRepoDID, testOwnerDID, testRun, trusted, exp); err != nil {
			t.Fatal(err)
		}
	}
	if len(grants.expires) != 2 {
		t.Fatalf("recorded %d grants, want one per token pair", len(grants.expires))
	}
	for i, life := range grants.lives {
		if !grants.expires[i].Equal(exp) || life <= 19*time.Minute || life > 20*time.Minute {
			t.Errorf("grant %d recorded as expiring %s with life %s, want %s and about 20m", i, grants.expires[i], life, exp)
		}
	}
}

func TestIssuerCapsATrustedRunsUploads(t *testing.T) {
	issuer, _, _ := newIssuer(t)
	issuer.RunUploadBytes = 1000
	limitedOwner, otherRepo := "did:plc:limitedownerxxxxxxxxxxxx", "did:plc:abcdefghijklmnopqrstuvwx"
	issuer.Limits = scopedLimits{
		quota.ScopeRepo: {testRepoDID: 100},
		quota.ScopeUser: {limitedOwner: 30},
	}
	exp := time.Now().Add(time.Hour)

	tests := []struct {
		name    string
		repoDID string
		owner   string
		trusted bool
		want    int64
	}{
		{"repo with a limit: twice it", testRepoDID, testOwnerDID, true, 200},
		{"owner with a lower limit: twice that", testRepoDID, limitedOwner, true, 60},
		{"only the owner has a limit", otherRepo, limitedOwner, true, 60},
		{"neither has one: the default", otherRepo, testOwnerDID, true, 1000},
		{"untrusted run: nothing to cap", testRepoDID, testOwnerDID, false, 0},
	}
	for _, tt := range tests {
		grant, err := issuer.Grant(context.Background(), tt.repoDID, tt.owner, testRun, tt.trusted, exp)
		if err != nil {
			t.Fatal(err)
		}
		if grant.MaxUploadBytes != tt.want {
			t.Errorf("%s: upload cap = %d, want %d", tt.name, grant.MaxUploadBytes, tt.want)
		}
	}
}

func TestIssuerCreatesEachCacheOnce(t *testing.T) {
	issuer, fake, _ := newIssuer(t)
	ctx := context.Background()
	exp := time.Now().Add(time.Hour)
	const target = "plc-z72i7hdynmk6r22z27h6tvur"

	for _, trusted := range []bool{true, false, true} {
		if _, err := issuer.Grant(ctx, testRepoDID, testOwnerDID, testRun, trusted, exp); err != nil {
			t.Fatal(err)
		}
	}
	if len(fake.setupPerms) != 3 {
		t.Fatalf("saw %d setup requests, want create, retention and read", len(fake.setupPerms))
	}
	for _, p := range fake.setupPerms {
		got := p[target]
		if len(p) != 1 || got["cc"] != 1.0 || got["r"] != 1.0 || got["cr"] != 1.0 || got["cq"] != 1.0 || len(got) != 4 {
			t.Errorf("setup token perms = %v, want cc+r+cr+cq on the target cache only", p)
		}
	}
	if got, want := fake.retentions[target], `{"retention_period":{"Period":0}}`; got != want {
		t.Errorf("retention patch = %q, want %q", got, want)
	}
	if _, err := issuer.Grant(ctx, "did:plc:abcdefghijklmnopqrstuvwx", testOwnerDID, testRun, false, exp); err != nil {
		t.Fatal(err)
	}
	if got := fake.creates[target]; got != 1 {
		t.Errorf("target cache created %d times, want 1", got)
	}
	if got := len(fake.creates); got != 2 {
		t.Errorf("created %v, want one cache per repo", fake.creates)
	}
}

func TestIssuerRetriesAfterAtticFails(t *testing.T) {
	key := testKey(t)
	fail := true
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if fail {
			http.Error(w, "down", http.StatusBadGateway)
			return
		}
		io.WriteString(w, `{"public_key":"k:AAAA="}`)
	}))
	t.Cleanup(srv.Close)
	issuer := &Issuer{Client: Client{BaseURL: srv.URL}, Key: key}
	exp := time.Now().Add(time.Hour)

	if _, err := issuer.Grant(context.Background(), testRepoDID, testOwnerDID, testRun, true, exp); err == nil {
		t.Fatal("grant succeeded with attic down")
	}
	fail = false
	if _, err := issuer.Grant(context.Background(), testRepoDID, testOwnerDID, testRun, true, exp); err != nil {
		t.Fatalf("grant after recovery: %v", err)
	}
}

func TestIssuerSlowCacheDoesNotBlockOtherGrants(t *testing.T) {
	key := testKey(t)
	const slowRepo = "did:plc:abcdefghijklmnopqrstuvwx"
	slowName, _ := CacheName(slowRepo)
	entered := make(chan struct{})
	release := make(chan struct{})
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method == http.MethodPost && strings.HasSuffix(r.URL.Path, slowName) {
			close(entered)
			<-release
		}
		io.WriteString(w, `{"public_key":"k:AAAA="}`)
	}))
	t.Cleanup(srv.Close)
	t.Cleanup(func() {
		select {
		case <-release:
		default:
			close(release)
		}
	})
	issuer := &Issuer{Client: Client{BaseURL: srv.URL}, Key: key}
	exp := time.Now().Add(time.Hour)

	slowDone := make(chan error, 1)
	go func() {
		_, err := issuer.Grant(context.Background(), slowRepo, testOwnerDID, testRun, true, exp)
		slowDone <- err
	}()
	<-entered

	granted := make(chan error, 1)
	go func() {
		_, err := issuer.Grant(context.Background(), testRepoDID, testOwnerDID, testRun, true, exp)
		granted <- err
	}()
	select {
	case err := <-granted:
		if err != nil {
			t.Fatal(err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("a grant for another repo waited on a slow cache setup")
	}
	close(release)
	if err := <-slowDone; err != nil {
		t.Fatal(err)
	}
}
