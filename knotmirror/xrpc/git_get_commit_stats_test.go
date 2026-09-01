package xrpc

import (
	"context"
	"encoding/json"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/hashicorp/golang-lru/v2/expirable"
	"tangled.org/core/api/tangled"
	"tangled.org/core/knotmirror/config"
	"tangled.org/core/xrpc/serviceauth"
)

const committerResolverAudience = "did:web:deliberi.example"

func newCommitterResolverServer(t *testing.T, next http.Handler) (*httptest.Server, *serviceauth.Signer) {
	t.Helper()
	privateKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	signer, err := serviceauth.NewSigner(syntax.DID("did:web:mirror.example"), privateKey.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	document := signer.DIDDocument()
	directory := identity.NewMockDirectory()
	directory.Insert(identity.ParseIdentity(&document))
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	verified := serviceauth.NewServiceAuth(logger, directory, committerResolverAudience).VerifyServiceAuth(next)
	return httptest.NewServer(verified), signer
}

func TestFetchResolvedCommitters(t *testing.T) {
	const actor = "did:plc:profileactor"
	server, signer := newCommitterResolverServer(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if got, want := r.URL.Path, "/xrpc/"+tangled.IdentityResolveCommittersNSID; got != want {
			t.Errorf("path = %q, want %q", got, want)
		}
		var input tangled.IdentityResolveCommitters_Input
		if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
			t.Fatal(err)
		}
		if input.Actor != actor {
			t.Errorf("actor = %q", input.Actor)
		}
		_ = json.NewEncoder(w).Encode(tangled.IdentityResolveCommitters_Output{Committers: []string{
			actor,
			"Person@Example.com",
			"person@example.com",
			"not-an-email",
			"did:plc:someoneelse",
		}})
	}))
	defer server.Close()
	x := &Xrpc{
		cfg: &config.Config{
			DeliberiURL: server.URL,
			DeliberiDID: committerResolverAudience,
		},
		logger:         slog.New(slog.NewTextHandler(io.Discard, nil)),
		internalClient: server.Client(),
		serviceSigner:  signer,
	}
	did, _ := syntax.ParseDID(actor)
	committers, err := x.fetchResolvedCommitters(context.Background(), did)
	if err != nil {
		t.Fatal(err)
	}
	if got, want := strings.Join(committers, ","), actor+",person@example.com"; got != want {
		t.Fatalf("committers = %q, want %q", got, want)
	}
}

func TestFetchResolvedCommittersFallsBackWhenDisabled(t *testing.T) {
	const actor = "did:plc:profileactor"
	x := &Xrpc{cfg: &config.Config{}}
	did, _ := syntax.ParseDID(actor)
	committers, err := x.fetchResolvedCommitters(context.Background(), did)
	if err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(committers, ","); got != actor {
		t.Fatalf("committers = %q, want %q", got, actor)
	}
}

func TestResolveCommittersCachesTheInternalResponse(t *testing.T) {
	const actor = "did:plc:profileactor"
	var requests atomic.Int32
	server, signer := newCommitterResolverServer(t, http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		requests.Add(1)
		_ = json.NewEncoder(w).Encode(tangled.IdentityResolveCommitters_Output{Committers: []string{
			actor,
			"person@example.com",
		}})
	}))
	defer server.Close()
	x := &Xrpc{
		cfg: &config.Config{
			DeliberiURL: server.URL,
			DeliberiDID: committerResolverAudience,
		},
		logger:         slog.New(slog.NewTextHandler(io.Discard, nil)),
		internalClient: server.Client(),
		committers:     expirable.NewLRU[string, []string](4, nil, time.Minute),
		serviceSigner:  signer,
	}
	did, _ := syntax.ParseDID(actor)
	for range 2 {
		committers := x.resolveCommitters(context.Background(), did)
		if got, want := strings.Join(committers, ","), actor+",person@example.com"; got != want {
			t.Fatalf("committers = %q, want %q", got, want)
		}
	}
	if requests.Load() != 1 {
		t.Fatalf("resolver requests = %d, want 1", requests.Load())
	}
}
