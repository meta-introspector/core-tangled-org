// Package pemkeytest writes signing keys to disk for tests.
package pemkeytest

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"encoding/pem"
	"os"
	"path/filepath"
	"testing"
)

// Write stores the key as PKCS#8, or SEC1 when pkcs8 is false
func Write(t testing.TB, key *ecdsa.PrivateKey, pkcs8 bool) string {
	t.Helper()
	marshal, blockType := x509.MarshalECPrivateKey, "EC PRIVATE KEY"
	if pkcs8 {
		marshal = func(k *ecdsa.PrivateKey) ([]byte, error) { return x509.MarshalPKCS8PrivateKey(k) }
		blockType = "PRIVATE KEY"
	}
	der, err := marshal(key)
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(t.TempDir(), "key.pem")
	if err := os.WriteFile(path, pem.EncodeToMemory(&pem.Block{Type: blockType, Bytes: der}), 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}

func WriteP256(t testing.TB) (string, *ecdsa.PrivateKey) {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	return Write(t, key, false), key
}
