package identity

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"tangled.org/core/spindle/pemkey/pemkeytest"
)

const testHostname = "spindle.example.com"

func TestServedDocument(t *testing.T) {
	path, key := pemkeytest.WriteP256(t)
	serve, _, err := Load(testHostname, path)
	if err != nil {
		t.Fatal(err)
	}

	rec := httptest.NewRecorder()
	serve(rec, httptest.NewRequest(http.MethodGet, DocumentPath, nil))
	if got := rec.Header().Get("Content-Type"); got != "application/did+json" {
		t.Fatalf("content type = %q", got)
	}

	var doc struct {
		Context            []string `json:"@context"`
		ID                 string   `json:"id"`
		VerificationMethod []struct {
			ID                 string `json:"id"`
			Type               string `json:"type"`
			Controller         string `json:"controller"`
			PublicKeyMultibase string `json:"publicKeyMultibase"`
		} `json:"verificationMethod"`
		Service []struct {
			ID              string `json:"id"`
			Type            string `json:"type"`
			ServiceEndpoint string `json:"serviceEndpoint"`
		} `json:"service"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &doc); err != nil {
		t.Fatal(err)
	}

	did := "did:web:" + testHostname
	if doc.ID != did {
		t.Fatalf("id = %q, want %q", doc.ID, did)
	}
	if len(doc.Context) != 2 || doc.Context[0] != "https://www.w3.org/ns/did/v1" {
		t.Fatalf("@context = %v", doc.Context)
	}
	if len(doc.VerificationMethod) != 1 {
		t.Fatalf("verification methods = %+v, want one", doc.VerificationMethod)
	}
	vm := doc.VerificationMethod[0]
	if vm.ID != did+"#atproto" || vm.Type != "Multikey" || vm.Controller != did {
		t.Fatalf("verification method = %+v", vm)
	}

	public, err := atcrypto.ParsePublicMultibase(vm.PublicKeyMultibase)
	if err != nil {
		t.Fatal(err)
	}
	want, err := atcrypto.ParsePrivateBytesP256(key.D.FillBytes(make([]byte, 32)))
	if err != nil {
		t.Fatal(err)
	}
	wantPublic, err := want.PublicKey()
	if err != nil {
		t.Fatal(err)
	}
	if !public.Equal(wantPublic) {
		t.Fatal("document key is not the public half of the configured key")
	}

	if len(doc.Service) != 1 {
		t.Fatalf("services = %+v, want one", doc.Service)
	}
	svc := doc.Service[0]
	if svc.ID != "#tangled_spindle" || svc.Type != "TangledSpindle" || svc.ServiceEndpoint != "https://"+testHostname {
		t.Fatalf("service = %+v", svc)
	}
}

func TestLoadFailsWithHowToMakeAKey(t *testing.T) {
	missing := filepath.Join(t.TempDir(), "nope.pem")
	_, _, err := Load(testHostname, missing)
	if err == nil || !strings.Contains(err.Error(), "openssl ecparam -name prime256v1") {
		t.Fatalf("err = %v, want a hint with the openssl command", err)
	}
}
