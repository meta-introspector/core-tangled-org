package deliberi

import (
	"encoding/json"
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
	"tangled.org/core/deliberi/config"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/xrpc/serviceauth"
)

func TestDIDDocumentAdvertisesDeliberi(t *testing.T) {
	router := chiMount(&delxrpc.Xrpc{
		Config:      &config.Config{Hostname: "notifs.example.com:8443"},
		ServiceAuth: &serviceauth.ServiceAuth{},
	}, nil)
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/.well-known/did.json", nil))
	if rec.Code != http.StatusOK || rec.Header().Get("Content-Type") != "application/did+json" {
		t.Fatalf("unexpected DID document response: %d %v", rec.Code, rec.Header())
	}
	var doc identity.DIDDocument
	if err := json.Unmarshal(rec.Body.Bytes(), &doc); err != nil {
		t.Fatal(err)
	}
	want := identity.DocService{
		ID:              "#tangled_deliberi",
		Type:            "TangledDeliberi",
		ServiceEndpoint: "https://notifs.example.com:8443",
	}
	if doc.DID != "did:web:notifs.example.com%3A8443" || len(doc.Service) != 1 || doc.Service[0] != want {
		t.Fatalf("unexpected DID document: %+v", doc)
	}
	if len(doc.VerificationMethod) != 0 {
		t.Fatalf("a deliberi without a key advertised one: %+v", doc.VerificationMethod)
	}
}

func TestDIDDocumentCarriesTheSigningKey(t *testing.T) {
	key, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	signer, err := serviceauth.NewSigner(serviceauth.DidWeb("deliberi.example"), key.Multibase())
	if err != nil {
		t.Fatal(err)
	}
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	x := &delxrpc.Xrpc{
		Config:      &config.Config{Hostname: "deliberi.example"},
		Logger:      logger,
		ServiceAuth: serviceauth.NewServiceAuth(logger, identity.NewMockDirectory(), "did:web:deliberi.example"),
	}

	rec := httptest.NewRecorder()
	chiMount(x, signer).ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/.well-known/did.json", nil))
	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200", rec.Code)
	}
	var doc identity.DIDDocument
	if err := json.Unmarshal(rec.Body.Bytes(), &doc); err != nil {
		t.Fatal(err)
	}
	parsed := identity.ParseIdentity(&doc)
	served, err := parsed.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	want, err := key.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	if doc.DID != "did:web:deliberi.example" || !served.Equal(want) {
		t.Fatalf("served document %s isn't deliberi's", rec.Body.String())
	}
	if len(doc.Service) != 1 || doc.Service[0].ID != "#tangled_deliberi" {
		t.Fatalf("the signed document lost deliberi's service: %+v", doc.Service)
	}
}

func TestPrivateRepoSyncNeedsEverythingItReadsFrom(t *testing.T) {
	signer, _ := newTestSigner(t)
	full := config.Config{MirrorUrl: "http://mirror.example", MirrorDid: "did:web:mirror.example", PocketUrl: "http://pocket.example"}
	ing := newTestIngester(t, fakeBobbin{})

	if newPrivateSyncFromConfig(&full, signer, identity.NewMockDirectory(), ing) == nil {
		t.Fatal("no sync with everything configured")
	}
	for name, off := range map[string]func(*config.Config){
		"mirror url": func(c *config.Config) { c.MirrorUrl = "" },
		"mirror did": func(c *config.Config) { c.MirrorDid = "" },
		"pocket url": func(c *config.Config) { c.PocketUrl = "" },
	} {
		cfg := full
		off(&cfg)
		if newPrivateSyncFromConfig(&cfg, signer, identity.NewMockDirectory(), ing) != nil {
			t.Errorf("a sync without the %s", name)
		}
	}
	if newPrivateSyncFromConfig(&full, nil, identity.NewMockDirectory(), ing) != nil {
		t.Error("a sync without a signing key")
	}
}

func TestKnotsAreNotDialedOnSpecialAddressesUnlessDev(t *testing.T) {
	signer, _ := newTestSigner(t)
	knot := httptest.NewServer(http.NotFoundHandler())
	t.Cleanup(knot.Close)
	ing := newTestIngester(t, fakeBobbin{})

	for dev, wantDialed := range map[bool]bool{false: false, true: true} {
		cfg := config.Config{MirrorUrl: "http://mirror.example", MirrorDid: "did:web:mirror.example", PocketUrl: "http://pocket.example", Dev: dev}
		knotHttp := newPrivateSyncFromConfig(&cfg, signer, identity.NewMockDirectory(), ing).mirror.(*mirrorClient).knotHttp

		resp, err := knotHttp.Get(knot.URL)
		if resp != nil {
			resp.Body.Close()
		}
		if dialed := err == nil; dialed != wantDialed {
			t.Errorf("dev=%v: dialed the loopback knot = %v (%v), want %v", dev, dialed, err, wantDialed)
		}
	}
}

func TestDeliberiServiceAuthAudiences(t *testing.T) {
	viewers := newViewers(t, strangerDid)
	logger := slog.New(slog.NewTextHandler(io.Discard, nil))
	service := newServiceAuth(logger, viewers.dir, "deliberi.test")
	lxm := syntax.NSID(listNotifsNSID)
	for _, tc := range []struct {
		audience string
		ok       bool
	}{
		{notifAudience, true},
		{notifAudience + "#tangled_deliberi", true},
		{notifAudience + "#tangled_bobbin", false},
		{"did:web:other.test#tangled_deliberi", false},
	} {
		t.Run(tc.audience, func(t *testing.T) {
			token, err := auth.SignServiceAuth(syntax.DID(strangerDid), tc.audience, time.Minute, &lxm, viewers.keys[strangerDid])
			if err != nil {
				t.Fatal(err)
			}
			did, err := service.Verify(t.Context(), token, lxm)
			if (err == nil) != tc.ok || (tc.ok && did.String() != strangerDid) {
				t.Fatalf("verify %s: got actor %q, err %v; want success=%v", tc.audience, did, err, tc.ok)
			}
		})
	}
}
