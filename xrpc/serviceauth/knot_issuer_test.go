package serviceauth

import (
	"context"
	"log/slog"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

func TestKnotRootDIDIsNotARepoIssuer(t *testing.T) {
	key, dir := newTestKeyDirectory(t)
	method := syntax.NSID(testLxm)
	for _, tc := range []struct {
		issuer syntax.DID
		repo   bool
	}{{"did:web:knot.example", false}, {"did:plc:repo", true}} {
		pub, err := key.PublicKey()
		if err != nil {
			t.Fatal(err)
		}
		dir.Insert(identity.Identity{DID: tc.issuer, Keys: map[string]identity.VerificationMethod{"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()}}, Services: map[string]identity.ServiceEndpoint{
			"tangled_knot": {Type: "TangledKnot", URL: "https://knot.example"},
			"atproto_pds":  {Type: "AtprotoPersonalDataServer", URL: "https://knot.example"},
		}})
		sa := NewServiceAuth(slog.Default(), dir, testAudience)
		token, err := auth.SignServiceAuth(tc.issuer, testAudience, time.Minute, &method, key)
		if err != nil {
			t.Fatal(err)
		}
		verified, err := sa.VerifyToken(context.Background(), token, method)
		if err != nil || verified.RepoIssuer() != tc.repo {
			t.Errorf("%s: repo issuer = %v (%v), want %v", tc.issuer, verified.RepoIssuer(), err, tc.repo)
		}
	}
}
