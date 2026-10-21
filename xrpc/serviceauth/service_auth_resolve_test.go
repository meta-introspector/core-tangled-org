package serviceauth

import (
	"context"
	"io"
	"log/slog"
	"net/http"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

type countingDirectory struct {
	identity.Directory
	lookups atomic.Int64
	purges  atomic.Int64
}

func (d *countingDirectory) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	d.lookups.Add(1)
	return d.Directory.LookupDID(ctx, did)
}

func (d *countingDirectory) Purge(ctx context.Context, id syntax.AtIdentifier) error {
	d.purges.Add(1)
	return d.Directory.Purge(ctx, id)
}

func newCountingServiceAuth(t *testing.T) (*ServiceAuth, atcrypto.PrivateKey, *countingDirectory) {
	t.Helper()
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		t.Fatalf("derive pubkey: %v", err)
	}
	mock := identity.NewMockDirectory()
	mock.Insert(identity.Identity{
		DID:  syntax.DID(testIssuer),
		Keys: map[string]identity.VerificationMethod{"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()}},
	})
	dir := &countingDirectory{Directory: mock}
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	return NewServiceAuth(logger, dir, testAudience), priv, dir
}

func TestVerifyServiceAuth_DeadTokensDontResolveTheIssuer(t *testing.T) {
	sa, priv, dir := newCountingServiceAuth(t)
	lxm := syntax.NSID(testLxm)
	cases := map[string]struct {
		audience string
		ttl      time.Duration
	}{
		"expired":         {testAudience, -time.Hour},
		"another service": {"did:web:other.example", time.Minute},
	}
	for name, c := range cases {
		token, err := auth.SignServiceAuth(syntax.DID(testIssuer), c.audience, c.ttl, &lxm, priv)
		if err != nil {
			t.Fatalf("sign: %v", err)
		}
		before := dir.lookups.Load()
		rec, _ := serve(sa, "/xrpc/"+testLxm, token)
		if rec.Code != http.StatusForbidden {
			t.Fatalf("%s: status = %d, want 403", name, rec.Code)
		}
		if got := dir.lookups.Load() - before; got != 0 {
			t.Fatalf("%s token made %d directory lookups, want 0", name, got)
		}
	}
}

func TestVerifyServiceAuth_BadSignaturesPurgeAnIssuerOnce(t *testing.T) {
	sa, _, dir := newCountingServiceAuth(t)
	forger, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}
	lxm := syntax.NSID(testLxm)
	token, err := auth.SignServiceAuth(syntax.DID(testIssuer), testAudience, time.Minute, &lxm, forger)
	if err != nil {
		t.Fatalf("sign: %v", err)
	}
	const requests = 20
	for range requests {
		if rec, _ := serve(sa, "/xrpc/"+testLxm, token); rec.Code != http.StatusForbidden {
			t.Fatalf("status = %d, want 403 for a bad signature", rec.Code)
		}
	}
	if got := dir.purges.Load(); got > 1 {
		t.Fatalf("%d purges for %d bad signatures from one issuer, want at most 1", got, requests)
	}
}
