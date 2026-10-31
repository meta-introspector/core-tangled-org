package config

import (
	"context"
	"testing"
)

func TestLoadRequiresCompleteDeliberiServiceAuth(t *testing.T) {
	for _, test := range []struct {
		name       string
		url        string
		did        string
		privateKey string
		wantError  bool
	}{
		{name: "disabled"},
		{name: "signer only", privateKey: "z-private-key-validated-at-startup"},
		{
			name:       "configured",
			url:        "http://deliberi.test",
			did:        "did:web:deliberi.test",
			privateKey: "z-private-key-validated-at-startup",
		},
		{name: "url only", url: "http://deliberi.test", wantError: true},
		{name: "did only", did: "did:web:deliberi.test", wantError: true},
		{
			name:       "invalid audience DID",
			url:        "http://deliberi.test",
			did:        "not-a-did",
			privateKey: "z-private-key-validated-at-startup",
			wantError:  true,
		},
		{
			name:      "missing key",
			url:       "http://deliberi.test",
			did:       "did:web:deliberi.test",
			wantError: true,
		},
	} {
		t.Run(test.name, func(t *testing.T) {
			t.Setenv("MIRROR_DB_URL", "postgresql://test")
			t.Setenv("MIRROR_GITMIRROR_DB_URL", "postgresql://gitmirror")
			t.Setenv("MIRROR_REDIS_ADDR", "127.0.0.1:6379")
			t.Setenv("MIRROR_HOSTNAME", "mirror.test")
			t.Setenv("MIRROR_DELIBERI_URL", test.url)
			t.Setenv("MIRROR_DELIBERI_DID", test.did)
			t.Setenv("MIRROR_SERVICE_PRIVATE_KEY", test.privateKey)
			_, err := Load(context.Background())
			if (err != nil) != test.wantError {
				t.Fatalf("Load() error = %v, wantError = %v", err, test.wantError)
			}
		})
	}
}
