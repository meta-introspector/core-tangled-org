package config

import (
	"context"
	"strings"
	"testing"
	"time"

	"tangled.org/core/spindle/quota"
)

func standaloneEnv(t *testing.T) {
	t.Helper()
	t.Setenv("SPINDLE_SERVER_HOSTNAME", "spindle.example.com")
	t.Setenv("SPINDLE_SERVER_OWNER", "did:web:spindle.example.com")
	t.Setenv("SPINDLE_SERVER_KEY_PATH", "/keys/spindle.pem")
}

func TestLoadAllowsUnconfiguredMicroVMEngine(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_MICROVM_PIPELINES_IMAGE_DIR", "")

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.MicroVMPipelines.ImageDir != "" {
		t.Fatalf("image directory = %q, want empty", cfg.MicroVMPipelines.ImageDir)
	}
	if cfg.Mill.DrainTimeout != 20*time.Minute {
		t.Fatalf("drain timeout = %s, want 20m", cfg.Mill.DrainTimeout)
	}
}

func TestLoadRequiresOwnerForCoordinatorRoles(t *testing.T) {
	t.Setenv("SPINDLE_SERVER_HOSTNAME", "spindle.example.com")
	t.Setenv("SPINDLE_SERVER_OWNER", "")

	for _, role := range []string{"standalone", "mill"} {
		t.Run(role, func(t *testing.T) {
			t.Setenv("SPINDLE_ROLE", role)
			if _, err := Load(context.Background()); err == nil {
				t.Fatalf("Load accepted SPINDLE_ROLE=%s without an owner", role)
			}
		})
	}
}

func TestLoadRequiresTheOIDCFieldsTogether(t *testing.T) {
	standaloneEnv(t)

	t.Setenv("SPINDLE_OIDC_KEY_PATH", "")
	t.Setenv("SPINDLE_OIDC_KEY_ID", "spindle-oidc")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted a key id without a key path")
	}

	t.Setenv("SPINDLE_OIDC_KEY_PATH", "/keys/oidc.pem")
	t.Setenv("SPINDLE_OIDC_ISSUER", "")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted a key path without an issuer")
	}

	t.Setenv("SPINDLE_OIDC_ISSUER", "https://tokens.spindle.tangled.sh")
	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.OIDC.KeyPath != "/keys/oidc.pem" || cfg.OIDC.KeyID != "spindle-oidc" {
		t.Fatalf("oidc config = %+v, want the configured key path and key id", cfg.OIDC)
	}
}

func TestLoadAllowsExecutorWithoutOwner(t *testing.T) {
	t.Setenv("SPINDLE_ROLE", "executor")
	t.Setenv("SPINDLE_SERVER_HOSTNAME", "worker-1")
	t.Setenv("SPINDLE_MILL_URL", "wss://spindle.example.com/mill")
	t.Setenv("SPINDLE_MILL_SHARED_SECRET", "secret")

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Server.Owner != "" {
		t.Fatalf("owner = %q, want empty", cfg.Server.Owner)
	}
}

func TestLoadRejectsNonPositiveDrainTimeout(t *testing.T) {
	standaloneEnv(t)

	for _, timeout := range []string{"0s", "-1s"} {
		t.Run(timeout, func(t *testing.T) {
			t.Setenv("SPINDLE_MILL_DRAIN_TIMEOUT", timeout)
			if _, err := Load(context.Background()); err == nil {
				t.Fatalf("Load accepted drain timeout %s", timeout)
			}
		})
	}
}

func TestLoadRejectsInvalidScheduleLimits(t *testing.T) {
	standaloneEnv(t)
	for _, tc := range []struct{ name, key, value string }{
		{"disabled interval", "SPINDLE_SCHEDULE_MINIMUM_INTERVAL", "0s"},
		{"sub-minute interval", "SPINDLE_SCHEDULE_MINIMUM_INTERVAL", "30s"},
		{"fractional minute", "SPINDLE_SCHEDULE_MINIMUM_INTERVAL", "90s"},
		{"no workers", "SPINDLE_SCHEDULE_CONCURRENCY", "0"},
		{"negative workers", "SPINDLE_SCHEDULE_CONCURRENCY", "-1"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv(tc.key, tc.value)
			if _, err := Load(context.Background()); err == nil {
				t.Fatalf("Load accepted %s=%s", tc.key, tc.value)
			}
		})
	}
}

func TestLoadRequiresJumpHostKey(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_ROLE", "mill")
	t.Setenv("SPINDLE_MILL_JUMP_LISTEN_ADDR", "0.0.0.0:22")

	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted a jump listener without a host key path")
	}
}

func TestLoadRejectsJumpListenerOutsideMill(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_ROLE", "standalone")
	t.Setenv("SPINDLE_MILL_JUMP_LISTEN_ADDR", "0.0.0.0:22")
	t.Setenv("SPINDLE_MILL_JUMP_HOST_KEY_PATH", "/tmp/jump-host-key")

	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted a mill jump listener in standalone mode")
	}
}

func TestLoadValidatesMaxJumpConnections(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_ROLE", "mill")
	t.Setenv("SPINDLE_MILL_JUMP_LISTEN_ADDR", "0.0.0.0:22")
	t.Setenv("SPINDLE_MILL_JUMP_HOST_KEY_PATH", "/tmp/jump-host-key")
	t.Setenv("SPINDLE_MILL_MAX_JUMP_CONNECTIONS", "0")

	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted a non-positive jump connection limit")
	}

	t.Setenv("SPINDLE_MILL_MAX_JUMP_CONNECTIONS", "17")
	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Mill.MaxJumpConnections != 17 {
		t.Fatalf("max jump connections = %d, want 17", cfg.Mill.MaxJumpConnections)
	}
}

func TestLoadMetricsListenAddr(t *testing.T) {
	standaloneEnv(t)

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Server.MetricsListenAddr != "127.0.0.1:9091" {
		t.Errorf("default MetricsListenAddr = %q, want 127.0.0.1:9091", cfg.Server.MetricsListenAddr)
	}

	t.Setenv("SPINDLE_SERVER_METRICS_LISTEN_ADDR", "0.0.0.0:9999")
	cfg, err = Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Server.MetricsListenAddr != "0.0.0.0:9999" {
		t.Errorf("overridden MetricsListenAddr = %q, want 0.0.0.0:9999", cfg.Server.MetricsListenAddr)
	}
}

func TestLoadTracingConfig(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_TRACING_ENDPOINT", "tempo:4318")
	t.Setenv("SPINDLE_TRACING_SERVICE_NAME", "spindle-test")
	t.Setenv("SPINDLE_TRACING_SAMPLE_RATIO", "0.5")
	t.Setenv("SPINDLE_TRACING_INSECURE", "true")

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}

	if cfg.Tracing.Endpoint != "tempo:4318" {
		t.Errorf("Endpoint = %q, want tempo:4318", cfg.Tracing.Endpoint)
	}
	if cfg.Tracing.ServiceName != "spindle-test" {
		t.Errorf("ServiceName = %q, want spindle-test", cfg.Tracing.ServiceName)
	}
	if cfg.Tracing.SampleRatio != 0.5 {
		t.Errorf("SampleRatio = %f, want 0.5", cfg.Tracing.SampleRatio)
	}
	if !cfg.Tracing.Insecure {
		t.Errorf("Insecure = %t, want true", cfg.Tracing.Insecure)
	}
}

func TestLoadTracingConfigValidation(t *testing.T) {
	standaloneEnv(t)

	t.Setenv("SPINDLE_TRACING_SAMPLE_RATIO", "1.5")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("expected error for SampleRatio > 1")
	}

	t.Setenv("SPINDLE_TRACING_SAMPLE_RATIO", "-0.1")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("expected error for SampleRatio < 0")
	}

	t.Setenv("SPINDLE_TRACING_SAMPLE_RATIO", "NaN")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("expected error for NaN SampleRatio")
	}
}

func TestLoadQuotaLimitsValidation(t *testing.T) {
	tests := []struct {
		name    string
		envs    map[string]string
		wantErr bool
	}{
		{
			name: "valid defaults",
			envs: map[string]string{
				"SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB": "0",
				"SPINDLE_QUOTA_USER_WORKFLOWS":         "0",
				"SPINDLE_QUOTA_USER_VCPUS":             "0",
				"SPINDLE_QUOTA_USER_MEMORY_MIB":        "0",
				"SPINDLE_QUOTA_USER_DISK_MIB":          "0",
				"SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB": "0",
				"SPINDLE_QUOTA_REPO_WORKFLOWS":         "0",
				"SPINDLE_QUOTA_REPO_VCPUS":             "0",
				"SPINDLE_QUOTA_REPO_MEMORY_MIB":        "0",
				"SPINDLE_QUOTA_REPO_DISK_MIB":          "0",
			},
			wantErr: false,
		},
		{
			name: "valid positive values",
			envs: map[string]string{
				"SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB": "100",
				"SPINDLE_QUOTA_USER_WORKFLOWS":         "5",
				"SPINDLE_QUOTA_USER_VCPUS":             "4",
				"SPINDLE_QUOTA_USER_MEMORY_MIB":        "4096",
				"SPINDLE_QUOTA_USER_DISK_MIB":          "10240",
			},
			wantErr: false,
		},
		{
			name: "negative user cache storage",
			envs: map[string]string{
				"SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative user workflows",
			envs: map[string]string{
				"SPINDLE_QUOTA_USER_WORKFLOWS": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative user vcpus",
			envs: map[string]string{
				"SPINDLE_QUOTA_USER_VCPUS": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative user memory",
			envs: map[string]string{
				"SPINDLE_QUOTA_USER_MEMORY_MIB": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative user disk",
			envs: map[string]string{
				"SPINDLE_QUOTA_USER_DISK_MIB": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative repo cache storage",
			envs: map[string]string{
				"SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative repo workflows",
			envs: map[string]string{
				"SPINDLE_QUOTA_REPO_WORKFLOWS": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative repo vcpus",
			envs: map[string]string{
				"SPINDLE_QUOTA_REPO_VCPUS": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative repo memory",
			envs: map[string]string{
				"SPINDLE_QUOTA_REPO_MEMORY_MIB": "-1",
			},
			wantErr: true,
		},
		{
			name: "negative repo disk",
			envs: map[string]string{
				"SPINDLE_QUOTA_REPO_DISK_MIB": "-1",
			},
			wantErr: true,
		},
		{
			name: "user cache storage overflow",
			envs: map[string]string{
				"SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB": "9223372036854775807",
			},
			wantErr: true,
		},
		{
			name: "repo cache storage overflow",
			envs: map[string]string{
				"SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB": "9223372036854775807",
			},
			wantErr: true,
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			t.Setenv("SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB", "")
			t.Setenv("SPINDLE_QUOTA_USER_WORKFLOWS", "")
			t.Setenv("SPINDLE_QUOTA_USER_VCPUS", "")
			t.Setenv("SPINDLE_QUOTA_USER_MEMORY_MIB", "")
			t.Setenv("SPINDLE_QUOTA_USER_DISK_MIB", "")
			t.Setenv("SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB", "")
			t.Setenv("SPINDLE_QUOTA_REPO_WORKFLOWS", "")
			t.Setenv("SPINDLE_QUOTA_REPO_VCPUS", "")
			t.Setenv("SPINDLE_QUOTA_REPO_MEMORY_MIB", "")
			t.Setenv("SPINDLE_QUOTA_REPO_DISK_MIB", "")

			t.Setenv("SPINDLE_SERVER_HOSTNAME", "spindle.example.com")
			t.Setenv("SPINDLE_SERVER_OWNER", "did:web:spindle.example.com")
			t.Setenv("SPINDLE_SERVER_KEY_PATH", "/keys/spindle.pem")
			t.Setenv("SPINDLE_TRACING_SAMPLE_RATIO", "1.0")

			for k, v := range tt.envs {
				t.Setenv(k, v)
			}

			_, err := Load(context.Background())
			if (err != nil) != tt.wantErr {
				t.Errorf("Load() error = %v, wantErr = %v", err, tt.wantErr)
			}
		})
	}
}

func TestLoadLoggingConfig(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_LOGGING_ENDPOINT", "loki:4318")
	t.Setenv("SPINDLE_LOGGING_SERVICE_NAME", "spindle-log-test")
	t.Setenv("SPINDLE_LOGGING_INSECURE", "true")

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}

	if cfg.Logging.Endpoint != "loki:4318" {
		t.Errorf("Endpoint = %q, want loki:4318", cfg.Logging.Endpoint)
	}
	if cfg.Logging.ServiceName != "spindle-log-test" {
		t.Errorf("ServiceName = %q, want spindle-log-test", cfg.Logging.ServiceName)
	}
	if !cfg.Logging.Insecure {
		t.Errorf("Insecure = %t, want true", cfg.Logging.Insecure)
	}
}

func TestLoadLoggingConfigValidation(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_LOGGING_ENDPOINT", "loki:4318")
	t.Setenv("SPINDLE_LOGGING_SERVICE_NAME", "")

	if _, err := Load(context.Background()); err == nil {
		t.Fatal("expected error for empty ServiceName when logging endpoint is configured")
	}
}

func TestLoadQuotaDefaultsDoesNotRequireServerConfiguration(t *testing.T) {
	t.Setenv("SPINDLE_QUOTA_USER_WORKFLOWS", "3")
	defaults, err := LoadQuotaDefaults(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if got := defaults[quota.ScopeUser][quota.ResourceWorkflows]; got != 3 {
		t.Fatalf("user workflow limit = %d, want 3", got)
	}
}

func TestLoadQuotaDefaultsRejectsNegativeLimits(t *testing.T) {
	t.Setenv("SPINDLE_QUOTA_REPO_VCPUS", "-1")
	if _, err := LoadQuotaDefaults(context.Background()); err == nil {
		t.Fatal("negative quota limit accepted")
	}
}

func TestLoadCacheStoreID(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_CACHE_STORE_ID", "shared-cache")

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Cache.StoreID != "shared-cache" {
		t.Fatalf("cache store ID = %q, want shared-cache", cfg.Cache.StoreID)
	}
}

func TestLoadRequiresSigningKeyForCoordinatorRoles(t *testing.T) {
	t.Setenv("SPINDLE_SERVER_HOSTNAME", "spindle.example.com")
	t.Setenv("SPINDLE_SERVER_OWNER", "did:web:spindle.example.com")
	t.Setenv("SPINDLE_SERVER_KEY_PATH", "")

	for _, role := range []string{"standalone", "mill"} {
		t.Run(role, func(t *testing.T) {
			t.Setenv("SPINDLE_ROLE", role)
			_, err := Load(context.Background())
			if err == nil || !strings.Contains(err.Error(), "SPINDLE_SERVER_KEY_PATH") {
				t.Fatalf("Load without a signing key under SPINDLE_ROLE=%s = %v, want a SPINDLE_SERVER_KEY_PATH error", role, err)
			}
		})
	}
}

func TestLoadAdmissionDefaultsToClosed(t *testing.T) {
	standaloneEnv(t)

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Server.Admission != AdmissionClosed || cfg.Server.OpenAdmission() {
		t.Fatalf("admission = %q, want closed when nothing is set", cfg.Server.Admission)
	}
}

func TestLoadAdmissionParsesOpenAndClosed(t *testing.T) {
	standaloneEnv(t)

	for _, want := range []Admission{AdmissionOpen, AdmissionClosed} {
		t.Setenv("SPINDLE_SERVER_ADMISSION", string(want))
		cfg, err := Load(context.Background())
		if err != nil {
			t.Fatalf("Load rejected %q: %v", want, err)
		}
		if cfg.Server.Admission != want || cfg.Server.OpenAdmission() != (want == AdmissionOpen) {
			t.Fatalf("admission = %q, want %q", cfg.Server.Admission, want)
		}
	}
}

func TestLoadRejectsUnknownAdmission(t *testing.T) {
	standaloneEnv(t)

	for _, value := range []string{"Open", "everyone", "true", "yes"} {
		t.Setenv("SPINDLE_SERVER_ADMISSION", value)
		if _, err := Load(context.Background()); err == nil {
			t.Fatalf("Load accepted SPINDLE_SERVER_ADMISSION=%s", value)
		}
	}
}

func TestLoadAdminsIncludeTheOwner(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_SERVER_ADMINS", "did:plc:nel, did:plc:squid,,")

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	for _, did := range []string{"did:web:spindle.example.com", "did:plc:nel", "did:plc:squid"} {
		if !cfg.Server.IsAdmin(did) {
			t.Errorf("%s isn't an admin, admins = %v", did, cfg.Server.Admins)
		}
	}
	for _, did := range []string{"did:plc:stranger", ""} {
		if cfg.Server.IsAdmin(did) {
			t.Errorf("%q is an admin", did)
		}
	}
}

func TestLoadAdminsDefaultToJustTheOwner(t *testing.T) {
	standaloneEnv(t)

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if len(cfg.Server.Admins) != 0 || !cfg.Server.IsAdmin(cfg.Server.Owner) {
		t.Fatalf("admins = %v, want only the owner", cfg.Server.Admins)
	}
}

func TestLoadRejectsAdminsThatAreNotDids(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_SERVER_ADMINS", "did:plc:nel,alice.example.com")

	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted a handle in SPINDLE_SERVER_ADMINS")
	}
}

func TestLoadRepoJobWorkersDefaultsAndIsRead(t *testing.T) {
	standaloneEnv(t)

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Server.RepoJobWorkers != 256 {
		t.Fatalf("repo job workers = %d, want 256 when nothing is set", cfg.Server.RepoJobWorkers)
	}

	t.Setenv("SPINDLE_SERVER_REPO_JOB_WORKERS", "12")
	cfg, err = Load(context.Background())
	if err != nil || cfg.Server.RepoJobWorkers != 12 {
		t.Fatalf("repo job workers = %d, %v, want the configured 12", cfg.Server.RepoJobWorkers, err)
	}

	t.Setenv("SPINDLE_SERVER_REPO_JOB_WORKERS", "0")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted no repo job workers")
	}
}

func TestLoadNotifySlotsDefaultsAndIsRead(t *testing.T) {
	standaloneEnv(t)

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Server.NotifySlots != 64 {
		t.Fatalf("notify slots = %d, want 64 when nothing is set", cfg.Server.NotifySlots)
	}

	t.Setenv("SPINDLE_SERVER_NOTIFY_SLOTS", "8")
	cfg, err = Load(context.Background())
	if err != nil || cfg.Server.NotifySlots != 8 {
		t.Fatalf("notify slots = %d, %v, want the configured 8", cfg.Server.NotifySlots, err)
	}

	t.Setenv("SPINDLE_SERVER_NOTIFY_SLOTS", "0")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted no notify slots")
	}
}

func TestLoadPriorityKnotsAndTheirWorkersAreRead(t *testing.T) {
	standaloneEnv(t)

	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if len(cfg.Server.PriorityKnots) != 0 || cfg.Server.PriorityRepoJobWorkers != 0 {
		t.Fatalf("priority knots = %v, workers = %d, want none set by default", cfg.Server.PriorityKnots, cfg.Server.PriorityRepoJobWorkers)
	}

	t.Setenv("SPINDLE_SERVER_PRIORITY_KNOTS", "did:web:knot1.tangled.sh,knot2.example.com")
	t.Setenv("SPINDLE_SERVER_PRIORITY_REPO_JOB_WORKERS", "9")
	cfg, err = Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if got := cfg.Server.PriorityKnots; len(got) != 2 || got[0] != "did:web:knot1.tangled.sh" || got[1] != "knot2.example.com" {
		t.Fatalf("priority knots = %v, want both spellings as given", got)
	}
	if cfg.Server.PriorityRepoJobWorkers != 9 {
		t.Fatalf("priority workers = %d, want 9", cfg.Server.PriorityRepoJobWorkers)
	}

	t.Setenv("SPINDLE_SERVER_PRIORITY_REPO_JOB_WORKERS", "-1")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted a negative number of priority workers")
	}
}

func TestLoadPriorityNotifySlotsDefaultsAndIsRead(t *testing.T) {
	standaloneEnv(t)

	cfg, err := Load(context.Background())
	if err != nil || cfg.Server.PriorityNotifySlots != 0 {
		t.Fatalf("priority notify slots = %d, %v, want 0 (a quarter of the pool) when nothing is set", cfg.Server.PriorityNotifySlots, err)
	}

	t.Setenv("SPINDLE_SERVER_PRIORITY_NOTIFY_SLOTS", "6")
	cfg, err = Load(context.Background())
	if err != nil || cfg.Server.PriorityNotifySlots != 6 {
		t.Fatalf("priority notify slots = %d, %v, want the configured 6", cfg.Server.PriorityNotifySlots, err)
	}

	t.Setenv("SPINDLE_SERVER_PRIORITY_NOTIFY_SLOTS", "-1")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("Load accepted a negative number of priority notify slots")
	}
}
