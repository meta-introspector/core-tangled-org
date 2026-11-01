package pemkey

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rsa"
	"crypto/x509"
	"encoding/pem"
	"fmt"
	"os"
)

func Load(path, what string) (*ecdsa.PrivateKey, error) {
	key, err := load(path, what, "EC", x509.ParseECPrivateKey)
	if err != nil {
		return nil, err
	}
	if key.Curve != elliptic.P256() {
		return nil, fmt.Errorf("%s %s is on %s, want P-256", what, path, key.Curve.Params().Name)
	}
	return key, nil
}

func LoadRSA(path, what string) (*rsa.PrivateKey, error) {
	return load(path, what, "RSA", x509.ParsePKCS1PrivateKey)
}

// the pem block type is never checked, so sec1 and pkcs#8 keys both load
func load[K *ecdsa.PrivateKey | *rsa.PrivateKey](path, what, kind string, parse func([]byte) (K, error)) (K, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("reading %s: %w", what, err)
	}
	block, _ := pem.Decode(data)
	if block == nil {
		return nil, fmt.Errorf("%s %s holds no PEM block", what, path)
	}

	key, err := parse(block.Bytes)
	if err != nil {
		parsed, pkcs8Err := x509.ParsePKCS8PrivateKey(block.Bytes)
		if pkcs8Err != nil {
			return nil, fmt.Errorf("parsing %s %s: %w", what, path, err)
		}
		var ok bool
		if key, ok = parsed.(K); !ok {
			return nil, fmt.Errorf("%s %s is not an %s key", what, path, kind)
		}
	}
	return key, nil
}
