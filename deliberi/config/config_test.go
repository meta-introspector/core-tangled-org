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

func TestLoadValidatesMirrorAndPocketUrls(t *testing.T) {
	for _, tc := range []struct {
		env       string
		value     string
		wantError bool
	}{
		{"DELIBERI_MIRROR_URL", "", false},
		{"DELIBERI_MIRROR_URL", "https://mirror.example", false},
		{"DELIBERI_MIRROR_URL", "http://127.0.0.1:8080", false},
		{"DELIBERI_MIRROR_URL", "mirror.example", true},
		{"DELIBERI_MIRROR_URL", "mirror.example:8080", true},
		{"DELIBERI_MIRROR_URL", "ftp://mirror.example", true},
		{"DELIBERI_MIRROR_URL", "https://", true},
		{"DELIBERI_POCKET_URL", "", false},
		{"DELIBERI_POCKET_URL", "https://pocket.example", false},
		{"DELIBERI_POCKET_URL", "pocket.example", true},
	} {
		t.Run(tc.env+"="+tc.value, func(t *testing.T) {
			t.Setenv("DELIBERI_HOSTNAME", "deliberi.example")
			t.Setenv(tc.env, tc.value)
			if _, err := Load(context.Background()); (err != nil) != tc.wantError {
				t.Errorf("Load() with %s=%q: error = %v, wantError = %v", tc.env, tc.value, err, tc.wantError)
			}
		})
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

func TestLoadNotifyEndpoint(t *testing.T) {
	for endpoint, want := range map[string]string{
		"":                                       "https://deliberi.example",
		"https://instance.deliberi.example":      "https://instance.deliberi.example",
		"http://instance.deliberi.example":       "",
		"https://":                               "",
		"https://user@instance.deliberi.example": "",
		"https://instance.deliberi.example?key=value": "",
		"https://instance.deliberi.example#fragment":  "",
	} {
		t.Run(endpoint, func(t *testing.T) {
			t.Setenv("DELIBERI_HOSTNAME", "deliberi.example")
			t.Setenv("DELIBERI_NOTIFY_ENDPOINT", endpoint)
			cfg, err := Load(context.Background())
			if want == "" {
				if err == nil {
					t.Fatal("accepted an invalid endpoint")
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			if cfg.NotifyEndpoint != want {
				t.Errorf("endpoint = %q, want %q", cfg.NotifyEndpoint, want)
			}
		})
	}
}
