package config

import (
	"context"
	"testing"
)

func TestLoadValidatesMirrorDid(t *testing.T) {
	for value, wantError := range map[string]bool{"": false, "did:web:mirror.example": false, "mirror.example": true} {
		t.Setenv("DELIBERI_HOSTNAME", "deliberi.example")
		t.Setenv("DELIBERI_MIRROR_DID", value)
		if _, err := Load(context.Background()); (err != nil) != wantError {
			t.Errorf("Load() with mirror did %q: error = %v, wantError = %v", value, err, wantError)
		}
	}
}

func TestLoadValidatesMirrorUrl(t *testing.T) {
	for value, wantError := range map[string]bool{
		"":                       false,
		"https://mirror.example": false,
		"http://127.0.0.1:8080":  false,
		"mirror.example":         true,
		"mirror.example:8080":    true,
		"ftp://mirror.example":   true,
		"https://":               true,
	} {
		t.Setenv("DELIBERI_HOSTNAME", "deliberi.example")
		t.Setenv("DELIBERI_MIRROR_URL", value)
		if _, err := Load(context.Background()); (err != nil) != wantError {
			t.Errorf("Load() with mirror url %q: error = %v, wantError = %v", value, err, wantError)
		}
	}
}

func TestLoadValidatesPocketUrl(t *testing.T) {
	for value, wantError := range map[string]bool{"": false, "https://pocket.example": false, "pocket.example": true} {
		t.Setenv("DELIBERI_HOSTNAME", "deliberi.example")
		t.Setenv("DELIBERI_POCKET_URL", value)
		if _, err := Load(context.Background()); (err != nil) != wantError {
			t.Errorf("Load() with pocket url %q: error = %v, wantError = %v", value, err, wantError)
		}
	}
}

func TestLoadValidatesTrustedServiceDIDs(t *testing.T) {
	for _, test := range []struct {
		name      string
		value     string
		wantError bool
		trusted   []string
	}{
		{name: "none"},
		{name: "one", value: "did:web:mirror.example", trusted: []string{"did:web:mirror.example"}},
		{
			name:    "many",
			value:   "did:web:mirror.example,did:web:indexer.example",
			trusted: []string{"did:web:mirror.example", "did:web:indexer.example"},
		},
		{name: "one invalid", value: "did:web:mirror.example,not-a-did", wantError: true},
	} {
		t.Run(test.name, func(t *testing.T) {
			t.Setenv("DELIBERI_HOSTNAME", "deliberi.example")
			t.Setenv("DELIBERI_TRUSTED_SERVICE_DIDS", test.value)
			cfg, err := Load(context.Background())
			if (err != nil) != test.wantError {
				t.Fatalf("Load() error = %v, wantError = %v", err, test.wantError)
			}
			if err != nil {
				return
			}
			if got, want := len(cfg.TrustedServiceDIDs), len(test.trusted); got != want {
				t.Fatalf("trusted service DIDs = %v, want %v", cfg.TrustedServiceDIDs, test.trusted)
			}
			for _, did := range test.trusted {
				if !cfg.TrustsService(did) {
					t.Errorf("TrustsService(%q) = false", did)
				}
			}
		})
	}
}
