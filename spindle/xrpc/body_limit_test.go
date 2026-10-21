package xrpc

import (
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/idresolver"
	"tangled.org/core/spindle/config"
	"tangled.org/core/xrpc/serviceauth"
)

type countingBody struct {
	io.Reader
	read atomic.Int64
}

func (b *countingBody) Read(p []byte) (int, error) {
	n, err := b.Reader.Read(p)
	b.read.Add(int64(n))
	return n, err
}

func TestJSONEndpointsStopReadingAnOversizedBody(t *testing.T) {
	actor := syntax.DID("did:plc:bigbody")
	priv, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	pub, err := priv.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	ident := &identity.Identity{DID: actor, Keys: map[string]identity.VerificationMethod{
		"atproto": {Type: "Multikey", PublicKeyMultibase: pub.Multibase()},
	}}
	d, _ := newTestXrpcDB(t)
	x := &Xrpc{
		Logger:      slog.Default(),
		Db:          d,
		Config:      &config.Config{},
		ServiceAuth: serviceauth.NewServiceAuth(slog.Default(), idresolver.MockDirectory{Ident: ident}, "did:web:spindle.test"),
	}

	const size = 3 << 20
	for _, c := range []struct{ nsid, head string }{
		{org_tangled.SecretAddSecretNSID, `{"repo":"did:plc:x","key":"k","value":"`},
		{org_tangled.SecretRemoveSecretNSID, `{"repo":"did:plc:x","key":"`},
	} {
		lxm := syntax.NSID(c.nsid)
		token, err := auth.SignServiceAuth(actor, "did:web:spindle.test", time.Minute, &lxm, priv)
		if err != nil {
			t.Fatal(err)
		}
		body := &countingBody{Reader: strings.NewReader(c.head + strings.Repeat("a", size) + `"}`)}
		req := httptest.NewRequest(http.MethodPost, "/"+c.nsid, body)
		req.Header.Set("Authorization", "Bearer "+token)
		rec := httptest.NewRecorder()
		x.Router().ServeHTTP(rec, req)

		if rec.Code != http.StatusBadRequest {
			t.Errorf("%s: status %d, want 400", c.nsid, rec.Code)
		}
		if got := body.read.Load(); got > (1<<20)+(64<<10) {
			t.Errorf("%s: handler read %d bytes of a %d byte body, want at most 1 MiB", c.nsid, got, size)
		}
	}
}
