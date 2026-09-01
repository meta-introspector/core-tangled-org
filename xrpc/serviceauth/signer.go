package serviceauth

import (
	"encoding/json"
	"fmt"
	"net/http"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

type Signer struct {
	issuer          syntax.DID
	privateKey      atcrypto.PrivateKey
	publicMultibase string
}

func NewSigner(issuer syntax.DID, privateMultibase string) (*Signer, error) {
	issuer, err := syntax.ParseDID(issuer.String())
	if err != nil {
		return nil, fmt.Errorf("parsing service DID: %w", err)
	}
	privateKey, err := atcrypto.ParsePrivateMultibase(privateMultibase)
	if err != nil {
		return nil, fmt.Errorf("parsing service private key: %w", err)
	}
	publicKey, err := privateKey.PublicKey()
	if err != nil {
		return nil, fmt.Errorf("deriving service public key: %w", err)
	}
	return &Signer{
		issuer:          issuer,
		privateKey:      privateKey,
		publicMultibase: publicKey.Multibase(),
	}, nil
}

func (s *Signer) DID() syntax.DID {
	return s.issuer
}

func (s *Signer) Sign(audience syntax.DID, lxm syntax.NSID) (string, error) {
	return auth.SignServiceAuth(s.issuer, audience.String(), time.Minute, &lxm, s.privateKey)
}

func (s *Signer) DIDDocument() identity.DIDDocument {
	issuer := s.issuer.String()
	return identity.DIDDocument{
		DID: s.issuer,
		VerificationMethod: []identity.DocVerificationMethod{{
			ID:                 issuer + "#atproto",
			Type:               "Multikey",
			Controller:         issuer,
			PublicKeyMultibase: s.publicMultibase,
		}},
	}
}

func (s *Signer) ServeDIDDocument(w http.ResponseWriter, _ *http.Request) {
	w.Header().Set("Content-Type", "application/did+json")
	_ = json.NewEncoder(w).Encode(s.DIDDocument())
}
