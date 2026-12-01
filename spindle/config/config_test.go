package config

import (
	"context"
	"os"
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
	t.Setenv("SPINDLE_CONTACT_EMAIL", "ops@spindle.example.com")
}

func mustLoad(t *testing.T) *Config {
	t.Helper()
	cfg, err := Load(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	return cfg
}

func TestLoadAllowsUnconfiguredMicroVMEngine(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_MICROVM_PIPELINES_IMAGE_DIR", "")

	cfg := mustLoad(t)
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

func TestLoadRequiresContactEmailForCoordinatorRoles(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_CONTACT_EMAIL", " ")

	for _, role := range []string{"standalone", "mill"} {
		t.Run(role, func(t *testing.T) {
			t.Setenv("SPINDLE_ROLE", role)
			_, err := Load(context.Background())
			if err == nil || !strings.Contains(err.Error(), "SPINDLE_CONTACT_EMAIL") {
				t.Fatalf("Load without a contact email under SPINDLE_ROLE=%s = %v, want a SPINDLE_CONTACT_EMAIL error", role, err)
			}
		})
	}
}

func TestLoadRejectsRelativePolicyLinks(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_LINKS_TERMS_OF_SERVICE", "/tos")

	_, err := Load(context.Background())
	if err == nil || !strings.Contains(err.Error(), "SPINDLE_LINKS_TERMS_OF_SERVICE") {
		t.Fatalf("Load with a relative terms of service link = %v, want a SPINDLE_LINKS_TERMS_OF_SERVICE error", err)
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
	cfg := mustLoad(t)
	if cfg.OIDC.KeyPath != "/keys/oidc.pem" || cfg.OIDC.KeyID != "spindle-oidc" {
		t.Fatalf("oidc config = %+v, want the configured key path and key id", cfg.OIDC)
	}
}

func TestLoadAllowsExecutorWithoutOwner(t *testing.T) {
	t.Setenv("SPINDLE_ROLE", "executor")
	t.Setenv("SPINDLE_SERVER_HOSTNAME", "worker-1")
	t.Setenv("SPINDLE_MILL_URL", "wss://spindle.example.com/mill")
	t.Setenv("SPINDLE_MILL_SHARED_SECRET", "secret")

	cfg := mustLoad(t)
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
	cfg := mustLoad(t)
	if cfg.Mill.MaxJumpConnections != 17 {
		t.Fatalf("max jump connections = %d, want 17", cfg.Mill.MaxJumpConnections)
	}
}

func TestLoadMetricsListenAddr(t *testing.T) {
	standaloneEnv(t)

	cfg := mustLoad(t)
	if cfg.Server.MetricsListenAddr != "127.0.0.1:9091" {
		t.Errorf("default MetricsListenAddr = %q, want 127.0.0.1:9091", cfg.Server.MetricsListenAddr)
	}

	t.Setenv("SPINDLE_SERVER_METRICS_LISTEN_ADDR", "0.0.0.0:9999")
	cfg = mustLoad(t)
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

	cfg := mustLoad(t)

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
	vars := []string{
		"SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB", "SPINDLE_QUOTA_USER_WORKFLOWS", "SPINDLE_QUOTA_USER_VCPUS", "SPINDLE_QUOTA_USER_MEMORY_MIB", "SPINDLE_QUOTA_USER_DISK_MIB", "SPINDLE_QUOTA_USER_CI_MINUTES_MONTHLY",
		"SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB", "SPINDLE_QUOTA_REPO_WORKFLOWS", "SPINDLE_QUOTA_REPO_VCPUS", "SPINDLE_QUOTA_REPO_MEMORY_MIB", "SPINDLE_QUOTA_REPO_DISK_MIB", "SPINDLE_QUOTA_REPO_CI_MINUTES_MONTHLY",
		"SPINDLE_QUOTA_USER_WORKFLOW_VCPUS", "SPINDLE_QUOTA_USER_WORKFLOW_MEMORY_MIB", "SPINDLE_QUOTA_USER_WORKFLOW_DISK_MIB",
		"SPINDLE_QUOTA_REPO_WORKFLOW_VCPUS", "SPINDLE_QUOTA_REPO_WORKFLOW_MEMORY_MIB", "SPINDLE_QUOTA_REPO_WORKFLOW_DISK_MIB",
	}
	const overflow = "9223372036854775807"
	zeros := map[string]string{}
	for _, v := range vars {
		zeros[v] = "0"
	}
	cases := map[string]struct {
		envs    map[string]string
		wantErr bool
	}{
		"valid defaults": {zeros, false},
		"valid positive values": {map[string]string{
			"SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB":  "100",
			"SPINDLE_QUOTA_USER_WORKFLOWS":          "5",
			"SPINDLE_QUOTA_USER_VCPUS":              "4",
			"SPINDLE_QUOTA_USER_MEMORY_MIB":         "4096",
			"SPINDLE_QUOTA_USER_DISK_MIB":           "10240",
			"SPINDLE_QUOTA_USER_CI_MINUTES_MONTHLY": "3000",
		}, false},
		"user cache storage overflow": {map[string]string{"SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB": overflow}, true},
		"repo cache storage overflow": {map[string]string{"SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB": overflow}, true},
	}
	for _, v := range vars {
		cases["negative "+v] = struct {
			envs    map[string]string
			wantErr bool
		}{map[string]string{v: "-1"}, true}
	}

	for name, tt := range cases {
		t.Run(name, func(t *testing.T) {
			for _, v := range vars {
				t.Setenv(v, "")
			}
			standaloneEnv(t)
			t.Setenv("SPINDLE_TRACING_SAMPLE_RATIO", "1.0")
			for k, v := range tt.envs {
				t.Setenv(k, v)
			}
			if _, err := Load(context.Background()); (err != nil) != tt.wantErr {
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

	cfg := mustLoad(t)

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

func TestUserCacheStorageDefaultsToFiveGiB(t *testing.T) {
	t.Setenv("SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB", "")
	os.Unsetenv("SPINDLE_QUOTA_REPO_CACHE_STORAGE_MIB")
	t.Setenv("SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB", "")
	os.Unsetenv("SPINDLE_QUOTA_USER_CACHE_STORAGE_MIB")
	defaults, err := LoadQuotaDefaults(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	user, repo := defaults[quota.ScopeUser][quota.ResourceCacheStorageBytes], defaults[quota.ScopeRepo][quota.ResourceCacheStorageBytes]
	if user != 5<<30 || repo != 0 {
		t.Fatalf("user and repo cache storage = %d and %d bytes, want 5 GiB and 0", user, repo)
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

func TestLoadQuotaDefaultsCarriesMonthlyCIMinutes(t *testing.T) {
	t.Setenv("SPINDLE_QUOTA_USER_CI_MINUTES_MONTHLY", "3000")
	t.Setenv("SPINDLE_QUOTA_REPO_CI_MINUTES_MONTHLY", "500")
	defaults, err := LoadQuotaDefaults(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if got := defaults[quota.ScopeUser][quota.ResourceCIMinutesMonthly]; got != 3000 {
		t.Fatalf("user monthly ci minutes = %d, want 3000", got)
	}
	if got := defaults[quota.ScopeRepo][quota.ResourceCIMinutesMonthly]; got != 500 {
		t.Fatalf("repo monthly ci minutes = %d, want 500", got)
	}
}

func TestLoadQuotaDefaultsCarriesPerWorkflowLimits(t *testing.T) {
	defaults, err := LoadQuotaDefaults(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	for _, scope := range []quota.Scope{quota.ScopeUser, quota.ScopeRepo} {
		for limit := range quota.WorkflowLimits {
			if got := defaults[scope][limit]; got != 0 {
				t.Fatalf("default %s %s = %d, want 0 (unlimited)", scope, limit, got)
			}
		}
	}

	t.Setenv("SPINDLE_QUOTA_REPO_WORKFLOW_VCPUS", "2")
	t.Setenv("SPINDLE_QUOTA_REPO_WORKFLOW_MEMORY_MIB", "4096")
	t.Setenv("SPINDLE_QUOTA_USER_WORKFLOW_DISK_MIB", "10240")
	defaults, err = LoadQuotaDefaults(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	for _, want := range []struct {
		scope quota.Scope
		limit string
		value int64
	}{
		{quota.ScopeRepo, quota.ResourceWorkflowVCPUs, 2},
		{quota.ScopeRepo, quota.ResourceWorkflowMemoryMiB, 4096},
		{quota.ScopeUser, quota.ResourceWorkflowDiskMiB, 10240},
		{quota.ScopeUser, quota.ResourceWorkflowVCPUs, 0},
	} {
		if got := defaults[want.scope][want.limit]; got != want.value {
			t.Errorf("%s %s = %d, want %d", want.scope, want.limit, got, want.value)
		}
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

	cfg := mustLoad(t)
	if cfg.Cache.StoreID != "shared-cache" {
		t.Fatalf("cache store ID = %q, want shared-cache", cfg.Cache.StoreID)
	}
}

func TestLoadCacheMaxBytes(t *testing.T) {
	standaloneEnv(t)
	if cfg := mustLoad(t); cfg.Cache.MaxBytes != 0 {
		t.Fatalf("default cache max bytes = %d, want 0", cfg.Cache.MaxBytes)
	}
	t.Setenv("SPINDLE_CACHE_MAX_BYTES", "100000000000")
	if cfg := mustLoad(t); cfg.Cache.MaxBytes != 100000000000 {
		t.Fatalf("cache max bytes = %d, want 100000000000", cfg.Cache.MaxBytes)
	}
	t.Setenv("SPINDLE_CACHE_MAX_BYTES", "-1")
	if _, err := Load(context.Background()); err == nil {
		t.Fatal("negative cache max bytes accepted")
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

func TestLoadCorsAllowsAnyOriginUnlessTold(t *testing.T) {
	standaloneEnv(t)

	for _, tc := range []struct {
		name string
		set  bool
		env  string
		want []string
	}{
		{"unset allows any origin", false, "", []string{"*"}},
		{"empty turns cors off", true, "", nil},
		{"a list is kept", true, "https://a.example,https://b.example", []string{"https://a.example", "https://b.example"}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			if tc.set {
				t.Setenv("SPINDLE_SERVER_CORS_ORIGINS", tc.env)
			}
			got := mustLoad(t).Server.CorsOrigins
			if strings.Join(got, ",") != strings.Join(tc.want, ",") {
				t.Fatalf("cors origins = %q, want %q", got, tc.want)
			}
		})
	}
}

func TestLoadAdmissionDefaultsToClosed(t *testing.T) {
	standaloneEnv(t)

	cfg := mustLoad(t)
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

func TestSharesNixUploadWithOpenAdmission(t *testing.T) {
	tests := []struct {
		name string
		role Role
		adm  Admission
		url  string
		want bool
	}{
		{"open with upload url", RoleStandalone, AdmissionOpen, "ssh-ng://cache", true},
		{"open mill with upload url", RoleMill, AdmissionOpen, "https://cache", true},
		{"closed with upload url", RoleStandalone, AdmissionClosed, "ssh-ng://cache", false},
		{"open without upload url", RoleStandalone, AdmissionOpen, "", false},
		{"open with blank upload url", RoleStandalone, AdmissionOpen, " ", false},
		{"executor never knows admission", RoleExecutor, AdmissionOpen, "ssh-ng://cache", false},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			cfg := Config{Role: tt.role, Server: Server{Admission: tt.adm}, NixCache: NixCache{UploadURL: tt.url}}
			if got := cfg.SharesNixUploadWithOpenAdmission(); got != tt.want {
				t.Fatalf("SharesNixUploadWithOpenAdmission() = %v, want %v", got, tt.want)
			}
		})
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

func TestLoadLogsAddrNeedsHostAndPort(t *testing.T) {
	standaloneEnv(t)

	t.Setenv("SPINDLE_SERVER_LOGS_ADDR", "logs.example.com:3333")
	if cfg := mustLoad(t); cfg.Server.LogsAddr != "logs.example.com:3333" {
		t.Fatalf("logs addr = %q", cfg.Server.LogsAddr)
	}
	for _, value := range []string{"logs.example.com", ":3333", "logs.example.com:0", "logs.example.com:ssh", "ssh://logs.example.com:3333"} {
		t.Setenv("SPINDLE_SERVER_LOGS_ADDR", value)
		if _, err := Load(context.Background()); err == nil {
			t.Fatalf("Load accepted SPINDLE_SERVER_LOGS_ADDR=%s", value)
		}
	}
}

func TestLoadAdminsIncludeTheOwner(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_SERVER_ADMINS", "did:plc:nel, did:plc:squid,,")

	cfg := mustLoad(t)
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

	cfg := mustLoad(t)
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

	cfg := mustLoad(t)
	if cfg.Server.RepoJobWorkers != 256 {
		t.Fatalf("repo job workers = %d, want 256 when nothing is set", cfg.Server.RepoJobWorkers)
	}

	t.Setenv("SPINDLE_SERVER_REPO_JOB_WORKERS", "12")
	var err error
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

	cfg := mustLoad(t)
	if cfg.Server.NotifySlots != 64 {
		t.Fatalf("notify slots = %d, want 64 when nothing is set", cfg.Server.NotifySlots)
	}

	t.Setenv("SPINDLE_SERVER_NOTIFY_SLOTS", "8")
	var err error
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

	cfg := mustLoad(t)
	if len(cfg.Server.PriorityKnots) != 0 || cfg.Server.PriorityRepoJobWorkers != 0 {
		t.Fatalf("priority knots = %v, workers = %d, want none set by default", cfg.Server.PriorityKnots, cfg.Server.PriorityRepoJobWorkers)
	}

	t.Setenv("SPINDLE_SERVER_PRIORITY_KNOTS", "did:web:knot1.tangled.sh,knot2.example.com")
	t.Setenv("SPINDLE_SERVER_PRIORITY_REPO_JOB_WORKERS", "9")
	cfg = mustLoad(t)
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

func TestLoadValidatesAtticCache(t *testing.T) {
	standaloneEnv(t)
	if cfg := mustLoad(t); cfg.NixCache.MaxMiB != 0 || cfg.NixCache.Retention != 14*24*time.Hour {
		t.Fatalf("defaults = %d MiB, %v; want no cap and 14 days", cfg.NixCache.MaxMiB, cfg.NixCache.Retention)
	}

	const keyPath = "/keys/attic.pem"
	for _, tt := range []struct {
		name    string
		role    string
		env     map[string]string
		wantErr string
	}{
		{"valid standalone", "standalone", map[string]string{"ATTIC_URL": "http://attic", "ATTIC_KEY_PATH": keyPath}, ""},
		{"no key", "standalone", map[string]string{"ATTIC_URL": "http://attic"}, "ATTIC_KEY_PATH"},
		{"key without url", "standalone", map[string]string{"ATTIC_KEY_PATH": keyPath}, "must be set together"},
		{"executor needs no key", "executor", map[string]string{"ATTIC_URL": "http://attic"}, ""},
		{"second upload backend", "standalone", map[string]string{"ATTIC_URL": "http://attic", "ATTIC_KEY_PATH": keyPath, "UPLOAD_URL": "ssh-ng://cache"}, "one nix cache backend"},
		{"negative run upload cap", "standalone", map[string]string{"RUN_UPLOAD_MIB": "-1"}, "RUN_UPLOAD_MIB"},
		{"negative max mib", "standalone", map[string]string{"MAX_MIB": "-1"}, "MAX_MIB"},
		{"negative retention", "standalone", map[string]string{"RETENTION": "-1h"}, "RETENTION"},
	} {
		t.Run(tt.name, func(t *testing.T) {
			standaloneEnv(t)
			t.Setenv("SPINDLE_ROLE", tt.role)
			if tt.role == "executor" {
				t.Setenv("SPINDLE_MILL_URL", "http://mill")
				t.Setenv("SPINDLE_MILL_SHARED_SECRET", "secret")
			}
			for k, v := range tt.env {
				t.Setenv("SPINDLE_NIX_CACHE_"+k, v)
			}
			_, err := Load(context.Background())
			if tt.wantErr == "" && err != nil {
				t.Fatalf("Load: %v", err)
			}
			if tt.wantErr != "" && (err == nil || !strings.Contains(err.Error(), tt.wantErr)) {
				t.Fatalf("err = %v, want it to contain %q", err, tt.wantErr)
			}
		})
	}
}
func TestLoadRejectsNamespaceSettingsItDoesntHave(t *testing.T) {
	standaloneEnv(t)

	t.Setenv("SPINDLE_NAMESPACE_PIPELINES_DEFAULT_MACHINE", "linux/arm64:4x8")
	mustLoad(t)
	t.Setenv("SPINDLE_NAMESPACE_PIPELINES_MAX_CONCURRENT_WORKFLOWS", "48")
	_, err := Load(context.Background())
	if err == nil || !strings.Contains(err.Error(), "SPINDLE_NAMESPACE_PIPELINES_MAX_CONCURRENT_WORKFLOWS") {
		t.Fatalf("Load = %v, want it to name the setting namespace doesn't have", err)
	}
}

func TestLoadChecksTheNamespaceWorkflowTimeout(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_NAMESPACE_PIPELINES_ENABLED", "true")
	t.Setenv("SPINDLE_OIDC_ISSUER", "https://tokens.spindle.example.com")
	t.Setenv("SPINDLE_OIDC_KEY_PATH", "/keys/oidc.pem")

	for _, value := range []string{"30m", "6h"} {
		t.Setenv("SPINDLE_NAMESPACE_PIPELINES_WORKFLOW_TIMEOUT", value)
		mustLoad(t)
	}
	for _, value := range []string{"30", "0s", "-5m", "7h"} {
		t.Setenv("SPINDLE_NAMESPACE_PIPELINES_WORKFLOW_TIMEOUT", value)
		if _, err := Load(context.Background()); err == nil {
			t.Fatalf("Load accepted SPINDLE_NAMESPACE_PIPELINES_WORKFLOW_TIMEOUT=%s", value)
		}
	}
}

func TestAPrivateRepoUploadsToTheSharedCacheOnlyWhenTheOperatorSharesThem(t *testing.T) {
	standaloneEnv(t)
	t.Setenv("SPINDLE_NIX_CACHE_UPLOAD_URL", " ssh-ng://cache ")
	cfg := mustLoad(t)
	if got := cfg.NixCache.UploadURLFor(false); got != "ssh-ng://cache" {
		t.Fatalf("a public repo uploads to %q, want ssh-ng://cache", got)
	}
	if got := cfg.NixCache.UploadURLFor(true); got != "" {
		t.Fatalf("a private repo uploads to %q by default, want nowhere", got)
	}

	t.Setenv("SPINDLE_NIX_CACHE_SHARE_PRIVATE_BUILDS", "true")
	if got := mustLoad(t).NixCache.UploadURLFor(true); got != "ssh-ng://cache" {
		t.Fatalf("a private repo uploads to %q once the operator shares them, want ssh-ng://cache", got)
	}
}
