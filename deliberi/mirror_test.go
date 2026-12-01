package deliberi

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/ipfs/go-cid"
	"github.com/ipld/go-car"
	carutil "github.com/ipld/go-car/util"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/deliberi/config"
	"tangled.org/core/repoident"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	testMirrorDid = syntax.DID("did:web:mirror.example")
	testKnotDid   = syntax.DID("did:web:knot.example")
	testSpace     = syntax.DID("did:plc:space")
)

type mirrorCall struct {
	nsid, proxy string
	query       url.Values
	iss         syntax.DID
	method      string
	body        []byte
}

type fakeMirror struct {
	t          *testing.T
	auth       *serviceauth.ServiceAuth
	mu         sync.Mutex
	calls      []mirrorCall
	status     int
	statusOnce int
	body       map[string]string
}

func (m *fakeMirror) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	nsid := strings.TrimPrefix(r.URL.Path, "/xrpc/")
	token := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
	iss, err := m.auth.Verify(r.Context(), token, syntax.NSID(nsid))
	if err != nil {
		m.t.Errorf("%s: token rejected: %v", nsid, err)
	}
	body, err := io.ReadAll(r.Body)
	if err != nil {
		m.t.Errorf("reading %s: %v", nsid, err)
	}
	m.mu.Lock()
	m.calls = append(m.calls, mirrorCall{
		nsid: nsid, proxy: r.Header.Get("atproto-proxy"), query: r.URL.Query(),
		iss: iss, method: r.Method, body: body,
	})
	statusOnce := m.statusOnce
	m.statusOnce = 0
	m.mu.Unlock()
	w.Header().Set("Content-Type", "application/json")
	if statusOnce != 0 {
		w.WriteHeader(statusOnce)
		fmt.Fprint(w, `{"error":"Unavailable"}`)
		return
	}
	if m.status != 0 {
		w.WriteHeader(m.status)
	}
	fmt.Fprint(w, m.body[nsid])
}

func (m *fakeMirror) only(t *testing.T) mirrorCall {
	t.Helper()
	m.mu.Lock()
	defer m.mu.Unlock()
	if len(m.calls) != 1 {
		t.Fatalf("mirror saw %d calls, want 1: %+v", len(m.calls), m.calls)
	}
	return m.calls[0]
}

func TestPrivateMirrorRetriesOneTransientRead(t *testing.T) {
	const method = "com.atproto.sync.getLatestCommit"
	for _, status := range []int{http.StatusServiceUnavailable, http.StatusTooManyRequests} {
		t.Run(http.StatusText(status), func(t *testing.T) {
			client, fake, _ := newTestMirrorClient(t, map[string]string{method: `{"rev":"the-tip"}`})
			fake.mu.Lock()
			fake.statusOnce = status
			fake.mu.Unlock()
			got, err := client.Tip(t.Context(), testKnotDid, testSpace)
			if err != nil || got != "the-tip" {
				t.Fatalf("Tip = %q, %v; want the-tip, nil", got, err)
			}
			fake.mu.Lock()
			defer fake.mu.Unlock()
			if len(fake.calls) != 2 || fake.calls[0].nsid != method || fake.calls[1].nsid != method {
				t.Fatalf("want two tip reads, got %+v", fake.calls)
			}
		})
	}
}

func newTestSigner(t *testing.T) (*serviceauth.Signer, *identity.MockDirectory) {
	t.Helper()
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	signer, err := serviceauth.NewSigner("did:web:deliberi.example", key.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	doc := signer.DIDDocument()
	directory := identity.NewMockDirectory()
	directory.Insert(identity.ParseIdentity(&doc))
	return signer, directory
}

func newTestMirrorClient(t *testing.T, body map[string]string) (*mirrorClient, *fakeMirror, *identity.MockDirectory) {
	t.Helper()
	signer, verifier := newTestSigner(t)
	fake := &fakeMirror{
		t:    t,
		auth: serviceauth.NewServiceAuth(slog.New(slog.NewTextHandler(io.Discard, nil)), verifier, testMirrorDid.String()),
		body: body,
	}
	srv := httptest.NewServer(fake)
	t.Cleanup(srv.Close)

	repos := identity.NewMockDirectory()
	client := newMirrorClient(srv.URL+"/", testMirrorDid, signer, repos, srv.Client(), srv.Client(), repoident.AllowHTTP)
	return client, fake, repos
}

const getBlocksNSID = "com.atproto.sync.getBlocks"

func recordCAR(t *testing.T, include bool) (string, string) {
	t.Helper()
	data := []byte("\xa1\x65title\x62hi")
	id, err := (cid.Prefix{Version: 1, Codec: cid.DagCBOR, MhType: 0x12, MhLength: 32}).Sum(data)
	if err != nil {
		t.Fatal(err)
	}
	var buf bytes.Buffer
	if err := car.WriteHeader(&car.CarHeader{Version: 1}, &buf); err != nil {
		t.Fatal(err)
	}
	if include {
		if err := carutil.LdWrite(&buf, id.Bytes(), data); err != nil {
			t.Fatal(err)
		}
	}
	return id.String(), buf.String()
}

func TestMirrorReadsNameTheKnotAndAreSignedForTheMirror(t *testing.T) {
	ctx := context.Background()
	id, car := recordCAR(t, true)
	knotProxy := string(testKnotDid) + "#tangled_knot"
	for name, test := range map[string]struct {
		nsid string
		body string
		call func(*mirrorClient) error
		want url.Values
	}{
		"tip": {
			nsid: "com.atproto.sync.getLatestCommit",
			body: `{"cid":"bafyreiaaaa","rev":"3jzfcijpj2z2a"}`,
			call: func(c *mirrorClient) error {
				rev, err := c.Tip(ctx, testKnotDid, testSpace)
				if rev != "3jzfcijpj2z2a" {
					t.Errorf("rev = %q", rev)
				}
				return err
			},
			want: url.Values{"did": {string(testSpace)}},
		},
		"describe": {
			nsid: "com.atproto.repo.describeRepo",
			body: `{"did":"did:plc:space","handle":"x","didDoc":{},"collections":["org.tangled.repo.manifest","org.tangled.track.ticket"],"handleIsCorrect":true}`,
			call: func(c *mirrorClient) error {
				collections, err := c.Collections(ctx, testKnotDid, testSpace)
				if strings.Join(collections, ",") != "org.tangled.repo.manifest,org.tangled.track.ticket" {
					t.Errorf("collections = %v", collections)
				}
				return err
			},
			want: url.Values{"repo": {string(testSpace)}},
		},
		"records": {
			nsid: "com.atproto.repo.listRecords",
			body: `{"records":[{"uri":"at://did:plc:space/org.tangled.track.ticket/a","cid":"bafyreiaaaa","value":{"title":"hi"}}],"cursor":"next"}`,
			call: func(c *mirrorClient) error {
				page, err := c.Records(ctx, testKnotDid, testSpace, "org.tangled.track.ticket", "from")
				if len(page.Records) != 1 || page.Cursor != "next" || string(page.Records[0].Value) != `{"title":"hi"}` {
					t.Errorf("page = %+v", page)
				}
				return err
			},
			want: url.Values{"repo": {string(testSpace)}, "collection": {"org.tangled.track.ticket"}, "cursor": {"from"}, "limit": {"100"}},
		},
		"record": {
			nsid: getBlocksNSID,
			body: car,
			call: func(c *mirrorClient) error {
				record, err := c.Record(ctx, testKnotDid, testSpace, id)
				if string(record) != `{"title":"hi"}` {
					t.Errorf("record = %s", record)
				}
				return err
			},
			want: url.Values{"did": {string(testSpace)}, "cids": {id}},
		},
		"ops": {
			nsid: org_tangled.SpaceListRepoOpsNSID,
			body: `{"ops":[{"action":"create","cid":"bafyreiaaaa","collection":"org.tangled.track.ticket","prev":null,"rev":"3jzfcijpj2z2b","rkey":"a"}],"cursor":"more"}`,
			call: func(c *mirrorClient) error {
				out, err := c.Ops(ctx, testKnotDid, testSpace, "3jzfcijpj2z2a", "")
				if err == nil && (len(out.Ops) != 1 || out.Ops[0].Rev != "3jzfcijpj2z2b" || *out.Cursor != "more") {
					t.Errorf("ops = %+v", out)
				}
				return err
			},
			want: url.Values{"space": {string(testSpace)}, "since": {"3jzfcijpj2z2a"}, "limit": {"1000"}},
		},
	} {
		t.Run(name, func(t *testing.T) {
			client, fake, _ := newTestMirrorClient(t, map[string]string{test.nsid: test.body})
			if err := test.call(client); err != nil {
				t.Fatal(err)
			}
			got := fake.only(t)
			if got.nsid != test.nsid || got.proxy != knotProxy || got.iss != "did:web:deliberi.example" {
				t.Errorf("mirror saw %+v, want %s proxied to %s from deliberi", got, test.nsid, knotProxy)
			}
			if got.query.Encode() != test.want.Encode() {
				t.Errorf("query = %v, want %v", got.query, test.want)
			}
		})
	}
}

func TestMirrorListsItsPrivateReposWithoutNamingAKnot(t *testing.T) {
	const nsid = org_tangled.TempRepoListPrivateReposNSID
	client, fake, _ := newTestMirrorClient(t, map[string]string{
		nsid: `{"spaces":[{"uri":"did:plc:space","expiresAt":"2026-11-20T00:00:00Z"},{"uri":"did:plc:other"}],"cursor":"did:plc:other"}`,
	})

	out, err := client.PrivateRepos(context.Background(), "from")
	if err != nil {
		t.Fatal(err)
	}
	if len(out.Spaces) != 2 || out.Spaces[0].Uri != "did:plc:space" || *out.Cursor != "did:plc:other" {
		t.Fatalf("spaces = %+v", out)
	}
	got := fake.only(t)
	if got.nsid != nsid || got.proxy != "" || got.iss != "did:web:deliberi.example" || got.query.Get("cursor") != "from" {
		t.Fatalf("mirror saw %+v", got)
	}
}

func TestMirrorErrorsTheWorkerActsOnAreNamed(t *testing.T) {
	ctx := context.Background()
	for name, test := range map[string]struct {
		nsid   string
		status int
		body   string
		call   func(*mirrorClient) error
		want   error
	}{
		"space gone": {
			nsid: org_tangled.SpaceListRepoOpsNSID, status: http.StatusBadRequest, body: `{"error":"SpaceNotFound"}`,
			call: func(c *mirrorClient) error {
				_, err := c.Ops(ctx, testKnotDid, testSpace, "3jzfcijpj2z2a", "")
				return err
			},
			want: errSpaceNotFound,
		},
		"since too old": {
			nsid: org_tangled.SpaceListRepoOpsNSID, status: http.StatusBadRequest, body: `{"error":"SinceTooOld"}`,
			call: func(c *mirrorClient) error {
				_, err := c.Ops(ctx, testKnotDid, testSpace, "3jzfcijpj2z2a", "")
				return err
			},
			want: errSinceTooOld,
		},
	} {
		t.Run(name, func(t *testing.T) {
			client, fake, _ := newTestMirrorClient(t, map[string]string{test.nsid: test.body})
			fake.status = test.status
			if err := test.call(client); !errors.Is(err, test.want) {
				t.Fatalf("err = %v, want %v", err, test.want)
			}
		})
	}

	t.Run("a failing mirror is nothing it can name", func(t *testing.T) {
		client, fake, _ := newTestMirrorClient(t, nil)
		fake.status = http.StatusBadGateway
		_, err := client.Ops(ctx, testKnotDid, testSpace, "3jzfcijpj2z2a", "")
		if err == nil || errors.Is(err, errSpaceNotFound) || errors.Is(err, errSinceTooOld) {
			t.Fatalf("err = %v", err)
		}
	})
}

func TestKnotOfAsksTheKnotItsDidOnceAndKeepsIt(t *testing.T) {
	var asked int
	knot := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		asked++
		if r.URL.Path != "/xrpc/"+org_tangled.KnotDescribeKnotNSID || r.Header.Get("Authorization") != "" {
			t.Errorf("knot saw %s with auth %q", r.URL.Path, r.Header.Get("Authorization"))
		}
		json.NewEncoder(w).Encode(org_tangled.KnotDescribeKnot_Output{Did: string(testKnotDid), Version: "test"})
	}))
	t.Cleanup(knot.Close)
	client, _, repos := newTestMirrorClient(t, nil)
	for _, repo := range []syntax.DID{testSpace, "did:plc:sibling"} {
		repos.Insert(identity.Identity{
			DID:      repo,
			Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: knot.URL}},
		})
		got, err := client.KnotOf(context.Background(), repo)
		if err != nil || got != testKnotDid {
			t.Fatalf("KnotOf(%s) = %q, %v", repo, got, err)
		}
	}
	if asked != 1 {
		t.Fatalf("knot asked %d times, want once for both repos", asked)
	}
}

func TestKnotOfPassesOnAMissingDidDocument(t *testing.T) {
	client, _, _ := newTestMirrorClient(t, nil)
	_, err := client.KnotOf(context.Background(), "did:plc:gone")
	if !errors.Is(err, identity.ErrDIDNotFound) {
		t.Fatalf("err = %v, want one wrapping ErrDIDNotFound", err)
	}
}

type failingDirectory struct {
	*identity.MockDirectory
	err error
}

func (d *failingDirectory) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if d.err != nil {
		return nil, d.err
	}
	return d.MockDirectory.LookupDID(ctx, did)
}

func (d *failingDirectory) Purge(context.Context, syntax.AtIdentifier) error { return nil }

func TestRepoGoneAsksPastTheCache(t *testing.T) {
	knot := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		json.NewEncoder(w).Encode(org_tangled.KnotDescribeKnot_Output{Did: string(testKnotDid), Version: "test"})
	}))
	t.Cleanup(knot.Close)
	ctx := context.Background()
	primed := func(t *testing.T) (*mirrorClient, *failingDirectory) {
		mock := identity.NewMockDirectory()
		mock.Insert(identity.Identity{DID: testSpace, Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: knot.URL}}})
		inner := &failingDirectory{MockDirectory: mock}
		client, _, _ := newTestMirrorClient(t, nil)
		client.dir = identity.NewCacheDirectory(inner, 10, time.Hour, time.Minute, time.Minute)
		if _, err := client.KnotOf(ctx, testSpace); err != nil {
			t.Fatal(err)
		}
		return client, inner
	}

	t.Run("a live repo", func(t *testing.T) {
		client, _ := primed(t)
		if gone, err := client.RepoGone(ctx, testSpace); gone || err != nil {
			t.Fatalf("gone = %v, err = %v", gone, err)
		}
	})

	for name, test := range map[string]struct {
		err  error
		gone bool
	}{
		"not found":     {fmt.Errorf("%w: PLC directory 404", identity.ErrDIDNotFound), true},
		"tombstone":     {fmt.Errorf("%w: PLC directory status 410", identity.ErrDIDResolutionFailed), true},
		"plc is down":   {fmt.Errorf("%w: PLC directory status 502", identity.ErrDIDResolutionFailed), false},
		"no connection": {fmt.Errorf("%w: PLC directory lookup: timeout", identity.ErrDIDResolutionFailed), false},
	} {
		t.Run(name, func(t *testing.T) {
			client, inner := primed(t)
			inner.err = test.err
			if _, err := client.KnotOf(ctx, testSpace); err != nil {
				t.Fatalf("KnotOf stopped answering from its cache: %v", err)
			}
			gone, err := client.RepoGone(ctx, testSpace)
			if gone != test.gone || (err != nil) == test.gone {
				t.Fatalf("gone = %v, err = %v, want gone = %v", gone, err, test.gone)
			}
		})
	}

	t.Run("a document without a knot isn't a delete", func(t *testing.T) {
		client, inner := primed(t)
		inner.MockDirectory.Insert(identity.Identity{DID: testSpace})
		if gone, err := client.RepoGone(ctx, testSpace); gone || err != nil {
			t.Fatalf("gone = %v, err = %v", gone, err)
		}
	})
}

func TestMirrorNamesAMissingRecordBlock(t *testing.T) {
	id, car := recordCAR(t, false)
	client, _, _ := newTestMirrorClient(t, map[string]string{getBlocksNSID: car})
	if _, err := client.Record(context.Background(), testKnotDid, testSpace, id); !errors.Is(err, errRecordNotFound) {
		t.Fatalf("err = %v, want missing record", err)
	}
}

func TestMirrorAnswersPastTheCapAreRefused(t *testing.T) {
	id, _ := recordCAR(t, false)
	client, _, _ := newTestMirrorClient(t, map[string]string{getBlocksNSID: strings.Repeat("a", mirrorLimit+1)})
	if _, err := client.Record(context.Background(), testKnotDid, testSpace, id); !errors.Is(err, errTooLarge) {
		t.Fatalf("err = %v, want a refusal for being too large", err)
	}
}

func TestKnotOfRefusesAKnotsOversizedAnswer(t *testing.T) {
	knot := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		fmt.Fprintf(w, `{"did":"did:web:knot.example","version":"%s"}`, strings.Repeat("a", describeLimit))
	}))
	t.Cleanup(knot.Close)
	client, _, repos := newTestMirrorClient(t, nil)
	repos.Insert(identity.Identity{
		DID:      testSpace,
		Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: knot.URL}},
	})
	if _, err := client.KnotOf(context.Background(), testSpace); !errors.Is(err, errTooLarge) {
		t.Fatalf("err = %v, want a refusal for being too large", err)
	}
}

func TestPrivateSyncRegistersItsEndpointWithTheMirror(t *testing.T) {
	const nsid = org_tangled.SpaceRegisterNotifyNSID
	const endpoint = "https://instance.deliberi.example"
	client, fake, dir := newTestMirrorClient(t, map[string]string{nsid: `{"created":true}`})
	cfg := &config.Config{
		MirrorUrl:      client.url,
		MirrorDid:      testMirrorDid.String(),
		PocketUrl:      "http://pocket.example",
		NotifyEndpoint: endpoint,
	}
	s := newPrivateSyncFromConfig(cfg, client.signer, dir, newTestIngester(t, fakeBobbin{}))
	if s.registerNotify == nil {
		t.Fatal("no registration with an endpoint configured")
	}
	if created, err := s.registerNotify(context.Background()); err != nil || !created {
		t.Fatalf("register: created = %v, error = %v", created, err)
	}
	got := fake.only(t)
	if got.nsid != nsid || got.method != http.MethodPost || got.proxy != "" || got.iss != client.signer.DID() {
		t.Fatalf("mirror saw %s %s from %s with proxy %q", got.method, got.nsid, got.iss, got.proxy)
	}
	var body org_tangled.SpaceRegisterNotify_Input
	if err := json.Unmarshal(got.body, &body); err != nil {
		t.Fatal(err)
	}
	if body.Endpoint != endpoint {
		t.Errorf("endpoint = %q, want %q", body.Endpoint, endpoint)
	}
	if body.Token != s.notifyToken {
		t.Error("registration and confirmation use different tokens")
	}
	if token, err := base64.RawURLEncoding.Strict().DecodeString(body.Token); err != nil || len(token) != 32 {
		t.Errorf("registration token isn't 32 bytes of unpadded base64url")
	}
}
