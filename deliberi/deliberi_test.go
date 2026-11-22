package deliberi

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"tangled.org/core/deliberi/config"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/xrpc/serviceauth"
)

func TestDIDDocumentAdvertisesDeliberi(t *testing.T) {
	router := chiMount(&delxrpc.Xrpc{
		Config:      &config.Config{Hostname: "notifs.example.com:8443"},
		ServiceAuth: &serviceauth.ServiceAuth{},
	})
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
}
