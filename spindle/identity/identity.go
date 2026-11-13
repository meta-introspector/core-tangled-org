// the operator brings the signing key, spindle serves the did document itself
package identity

import (
	"encoding/json"
	"fmt"
	"net/http"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"tangled.org/core/spindle/pemkey"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	DocumentPath = "/.well-known/did.json"

	serviceID   = "#tangled_spindle"
	serviceType = "TangledSpindle"
)

type document struct {
	Context []string `json:"@context"`
	identity.DIDDocument
}

// spindle never mints a key, a missing file fails startup
func Load(hostname, keyPath string) (http.HandlerFunc, *serviceauth.Signer, error) {
	key, err := pemkey.Load(keyPath, "spindle signing key")
	if err != nil {
		return nil, nil, fmt.Errorf("%w (make one with: openssl ecparam -name prime256v1 -genkey -noout -out %s)", err, keyPath)
	}
	private, err := atcrypto.ParsePrivateBytesP256(key.D.FillBytes(make([]byte, 32)))
	if err != nil {
		return nil, nil, fmt.Errorf("spindle signing key %s: %w", keyPath, err)
	}
	signer, err := serviceauth.NewSigner(serviceauth.DidWeb(hostname), private.Multibase())
	if err != nil {
		return nil, nil, err
	}

	doc := signer.DIDDocument()
	doc.Service = []identity.DocService{{
		ID:              serviceID,
		Type:            serviceType,
		ServiceEndpoint: "https://" + hostname,
	}}
	body, err := json.Marshal(document{
		Context: []string{
			"https://www.w3.org/ns/did/v1",
			"https://w3id.org/security/multikey/v1",
		},
		DIDDocument: doc,
	})
	if err != nil {
		return nil, nil, fmt.Errorf("encoding did document: %w", err)
	}
	return func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/did+json")
		_, _ = w.Write(body)
	}, signer, nil
}
