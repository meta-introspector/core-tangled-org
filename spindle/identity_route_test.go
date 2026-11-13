package spindle

import (
	"context"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	atidentity "github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/idresolver"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/identity"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/pemkey/pemkeytest"
)

func TestRouterServesADocumentDIDWebResolves(t *testing.T) {
	keyPath, key := pemkeytest.WriteP256(t)
	const hostname = "spindle.example.com"
	id, _, err := identity.Load(hostname, keyPath)
	if err != nil {
		t.Fatal(err)
	}
	s := &Spindle{
		cfg:      &config.Config{Role: config.RoleMill},
		l:        slog.New(slog.NewTextHandler(io.Discard, nil)),
		metrics:  observability.NewMetrics(),
		res:      idresolver.NewMockResolver(idresolver.MockDirectory{}),
		identity: id,
	}
	server := httptest.NewTLSServer(s.Router())
	defer server.Close()

	address := strings.TrimPrefix(server.URL, "https://")
	transport := server.Client().Transport.(*http.Transport).Clone()
	transport.DialContext = func(ctx context.Context, network, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, network, address)
	}
	directory := &atidentity.BaseDirectory{
		HTTPClient:             http.Client{Transport: transport},
		SkipHandleVerification: true,
	}
	resolved, err := directory.LookupDID(context.Background(), syntax.DID("did:web:"+hostname))
	if err != nil {
		t.Fatal(err)
	}

	got, err := resolved.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	private, err := atcrypto.ParsePrivateBytesP256(key.D.FillBytes(make([]byte, 32)))
	if err != nil {
		t.Fatal(err)
	}
	want, err := private.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	if !got.Equal(want) {
		t.Fatal("resolved #atproto key is not the configured key")
	}
	if svc := resolved.Services["tangled_spindle"]; svc.Type != "TangledSpindle" || svc.URL != "https://"+hostname {
		t.Fatalf("tangled_spindle service = %+v", svc)
	}
}
