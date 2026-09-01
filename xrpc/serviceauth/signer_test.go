package serviceauth

import (
	"context"
	"encoding/json"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

func TestSignerProducesVerifiableLxmBoundToken(t *testing.T) {
	privateKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	issuer := syntax.DID("did:web:mirror.example")
	signer, err := NewSigner(issuer, privateKey.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	document := signer.DIDDocument()
	parsed := identity.ParseIdentity(&document)
	directory := identity.NewMockDirectory()
	directory.Insert(parsed)
	audience := syntax.DID("did:web:deliberi.example")
	lxm := syntax.NSID("sh.tangled.identity.resolveCommitters")
	token, err := signer.Sign(audience, lxm)
	if err != nil {
		t.Fatal(err)
	}

	var authenticated syntax.DID
	handler := NewServiceAuth(
		slog.New(slog.NewTextHandler(io.Discard, nil)),
		directory,
		audience.String(),
	).VerifyServiceAuth(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		authenticated, _ = r.Context().Value(ActorDid).(syntax.DID)
		w.WriteHeader(http.StatusNoContent)
	}))
	req := httptest.NewRequest(http.MethodPost, "/xrpc/"+lxm.String(), nil)
	req.Header.Set("Authorization", "Bearer "+token)
	response := httptest.NewRecorder()
	handler.ServeHTTP(response, req)
	if response.Code != http.StatusNoContent {
		t.Fatalf("status = %d, body = %s", response.Code, response.Body.String())
	}
	if authenticated != issuer {
		t.Fatalf("authenticated DID = %q, want %q", authenticated, issuer)
	}
}

func TestNewSignerRejectsInvalidPrivateKey(t *testing.T) {
	if _, err := NewSigner(syntax.DID("did:web:mirror.example"), "not-a-key"); err == nil {
		t.Fatal("expected invalid private key error")
	}
}

func TestNewSignerRejectsInvalidDID(t *testing.T) {
	privateKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	if _, err := NewSigner(syntax.DID("not-a-did"), privateKey.Multibase()); err == nil {
		t.Fatal("expected invalid DID error")
	}
}

func TestSignerServesItsDIDDocument(t *testing.T) {
	privateKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	issuer := syntax.DID("did:web:mirror.example")
	signer, err := NewSigner(issuer, privateKey.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	response := httptest.NewRecorder()
	signer.ServeDIDDocument(response, httptest.NewRequest(http.MethodGet, "/.well-known/did.json", nil))
	if response.Header().Get("Content-Type") != "application/did+json" {
		t.Fatalf("content type = %q", response.Header().Get("Content-Type"))
	}
	var document identity.DIDDocument
	if err := json.Unmarshal(response.Body.Bytes(), &document); err != nil {
		t.Fatal(err)
	}
	parsed := identity.ParseIdentity(&document)
	publicKey, err := parsed.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	expected, err := privateKey.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	if document.DID != issuer || !publicKey.Equal(expected) {
		t.Fatalf("served DID document does not match signer")
	}
}

func TestSignerRoundTripsThroughDIDWebResolution(t *testing.T) {
	privateKey, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	var signer *Signer
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		signer.ServeDIDDocument(w, r)
	}))
	defer server.Close()
	issuer := syntax.DID("did:web:mirror.example.com")
	signer, err = NewSigner(issuer, privateKey.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	serverAddress := strings.TrimPrefix(server.URL, "https://")
	transport := server.Client().Transport.(*http.Transport).Clone()
	transport.DialContext = func(ctx context.Context, network, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, network, serverAddress)
	}
	directory := &identity.BaseDirectory{
		HTTPClient:             http.Client{Transport: transport},
		SkipHandleVerification: true,
	}
	audience := syntax.DID("did:web:deliberi.example")
	lxm := syntax.NSID("sh.tangled.identity.resolveCommitters")
	token, err := signer.Sign(audience, lxm)
	if err != nil {
		t.Fatal(err)
	}
	verified := NewServiceAuth(
		slog.New(slog.NewTextHandler(io.Discard, nil)),
		directory,
		audience.String(),
	).VerifyServiceAuth(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusNoContent)
	}))
	request := httptest.NewRequest(http.MethodPost, "/xrpc/"+lxm.String(), nil)
	request.Header.Set("Authorization", "Bearer "+token)
	response := httptest.NewRecorder()
	verified.ServeHTTP(response, request)
	if response.Code != http.StatusNoContent {
		t.Fatalf("status = %d, body = %s", response.Code, response.Body.String())
	}
}
