package pemkey

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"tangled.org/core/spindle/pemkey/pemkeytest"
)

func TestLoadReadsSEC1AndPKCS8(t *testing.T) {
	_, key := pemkeytest.WriteP256(t)

	for name, path := range map[string]string{
		"sec1":  pemkeytest.Write(t, key, false),
		"pkcs8": pemkeytest.Write(t, key, true),
	} {
		got, err := Load(path, "test key")
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if !got.Equal(key) {
			t.Fatalf("%s: loaded a different key", name)
		}
	}
}

func TestLoadRejectsBadKeys(t *testing.T) {
	p384, err := ecdsa.GenerateKey(elliptic.P384(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	notPEM := filepath.Join(t.TempDir(), "junk")
	if err := os.WriteFile(notPEM, []byte("hello"), 0o600); err != nil {
		t.Fatal(err)
	}

	for name, tc := range map[string]struct{ path, want string }{
		"missing":     {filepath.Join(t.TempDir(), "nope.pem"), "reading test key"},
		"not pem":     {notPEM, "holds no PEM block"},
		"wrong curve": {pemkeytest.Write(t, p384, false), "want P-256"},
	} {
		if _, err := Load(tc.path, "test key"); err == nil || !strings.Contains(err.Error(), tc.want) {
			t.Fatalf("%s: err = %v, want it to contain %q", name, err, tc.want)
		}
	}
}

func TestLoadRSAReadsPKCS1AndPKCS8(t *testing.T) {
	for name, pkcs8 := range map[string]bool{"pkcs1": false, "pkcs8": true} {
		path, key := pemkeytest.WriteRSA(t, pkcs8)
		got, err := LoadRSA(path, "test key")
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if !got.Equal(key) {
			t.Fatalf("%s: loaded a different key", name)
		}
	}
}

func TestLoadRSARejectsECKeys(t *testing.T) {
	ecPath, ecKey := pemkeytest.WriteP256(t)
	for name, tc := range map[string]struct{ path, want string }{
		"sec1 ec":      {ecPath, "parsing test key"},
		"pkcs8 ec key": {pemkeytest.Write(t, ecKey, true), "is not an RSA key"},
	} {
		if _, err := LoadRSA(tc.path, "test key"); err == nil || !strings.Contains(err.Error(), tc.want) {
			t.Fatalf("%s: err = %v, want it to contain %q", name, err, tc.want)
		}
	}
}
