// Package pemkeytest writes signing keys to disk for tests.
package pemkeytest

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"crypto/x509"
	"encoding/pem"
	"os"
	"path/filepath"
	"testing"
)

// Write stores the key as PKCS#8, or SEC1 when pkcs8 is false
func Write(t testing.TB, key *ecdsa.PrivateKey, pkcs8 bool) string {
	t.Helper()
	der, err := x509.MarshalECPrivateKey(key)
	if err != nil {
		t.Fatal(err)
	}
	return writeKey(t, key, der, "EC PRIVATE KEY", pkcs8)
}

func WriteP256(t testing.TB) (string, *ecdsa.PrivateKey) {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	return Write(t, key, false), key
}

func WriteRSA(t testing.TB, pkcs8 bool) (string, *rsa.PrivateKey) {
	t.Helper()
	key, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		t.Fatal(err)
	}
	return writeKey(t, key, x509.MarshalPKCS1PrivateKey(key), "RSA PRIVATE KEY", pkcs8), key
}

func writeKey(t testing.TB, key any, der []byte, blockType string, pkcs8 bool) string {
	t.Helper()
	if pkcs8 {
		var err error
		if der, err = x509.MarshalPKCS8PrivateKey(key); err != nil {
			t.Fatal(err)
		}
		blockType = "PRIVATE KEY"
	}
	path := filepath.Join(t.TempDir(), "key.pem")
	if err := os.WriteFile(path, pem.EncodeToMemory(&pem.Block{Type: blockType, Bytes: der}), 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}
