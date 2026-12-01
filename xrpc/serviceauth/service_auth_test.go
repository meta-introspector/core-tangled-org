package serviceauth

import (
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/golang-jwt/jwt/v5"
)

const (
	testIssuer   = "did:plc:boltless"
	testAudience = "did:web:knot.example"
	testLxm      = "sh.tangled.repo.create"
)

func newTestKeyDirectory(t *testing.T) (atcrypto.PrivateKey, *identity.MockDirectory) {
	t.Helper()
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatalf("generate key: %v", err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		t.Fatalf("derive pubkey: %v", err)
	}
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{
		DID: syntax.DID(testIssuer),
		Keys: map[string]identity.VerificationMethod{
			"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
		},
	})
	return priv, dir
}

func newTestServiceAuth(t *testing.T) (*ServiceAuth, atcrypto.PrivateKey) {
	t.Helper()
	priv, dir := newTestKeyDirectory(t)
	return NewServiceAuth(slog.New(slog.NewTextHandler(io.Discard, nil)), dir, testAudience), priv
}

func signed(t *testing.T, priv atcrypto.PrivateKey, lxm *syntax.NSID) string {
	t.Helper()
	token, err := auth.SignServiceAuth(syntax.DID(testIssuer), testAudience, time.Minute, lxm, priv)
	if err != nil {
		t.Fatalf("sign service auth: %v", err)
	}
	return token
}

func serve(sa *ServiceAuth, path, token string) (*httptest.ResponseRecorder, *syntax.DID) {
	rec, seen, _ := serveCapturing(sa, path, token)
	return rec, seen
}

func serveCapturing(sa *ServiceAuth, path, token string) (*httptest.ResponseRecorder, *syntax.DID, Verified) {
	var seen *syntax.DID
	var verified Verified
	next := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if did, ok := r.Context().Value(ActorDid).(syntax.DID); ok {
			seen = &did
		}
		verified = VerifiedFromContext(r.Context())
		w.WriteHeader(http.StatusOK)
	})
	req := httptest.NewRequest(http.MethodPost, path, nil)
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	rec := httptest.NewRecorder()
	sa.VerifyServiceAuth(next).ServeHTTP(rec, req)
	return rec, seen, verified
}

func TestVerifyServiceAuth_MatchingLxmPasses(t *testing.T) {
	sa, priv := newTestServiceAuth(t)
	lxm := syntax.NSID(testLxm)
	rec, seen := serve(sa, "/xrpc/"+testLxm, signed(t, priv, &lxm))
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200; body=%s", rec.Code, rec.Body.String())
	}
	if seen == nil || seen.String() != testIssuer {
		t.Fatalf("ActorDid = %v, want %s", seen, testIssuer)
	}
}

func TestVerifyServiceAuth_BadTokensRejected(t *testing.T) {
	sa, priv := newTestServiceAuth(t)
	otherLxm := syntax.NSID("sh.tangled.knot.addMember")
	goodLxm := syntax.NSID(testLxm)
	cases := map[string]struct{ path, token, why string }{
		"mismatched lxm": {"/xrpc/" + testLxm, signed(t, priv, &otherLxm), "lxm bound to a different method"},
		"no lxm":         {"/xrpc/" + testLxm, signed(t, priv, nil), "a token carrying no lxm claim"},
		"bad path":       {"/xrpc/notansid", signed(t, priv, &goodLxm), "a path tail that is not a valid NSID"},
		"garbage token":  {"/xrpc/" + testLxm, "not.a.jwt", "an unverifiable token"},
	}
	for name, c := range cases {
		t.Run(name, func(t *testing.T) {
			if rec, _ := serve(sa, c.path, c.token); rec.Code != http.StatusForbidden {
				t.Fatalf("status = %d, want 403 for %s", rec.Code, c.why)
			}
		})
	}
}

func signedActing(t *testing.T, priv atcrypto.PrivateKey, controller string) string {
	t.Helper()
	claims := jwt.MapClaims{
		"iss": testIssuer,
		"aud": testAudience,
		"exp": time.Now().Add(time.Minute).Unix(),
		"iat": time.Now().Unix(),
		"jti": "acting-claim-test",
		"lxm": testLxm,
		"act": map[string]any{"sub": controller},
	}
	token, err := jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(priv)
	if err != nil {
		t.Fatalf("sign acting-claim token: %v", err)
	}
	return token
}

func TestVerifiedTokenKeepsIssuerSeparateFromDelegation(t *testing.T) {
	sa, priv := newTestServiceAuth(t)
	user := syntax.DID("did:plc:user")
	rec, seen, verified := serveCapturing(sa, "/xrpc/"+testLxm, signedActing(t, priv, user.String()))
	if rec.Code != http.StatusOK || seen == nil || seen.String() != testIssuer {
		t.Fatalf("actor = %v, status = %d: %s", seen, rec.Code, rec.Body)
	}
	if !verified.Delegated() || verified.Issuer().String() != testIssuer || verified.Controller() != user || verified.Method().String() != testLxm || verified.Audience().String() != testAudience || !time.Now().Before(verified.ExpiresAt()) {
		t.Fatalf("verified token lost its signed binding: %+v", verified)
	}
}
