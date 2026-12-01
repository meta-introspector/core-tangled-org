package migrator

import (
	"log/slog"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
)

func TestMigratorServiceAuthAudiences(t *testing.T) {
	const audience = "did:web:migrator.example"
	const owner = syntax.DID("did:plc:alice")
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	pub, err := key.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{
		DID: owner,
		Keys: map[string]identity.VerificationMethod{
			"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
		},
	})
	service := newServiceAuth(slog.Default(), dir, audience)
	lxm := syntax.NSID(org_tangled.TempMigratorRetryJobNSID)
	for _, tc := range []struct {
		aud string
		ok  bool
	}{
		{audience, true},
		{audience + "#tangled_migrator", true},
		{audience + "#tangled_pocket", false},
		{"did:web:other.example#tangled_migrator", false},
	} {
		t.Run(tc.aud, func(t *testing.T) {
			token, err := auth.SignServiceAuth(owner, tc.aud, time.Minute, &lxm, key)
			if err != nil {
				t.Fatal(err)
			}
			got, err := service.Verify(t.Context(), token, lxm)
			if (err == nil) != tc.ok || (tc.ok && got != owner) {
				t.Fatalf("got actor %q and error %v, want success=%v", got, err, tc.ok)
			}
		})
	}
}
