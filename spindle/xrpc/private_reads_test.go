package xrpc

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/websocket"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/xrpc/serviceauth"
)

func newPrivateReadsServer(t *testing.T, private bool) (srv *httptest.Server, query string, sign func(iss syntax.DID, lxm string) string) {
	t.Helper()
	x, id, repo := newOrgPipelineXrpc(t)
	other := syntax.DID("did:plc:someoneelse")
	priv, dir := newKeyDirectory(t, syntax.DID(repo), other)
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()
	x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), dir, bannedTestAudience)
	if err := x.Db.SetRepoPrivate(syntax.DID(repo), private); err != nil {
		t.Fatal(err)
	}
	srv = httptest.NewServer(x.Router())
	t.Cleanup(srv.Close)
	sign = func(iss syntax.DID, lxm string) string {
		t.Helper()
		nsid := syntax.NSID(lxm)
		token, err := auth.SignServiceAuth(iss, bannedTestAudience, time.Minute, &nsid, priv)
		if err != nil {
			t.Fatal(err)
		}
		return token
	}
	return srv, "?repo=" + repo + "&pipeline=" + id.String(), sign
}

func TestAPrivateRepoShowsItsPipelinesOnlyToTheKnotsReadTokens(t *testing.T) {
	get := org_tangled.CiGetPipelineNSID
	repo := syntax.DID("did:plc:orgpipelinerepo")
	for _, tc := range []struct {
		name    string
		private bool
		header  func(sign func(syntax.DID, string) string) string
		query   func(sign func(syntax.DID, string) string) string
		want    int
	}{
		{"a public repo needs no token", false, nil, nil, http.StatusOK},
		{"no token", true, nil, nil, http.StatusNotFound},
		{"the repo's token for this method", true, func(s func(syntax.DID, string) string) string { return s(repo, get) }, nil, http.StatusOK},
		{"the repo's token in the url doesn't count", true, nil, func(s func(syntax.DID, string) string) string { return s(repo, get) }, http.StatusNotFound},
		{"the repo's token for another method", true, func(s func(syntax.DID, string) string) string { return s(repo, org_tangled.CiQueryPipelinesNSID) }, nil, http.StatusNotFound},
		{"someone else's own token", true, func(s func(syntax.DID, string) string) string { return s("did:plc:someoneelse", get) }, nil, http.StatusNotFound},
		{"garbage", true, func(func(syntax.DID, string) string) string { return "nope" }, nil, http.StatusNotFound},
	} {
		t.Run(tc.name, func(t *testing.T) {
			srv, q, sign := newPrivateReadsServer(t, tc.private)
			if tc.query != nil {
				q += "&token=" + tc.query(sign)
			}
			req, _ := http.NewRequest(http.MethodGet, srv.URL+"/"+get+q, nil)
			if tc.header != nil {
				req.Header.Set("Authorization", "Bearer "+tc.header(sign))
			}
			resp, err := http.DefaultClient.Do(req)
			if err != nil {
				t.Fatal(err)
			}
			resp.Body.Close()
			if resp.StatusCode != tc.want {
				t.Fatalf("getPipeline = %d, want %d", resp.StatusCode, tc.want)
			}
		})
	}
}

func TestAPrivateRepoUpgradesTheLogStreamOnlyWithAReadToken(t *testing.T) {
	srv, q, sign := newPrivateReadsServer(t, true)
	url := "ws" + strings.TrimPrefix(srv.URL, "http") + "/" + org_tangled.CiSubscribePipelineLogsNSID + q

	if conn, resp, err := websocket.DefaultDialer.Dial(url, nil); err == nil {
		conn.Close()
		t.Fatal("upgraded without a token")
	} else if resp == nil || resp.StatusCode != http.StatusNotFound {
		t.Fatalf("no token: %v, %v", resp, err)
	}

	token := sign("did:plc:orgpipelinerepo", org_tangled.CiSubscribePipelineLogsNSID)
	if conn, _, err := websocket.DefaultDialer.Dial(url+"&token="+token, nil); err == nil {
		conn.Close()
		t.Fatal("upgraded with the token in the url")
	}

	dialer := websocket.Dialer{Subprotocols: []string{TokenProtocol, token}}
	conn, _, err := dialer.Dial(url, nil)
	if err != nil {
		t.Fatalf("with a read token: %v", err)
	}
	defer conn.Close()
	if got := conn.Subprotocol(); got != TokenProtocol {
		t.Fatalf("protocol = %q, want only the marker back", got)
	}
}

func TestARefusedPrivateReadLooksLikeARepoSpindleNeverHeardOf(t *testing.T) {
	srv, q, sign := newPrivateReadsServer(t, true)
	repo := syntax.DID("did:plc:orgpipelinerepo")
	ghost := "did:plc:zzzzzzzzzzzzzzzzzzzzzzzz"
	answer := func(nsid, query, token string) string {
		t.Helper()
		req, _ := http.NewRequest(http.MethodGet, srv.URL+"/"+nsid+query, nil)
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		body, _ := io.ReadAll(resp.Body)
		return fmt.Sprintf("%d %s", resp.StatusCode, body)
	}
	var reads []string
	for nsid, class := range privacyClasses() {
		if class.kind == privateRead {
			reads = append(reads, nsid)
		}
	}
	if len(reads) == 0 {
		t.Fatal("no private reads in the privacy classes")
	}
	for _, nsid := range reads {
		query := q + "&workflow=ci.yml"
		want := answer(nsid, strings.Replace(query, repo.String(), ghost, 1), "")
		for name, token := range map[string]string{
			"no token":               "",
			"someone else's token":   sign("did:plc:someoneelse", nsid),
			"an issuer nobody knows": sign("did:web:nonexistent.invalid", nsid),
		} {
			if got := answer(nsid, query, token); got != want {
				t.Errorf("%s with %s = %s, want what an unknown repo gets: %s", nsid, name, got, want)
			}
		}
	}
}

type downDirectory struct {
	*identity.MockDirectory
	down syntax.DID
}

func (d *downDirectory) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if did == d.down {
		return nil, identity.ErrDIDResolutionFailed
	}
	return d.MockDirectory.LookupDID(ctx, did)
}

func TestAPrivateReadWithAnUnreachableRepoDidLooksLikeAMissingRepo(t *testing.T) {
	x, id, repo := newOrgPipelineXrpc(t)
	priv, dir := newKeyDirectory(t)
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()
	x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), &downDirectory{MockDirectory: dir, down: syntax.DID(repo)}, bannedTestAudience)
	if err := x.Db.SetRepoPrivate(syntax.DID(repo), true); err != nil {
		t.Fatal(err)
	}
	srv := httptest.NewServer(x.Router())
	t.Cleanup(srv.Close)
	get := org_tangled.CiGetPipelineNSID
	nsid := syntax.NSID(get)
	token, err := auth.SignServiceAuth(syntax.DID(repo), bannedTestAudience, time.Minute, &nsid, priv)
	if err != nil {
		t.Fatal(err)
	}
	answer := func(repo, token string) string {
		t.Helper()
		req, _ := http.NewRequest(http.MethodGet, srv.URL+"/"+get+"?repo="+repo+"&pipeline="+id.String(), nil)
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		body, _ := io.ReadAll(resp.Body)
		return fmt.Sprintf("%d %s", resp.StatusCode, body)
	}
	want := answer("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz", "")
	if got := answer(repo, token); got != want {
		t.Fatalf("a token from an unreachable repo did = %s, want what an unknown repo gets: %s", got, want)
	}
}

func TestALogStreamFindsItsTokenPastAnotherAuthorizationScheme(t *testing.T) {
	srv, q, sign := newPrivateReadsServer(t, true)
	url := "ws" + strings.TrimPrefix(srv.URL, "http") + "/" + org_tangled.CiSubscribePipelineLogsNSID + q
	token := sign("did:plc:orgpipelinerepo", org_tangled.CiSubscribePipelineLogsNSID)
	dialer := websocket.Dialer{Subprotocols: []string{TokenProtocol, token}}
	conn, resp, err := dialer.Dial(url, http.Header{"Authorization": {"Basic dXNlcjpwYXNz"}})
	if err != nil {
		t.Fatalf("with a read token and basic auth: %v, %v", resp, err)
	}
	conn.Close()
}

type plcDirectory struct {
	identity.Directory
	mu      sync.Mutex
	idents  map[syntax.DID]identity.Identity
	open    chan struct{}
	lookups atomic.Int64
}

func newPLCDirectory() *plcDirectory {
	open := make(chan struct{})
	close(open)
	return &plcDirectory{idents: map[syntax.DID]identity.Identity{}, open: open}
}

func (d *plcDirectory) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	d.mu.Lock()
	open := d.open
	d.mu.Unlock()
	select {
	case <-open:
	case <-ctx.Done():
		return nil, ctx.Err()
	}
	d.lookups.Add(1)
	d.mu.Lock()
	defer d.mu.Unlock()
	ident, ok := d.idents[did]
	if !ok {
		return nil, identity.ErrDIDNotFound
	}
	return &ident, nil
}

func (d *plcDirectory) setKey(t *testing.T, did syntax.DID, priv atcrypto.PrivateKey) {
	t.Helper()
	pub, err := priv.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	d.mu.Lock()
	defer d.mu.Unlock()
	d.idents[did] = identity.Identity{DID: did, Keys: map[string]identity.VerificationMethod{
		"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
	}}
}

func (d *plcDirectory) hold() (release func()) {
	open := make(chan struct{})
	d.mu.Lock()
	d.open = open
	d.mu.Unlock()
	return sync.OnceFunc(func() { close(open) })
}

func (d *plcDirectory) waitForLookups(t *testing.T, want int64) {
	t.Helper()
	deadline := time.Now().Add(5 * time.Second)
	for d.lookups.Load() < want {
		if time.Now().After(deadline) {
			t.Fatalf("%d lookups reached the directory, want %d", d.lookups.Load(), want)
		}
		time.Sleep(10 * time.Millisecond)
	}
	time.Sleep(50 * time.Millisecond)
	if got := d.lookups.Load(); got != want {
		t.Fatalf("%d lookups reached the directory, want %d", got, want)
	}
}

func newCachedReadsServer(t *testing.T) (plc *plcDirectory, repo syntax.DID, read func(priv atcrypto.PrivateKey) int) {
	t.Helper()
	x, id, r := newOrgPipelineXrpc(t)
	repo = syntax.DID(r)
	owner, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	plc = newPLCDirectory()
	plc.setKey(t, repo, owner)
	cache := identity.NewCacheDirectory(plc, 100, time.Hour, time.Minute, time.Minute)
	if _, err := cache.LookupDID(context.Background(), repo); err != nil {
		t.Fatal(err)
	}
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()
	x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), cache, bannedTestAudience)
	if err := x.Db.SetRepoPrivate(repo, true); err != nil {
		t.Fatal(err)
	}
	srv := httptest.NewServer(x.Router())
	t.Cleanup(srv.Close)
	get := syntax.NSID(org_tangled.CiGetPipelineNSID)
	client := &http.Client{Timeout: 2 * time.Second}
	read = func(priv atcrypto.PrivateKey) int {
		t.Helper()
		token, err := auth.SignServiceAuth(repo, bannedTestAudience, time.Minute, &get, priv)
		if err != nil {
			t.Fatal(err)
		}
		req, _ := http.NewRequest(http.MethodGet, srv.URL+"/"+get.String()+"?repo="+r+"&pipeline="+id.String(), nil)
		req.Header.Set("Authorization", "Bearer "+token)
		resp, err := client.Do(req)
		if err != nil {
			t.Fatalf("the read waited on the directory: %v", err)
		}
		resp.Body.Close()
		return resp.StatusCode
	}
	return plc, repo, read
}

func TestAForgedReadTokenAnswersWithoutWaitingOnTheDirectory(t *testing.T) {
	plc, _, read := newCachedReadsServer(t)
	forger, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	release := plc.hold()
	defer release()
	if got := read(forger); got != http.StatusNotFound {
		t.Fatalf("a forged token = %d, want 404", got)
	}
	release()
	plc.waitForLookups(t, 2)
}

func TestARotatedRepoKeyFailsOneReadAndRefreshesBehindIt(t *testing.T) {
	plc, repo, read := newCachedReadsServer(t)
	rotated, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	plc.setKey(t, repo, rotated)
	if got := read(rotated); got != http.StatusNotFound {
		t.Fatalf("the first read after a rotation = %d, want 404 while the old key is cached", got)
	}
	plc.waitForLookups(t, 2)
	if got := read(rotated); got != http.StatusOK {
		t.Fatalf("the read after the refresh = %d, want 200", got)
	}
	if got := plc.lookups.Load(); got != 2 {
		t.Fatalf("%d lookups, want the warm one and one refresh", got)
	}
}

func TestForgedReadTokensRefreshTheRepoOnceAMinute(t *testing.T) {
	plc, _, read := newCachedReadsServer(t)
	forger, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	for range 2 {
		if got := read(forger); got != http.StatusNotFound {
			t.Fatalf("a forged token = %d, want 404", got)
		}
	}
	plc.waitForLookups(t, 2)
}
