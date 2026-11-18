package config

import (
	"context"
	"fmt"
	"maps"
	"math"
	"net"
	"net/url"
	"os"
	"reflect"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/sethvargo/go-envconfig"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/xrpc/serviceauth"
)

type Server struct {
	ListenAddr        string    `env:"LISTEN_ADDR, default=0.0.0.0:6555"`
	MetricsListenAddr string    `env:"METRICS_LISTEN_ADDR, default=127.0.0.1:9091"`
	DBPath            string    `env:"DB_PATH, default=spindle.db"`
	RepoDir           string    `env:"REPO_DIR, default=repos"`
	Hostname          string    `env:"HOSTNAME, required"`
	JetstreamEndpoint string    `env:"JETSTREAM_ENDPOINT, default=wss://jetstream1.us-west.bsky.network/subscribe"`
	Hydrant           Hydrant   `env:",prefix=HYDRANT_"`
	PlcUrl            string    `env:"PLC_URL, default=https://plc.directory"`
	LiarPds           string    `env:"LIAR_PDS"`    // holds the records of accounts that haven't moved them to their own pds yet
	FosterKnot        string    `env:"FOSTER_KNOT"` // holds the manifests of repos whose knot doesn't have them yet
	Dev               bool      `env:"DEV, default=false"`
	DevExtraHosts     []string  `env:"DEV_EXTRA_HOSTS"`
	Owner             string    `env:"OWNER"`
	Admins            []string  `env:"ADMINS"`                    // dids that can run the admin routes, on top of the owner
	Admission         Admission `env:"ADMISSION, default=closed"` // who the spindle runs ci for, besides admins and the allow-list
	KeyPath           string    `env:"KEY_PATH"`                  // PEM holding the EC P-256 key behind the spindle's did document
	Secrets           Secrets   `env:",prefix=SECRETS_"`
	LogDir            string    `env:"LOG_DIR, default=/var/log/spindle"`
	MaxJobCount       int       `env:"MAX_JOB_COUNT, default=2"`        // max number of pipelines that run at a time
	RepoJobWorkers    int       `env:"REPO_JOB_WORKERS, default=256"`   // repos refreshed, and their record marks and pull events worked through, at once
	NotifySlots       int       `env:"NOTIFY_SLOTS, default=64"`        // notify events from knots that fetch or sync at once, shared between knots
	LogMaxBytes       int64     `env:"LOG_MAX_BYTES, default=33554432"` // size of one workflow's stored jsonl log, envelope included, not raw output. output past it is dropped, 0 means no cap
	DockerSocket      string    `env:"DOCKER_SOCKET"`                   // path to a docker socket to expose to workflow containers
	CorsOrigins       []string  `env:"CORS_ORIGINS, default=*"`         // origins browsers may call xrpc from. set it empty to turn cors off
	LogsAddr          string    `env:"LOGS_ADDR"`                       // host:port of a cilogs ssh server, sent back to a knot whose push scheduled a pipeline

	PriorityKnots          []string `env:"PRIORITY_KNOTS"`                       // knot dids or hosts whose repos get workers and notify slots no other knot can use
	PriorityRepoJobWorkers int      `env:"PRIORITY_REPO_JOB_WORKERS, default=0"` // repo job workers only the priority knots use, 0 means a quarter of REPO_JOB_WORKERS
	PriorityNotifySlots    int      `env:"PRIORITY_NOTIFY_SLOTS, default=0"`     // notify slots only the priority knots use, 0 means a quarter of NOTIFY_SLOTS
}

// policy documents org.tangled.spindle.describeSpindle points to
type Links struct {
	PrivacyPolicy  string `env:"PRIVACY_POLICY"`
	TermsOfService string `env:"TERMS_OF_SERVICE"`
}

// how to reach the spindle operator, served by org.tangled.spindle.describeSpindle
type Contact struct {
	Email string `env:"EMAIL"`
}

type Hydrant struct {
	// Dir holds the embedded hydrant's db, its api socket and spindle's cursor
	Dir string `env:"DIR, default=hydrant"`
}

// closed serves admins and the allow-list, open serves anyone who isn't banned
type Admission string

const (
	AdmissionClosed Admission = "closed"
	AdmissionOpen   Admission = "open"
)

func (s Server) Did() syntax.DID {
	return serviceauth.DidWeb(s.Hostname)
}

func (s Server) IsAdmin(did string) bool {
	return did != "" && (did == s.Owner || slices.Contains(s.Admins, did))
}

// anything but an explicit open counts as closed, so a bare Server{} fails shut
func (s Server) OpenAdmission() bool {
	return s.Admission == AdmissionOpen
}

type Secrets struct {
	Provider string        `env:"PROVIDER, default=sqlite"`
	OpenBao  OpenBaoConfig `env:",prefix=OPENBAO_"`
}

type OpenBaoConfig struct {
	ProxyAddr string `env:"PROXY_ADDR, default=http://127.0.0.1:8200"`
	Mount     string `env:"MOUNT, default=spindle"`
}

type NixeryPipelines struct {
	Nixery                 string `env:"NIXERY, default=nixery.tangled.sh"`
	WorkflowTimeout        string `env:"WORKFLOW_TIMEOUT, default=5m"`
	MaxJobMemoryMB         int64  `env:"MAX_JOB_MEMORY_MB, default=6144"`     // per-container memory limit in MiB (default 6 GiB)
	MaxConcurrentWorkflows int    `env:"MAX_CONCURRENT_WORKFLOWS, default=8"` // max number of workflow containers running at once (memory cap)
}

type ArtifactStoreDisk struct {
	Dir string `env:"DIR"`
}

type ArtifactStoreS3 struct {
	Bucket string `env:"BUCKET"`
	Region string `env:"REGION, default=us-east-1"`
}

type ArtifactStores struct {
	Disk ArtifactStoreDisk `env:",prefix=DISK_"`
	S3   ArtifactStoreS3   `env:",prefix=S3_"`
}

type LegacyS3 struct {
	LogBucket string `env:"LOG_BUCKET"`
}

// the trust anchor for ID tokens minted for CI runs
type OIDC struct {
	Issuer  string `env:"ISSUER"`   // the iss claim, e.g. https://tokens.spindle.tangled.sh
	KeyPath string `env:"KEY_PATH"` // PEM holding an EC P-256 private key
	KeyID   string `env:"KEY_ID"`   // defaults to the RFC 7638 thumbprint of the key
}

type Cache struct {
	Backend            string        `env:"BACKEND"` // "disk" or "s3"
	DiskDir            string        `env:"DISK_DIR"`
	S3Bucket           string        `env:"S3_BUCKET"`
	S3Prefix           string        `env:"S3_PREFIX, default=spindle/cache"`
	StoreID            string        `env:"STORE_ID"`
	Retention          time.Duration `env:"RETENTION, default=720h"`
	PruneInterval      time.Duration `env:"PRUNE_INTERVAL, default=1h"`
	MaxEntriesPerOwner int64         `env:"MAX_ENTRIES_PER_OWNER, default=1000"`
	MaxBytes           int64         `env:"MAX_BYTES, default=0"`
}

type MicroVMPipelines struct {
	ImageDir        string `env:"IMAGE_DIR"`
	OverlayDir      string `env:"OVERLAY_DIR"` // where microVM temporary disks will live
	DefaultImage    string `env:"DEFAULT_IMAGE, default=nixos-x86_64"`
	AgentPort       uint32 `env:"AGENT_PORT, default=10240"`
	EnableKVM       bool   `env:"ENABLE_KVM, default=true"`
	WorkflowTimeout string `env:"WORKFLOW_TIMEOUT, default=5m"`

	MaxTotalMemoryMiB int64 `env:"MAX_TOTAL_MEMORY_MIB, default=0"`
	MaxTotalVCPUs     int64 `env:"MAX_TOTAL_VCPUS, default=0"`
	MaxTotalDiskMiB   int64 `env:"MAX_TOTAL_DISK_MIB, default=0"`

	MaxWorkflowMemoryMiB int64 `env:"MAX_WORKFLOW_MEMORY_MIB, default=0"`
	MaxWorkflowVCPUs     int64 `env:"MAX_WORKFLOW_VCPUS, default=0"`
	MaxWorkflowDiskMiB   int64 `env:"MAX_WORKFLOW_DISK_MIB, default=0"`

	AgingThreshold time.Duration `env:"AGING_THRESHOLD, default=30s"`

	DebugSSH DebugSSH `env:",prefix=DEBUG_SSH_"`

	EnableCgroups    bool   `env:"ENABLE_CGROUPS, default=false"`
	CgroupParent     string `env:"CGROUP_PARENT, default=self"`
	CgroupPidsMax    int64  `env:"CGROUP_PIDS_MAX, default=4096"`
	CgroupSwapMaxMiB *int64 `env:"CGROUP_SWAP_MAX_MIB"`
	// cpu.max quota as a percentage of one core. 0 caps each vm at its
	// configured vcpu count, negative disables the limit
	CgroupCPUMaxPercent int64 `env:"CGROUP_CPU_MAX_PERCENT, default=0"`
	// io.weight for workflow cgroups (1-10000, kernel default 100). 0 leaves
	// io unlimited
	CgroupIOWeight uint64 `env:"CGROUP_IO_WEIGHT, default=0"`
	// memory.min that will get assigned to the supervisor (spindle itself) cgroup
	CgroupSupervisorMemoryMinMiB int64 `env:"CGROUP_SUPERVISOR_MEMORY_MIN_MIB, default=512"`
}

type DebugSSH struct {
	Enabled    bool   `env:"ENABLED, default=false"`
	ListenAddr string `env:"LISTEN_ADDR, default=0.0.0.0:2222"`
	JumpHost   string `env:"JUMP_HOST"`
	Host       string `env:"HOST"`
	// path to private key; if empty, spindle will generate one next to the db
	HostKeyPath string `env:"HOST_KEY_PATH"`
	// how long to keep a failed wf alive after failure, for sshing in
	GracePeriod time.Duration `env:"GRACE_PERIOD, default=5m"`
}

type NixCache struct {
	ReadURLs             []string `env:"READ_URLS"`
	TrustedPublicKeys    []string `env:"TRUSTED_PUBLIC_KEYS"`
	UploadURL            string   `env:"UPLOAD_URL"`
	RequireSignedUploads bool     `env:"REQUIRE_SIGNED_UPLOADS, default=false"`
	MaxStagedMiB         int64    `env:"MAX_STAGED_MIB, default=5120"`
	MaxStagedObjects     int      `env:"MAX_STAGED_OBJECTS, default=1024"`
	AtticURL             string   `env:"ATTIC_URL"`
	// rs256 key the mill and a standalone spindle use to mint attic tokens
	AtticKeyPath string `env:"ATTIC_KEY_PATH"`
	// raw nar MiB a run can upload when its repo has no limit. zero is no cap
	RunUploadMiB int64 `env:"RUN_UPLOAD_MIB, default=32768"`
	// total for all repo caches, counted in logical nar sizes. zero is no cap
	MaxMiB int64 `env:"MAX_MIB, default=0"`
	// paths unused this long get evicted. zero keeps them until a cache limit needs the room
	Retention          time.Duration `env:"RETENTION, default=336h"`
	SharePrivateBuilds bool          `env:"SHARE_PRIVATE_BUILDS, default=false"`
}

type ScopeQuota struct {
	Workflows        int64 `env:"WORKFLOWS, default=0"`
	VCPUs            int64 `env:"VCPUS, default=0"`
	MemoryMiB        int64 `env:"MEMORY_MIB, default=0"`
	DiskMiB          int64 `env:"DISK_MIB, default=0"`
	Webhooks         int64 `env:"WEBHOOKS, default=0"`
	CIMinutesMonthly int64 `env:"CI_MINUTES_MONTHLY, default=0"`

	WorkflowVCPUs     int64 `env:"WORKFLOW_VCPUS, default=0"`
	WorkflowMemoryMiB int64 `env:"WORKFLOW_MEMORY_MIB, default=0"`
	WorkflowDiskMiB   int64 `env:"WORKFLOW_DISK_MIB, default=0"`
}

type Quota struct {
	User ScopeQuota `env:",prefix=USER_"`
	Repo ScopeQuota `env:",prefix=REPO_"`
	// one budget for nix paths and `cache:` entries together
	UserCacheStorageMiB int64 `env:"USER_CACHE_STORAGE_MIB, default=5120"`
	RepoCacheStorageMiB int64 `env:"REPO_CACHE_STORAGE_MIB, default=0"`
}

type quotaEnvironment struct {
	Quota Quota `env:",prefix=SPINDLE_QUOTA_"`
}

// governs how spindle places and runs jobs
type Role string

const (
	RoleStandalone Role = "standalone"
	RoleMill       Role = "mill"
	RoleExecutor   Role = "executor"
)

// fields are selectively active depending on the role
type Mill struct {
	URL                   string        `env:"URL"`                          // mill websocket endpoint dialled by the executor
	SharedSecret          string        `env:"SHARED_SECRET"`                // the executor's token for dialing the mill
	MaxPending            int           `env:"MAX_PENDING, default=100"`     // mill pending job queue limit
	ReconnectGrace        time.Duration `env:"RECONNECT_GRACE, default=45s"` // reconnect window before leases are failed
	CancelAckTimeout      time.Duration `env:"CANCEL_ACK_TIMEOUT, default=10s"`
	CancelTeardownTimeout time.Duration `env:"CANCEL_TEARDOWN_TIMEOUT, default=10m"`
	DrainTimeout          time.Duration `env:"DRAIN_TIMEOUT, default=20m"`
	Seats                 int           `env:"SEATS, default=4"` // executor seats advertised to the mill
	Labels                []string      `env:"LABELS"`           // executor capability labels
	ArtifactStore         string        `env:"ARTIFACT_STORE"`   // store shared by mill and its executors
	JumpListenAddr        string        `env:"JUMP_LISTEN_ADDR"`
	JumpHostKeyPath       string        `env:"JUMP_HOST_KEY_PATH"`
	DebugExecutorPort     uint32        `env:"DEBUG_EXECUTOR_PORT, default=2223"`
	MaxJumpConnections    int           `env:"MAX_JUMP_CONNECTIONS, default=128"`
}
type Tracing struct {
	Endpoint    string  `env:"ENDPOINT"`
	ServiceName string  `env:"SERVICE_NAME, default=spindle"`
	SampleRatio float64 `env:"SAMPLE_RATIO, default=1"`
	Insecure    bool    `env:"INSECURE, default=false"`
}

type Logging struct {
	Endpoint    string `env:"ENDPOINT"`
	ServiceName string `env:"SERVICE_NAME, default=spindle"`
	Insecure    bool   `env:"INSECURE, default=false"`
}

type Schedule struct {
	MinimumInterval time.Duration `env:"MINIMUM_INTERVAL, default=5m"`
	Concurrency     int           `env:"CONCURRENCY, default=4"`
}

type NamespacePipelines struct {
	Enabled         bool          `env:"ENABLED, default=false"`
	WorkflowTimeout time.Duration `env:"WORKFLOW_TIMEOUT, default=30m"`
	DefaultMachine  string        `env:"DEFAULT_MACHINE, default=linux/amd64:2x4"`
	ComputeEndpoint string        `env:"COMPUTE_ENDPOINT, default=https://us.compute.namespaceapis.com"`
	DefaultImage    string        `env:"DEFAULT_IMAGE, default=docker.io/nixos/nix:latest"`
	IAMEndpoint     string        `env:"IAM_ENDPOINT, default=https://iam.namespaceapis.com"`
}

type Config struct {
	Role               Role               `env:"SPINDLE_ROLE, default=standalone"`
	Server             Server             `env:",prefix=SPINDLE_SERVER_"`
	NixeryPipelines    NixeryPipelines    `env:",prefix=SPINDLE_NIXERY_PIPELINES_"`
	MicroVMPipelines   MicroVMPipelines   `env:",prefix=SPINDLE_MICROVM_PIPELINES_"`
	NamespacePipelines NamespacePipelines `env:",prefix=SPINDLE_NAMESPACE_PIPELINES_"`
	NixCache           NixCache           `env:",prefix=SPINDLE_NIX_CACHE_"`
	Quota              Quota              `env:",prefix=SPINDLE_QUOTA_"`
	ArtifactStores     ArtifactStores     `env:",prefix=SPINDLE_ARTIFACT_STORES_"`
	LegacyS3           LegacyS3           `env:",prefix=SPINDLE_S3_"`
	OIDC               OIDC               `env:",prefix=SPINDLE_OIDC_"`
	Mill               Mill               `env:",prefix=SPINDLE_MILL_"`
	Tracing            Tracing            `env:",prefix=SPINDLE_TRACING_"`
	Logging            Logging            `env:",prefix=SPINDLE_LOGGING_"`
	Cache              Cache              `env:",prefix=SPINDLE_CACHE_"`
	Schedule           Schedule           `env:",prefix=SPINDLE_SCHEDULE_"`
	Links              Links              `env:",prefix=SPINDLE_LINKS_"`
	Contact            Contact            `env:",prefix=SPINDLE_CONTACT_"`
}

func (n NixCache) UploadURLFor(private bool) string {
	if private && !n.SharePrivateBuilds {
		return ""
	}
	return strings.TrimSpace(n.UploadURL)
}

// executors don't know the mill's admission
func (c *Config) SharesNixUploadWithOpenAdmission() bool {
	return c.Role != RoleExecutor && c.Server.OpenAdmission() && strings.TrimSpace(c.NixCache.UploadURL) != ""
}

func (c *Config) validate() error {
	switch c.Role {
	case RoleStandalone, RoleMill:
		if c.Server.Owner == "" {
			return fmt.Errorf("SPINDLE_SERVER_OWNER is required when SPINDLE_ROLE=%s", c.Role)
		}
		if c.Mill.URL != "" {
			return fmt.Errorf("SPINDLE_MILL_URL is set but SPINDLE_ROLE=%s; only an executor dials a mill", c.Role)
		}
		if c.Server.KeyPath == "" {
			return fmt.Errorf("SPINDLE_SERVER_KEY_PATH is required when SPINDLE_ROLE=%s (the signing key behind /.well-known/did.json, spindle never generates it: openssl ecparam -name prime256v1 -genkey -noout -out spindle-key.pem)", c.Role)
		}
		if strings.TrimSpace(c.Contact.Email) == "" {
			return fmt.Errorf("SPINDLE_CONTACT_EMAIL is required when SPINDLE_ROLE=%s", c.Role)
		}
		for name, link := range map[string]string{
			"SPINDLE_LINKS_PRIVACY_POLICY":   c.Links.PrivacyPolicy,
			"SPINDLE_LINKS_TERMS_OF_SERVICE": c.Links.TermsOfService,
		} {
			if u, err := url.Parse(link); link != "" && (err != nil || !u.IsAbs()) {
				return fmt.Errorf("%s %q isn't an absolute url", name, link)
			}
		}
	case RoleExecutor:
		if c.Mill.URL == "" {
			return fmt.Errorf("SPINDLE_ROLE=executor requires SPINDLE_MILL_URL (the mill to dial)")
		}
		if c.Mill.SharedSecret == "" {
			return fmt.Errorf("SPINDLE_ROLE=executor requires SPINDLE_MILL_SHARED_SECRET (its executor token)")
		}
	default:
		return fmt.Errorf("unknown SPINDLE_ROLE %q (want standalone, mill, or executor)", c.Role)
	}
	if c.Server.LogsAddr != "" && !isHostPort(c.Server.LogsAddr) {
		return fmt.Errorf("SPINDLE_SERVER_LOGS_ADDR %q isn't host:port", c.Server.LogsAddr)
	}
	if c.NamespacePipelines.Enabled {
		if c.Role == RoleExecutor {
			return fmt.Errorf("SPINDLE_NAMESPACE_PIPELINES_ENABLED is for a standalone spindle or a mill, which mint the id tokens it runs on")
		}
		if c.OIDC.Issuer == "" {
			return fmt.Errorf("SPINDLE_NAMESPACE_PIPELINES_ENABLED needs SPINDLE_OIDC_ISSUER and SPINDLE_OIDC_KEY_PATH: namespace trusts the issuer, not this spindle")
		}
		if timeout := c.NamespacePipelines.WorkflowTimeout; timeout <= 0 || timeout > models.MaxWorkflowTimeBudget {
			return fmt.Errorf("SPINDLE_NAMESPACE_PIPELINES_WORKFLOW_TIMEOUT %s isn't a duration above zero and at most %s", timeout, models.MaxWorkflowTimeBudget)
		}
	}
	switch c.Server.Admission {
	case AdmissionClosed, AdmissionOpen:
	default:
		return fmt.Errorf("unknown SPINDLE_SERVER_ADMISSION %q (want closed or open)", c.Server.Admission)
	}
	admins := c.Server.Admins[:0]
	for _, admin := range c.Server.Admins {
		admin = strings.TrimSpace(admin)
		if admin == "" {
			continue
		}
		if _, err := syntax.ParseDID(admin); err != nil {
			return fmt.Errorf("SPINDLE_SERVER_ADMINS has %q, which isn't a did: %w", admin, err)
		}
		admins = append(admins, admin)
	}
	c.Server.Admins = admins
	if c.Mill.DrainTimeout <= 0 {
		return fmt.Errorf("SPINDLE_MILL_DRAIN_TIMEOUT must be greater than zero")
	}
	if c.OIDC.Issuer != "" || c.OIDC.KeyPath != "" || c.OIDC.KeyID != "" {
		if c.OIDC.Issuer == "" || c.OIDC.KeyPath == "" {
			return fmt.Errorf("SPINDLE_OIDC_ISSUER and SPINDLE_OIDC_KEY_PATH must be set together")
		}
	}
	if c.Schedule.MinimumInterval < time.Minute || c.Schedule.MinimumInterval%time.Minute != 0 {
		return fmt.Errorf("SPINDLE_SCHEDULE_MINIMUM_INTERVAL must be a positive whole number of minutes")
	}
	if c.Server.PriorityRepoJobWorkers < 0 {
		return fmt.Errorf("SPINDLE_SERVER_PRIORITY_REPO_JOB_WORKERS must not be negative")
	}
	if c.Server.RepoJobWorkers < 1 {
		return fmt.Errorf("SPINDLE_SERVER_REPO_JOB_WORKERS must be greater than zero")
	}
	if c.Server.PriorityNotifySlots < 0 {
		return fmt.Errorf("SPINDLE_SERVER_PRIORITY_NOTIFY_SLOTS must not be negative")
	}
	if c.Server.NotifySlots < 1 {
		return fmt.Errorf("SPINDLE_SERVER_NOTIFY_SLOTS must be greater than zero")
	}
	if c.Schedule.Concurrency < 1 {
		return fmt.Errorf("SPINDLE_SCHEDULE_CONCURRENCY must be greater than zero")
	}
	if c.NixCache.MaxStagedMiB <= 0 || c.NixCache.MaxStagedMiB > math.MaxInt64>>20 {
		return fmt.Errorf("SPINDLE_NIX_CACHE_MAX_STAGED_MIB must be greater than zero and fit in bytes")
	}
	if c.Role != RoleExecutor && (c.NixCache.AtticURL == "") != (c.NixCache.AtticKeyPath == "") {
		return fmt.Errorf("SPINDLE_NIX_CACHE_ATTIC_URL and SPINDLE_NIX_CACHE_ATTIC_KEY_PATH must be set together")
	}
	if c.NixCache.AtticURL != "" && c.NixCache.UploadURL != "" {
		return fmt.Errorf("SPINDLE_NIX_CACHE_ATTIC_URL and SPINDLE_NIX_CACHE_UPLOAD_URL can't both be set, a spindle has one nix cache backend")
	}
	if c.NixCache.RunUploadMiB < 0 || c.NixCache.RunUploadMiB > math.MaxInt64>>20 {
		return fmt.Errorf("SPINDLE_NIX_CACHE_RUN_UPLOAD_MIB must not be negative and must fit in bytes")
	}
	if c.Cache.MaxBytes < 0 {
		return fmt.Errorf("SPINDLE_CACHE_MAX_BYTES cannot be negative, got %d", c.Cache.MaxBytes)
	}
	if c.NixCache.MaxMiB < 0 || c.NixCache.MaxMiB > math.MaxInt64>>20 {
		return fmt.Errorf("SPINDLE_NIX_CACHE_MAX_MIB must not be negative and must fit in bytes")
	}
	if c.NixCache.Retention < 0 {
		return fmt.Errorf("SPINDLE_NIX_CACHE_RETENTION must not be negative")
	}
	if c.NixCache.MaxStagedObjects <= 0 {
		return fmt.Errorf("SPINDLE_NIX_CACHE_MAX_STAGED_OBJECTS must be greater than zero")
	}
	if c.Mill.JumpListenAddr != "" {
		if c.Role != RoleMill {
			return fmt.Errorf("SPINDLE_MILL_JUMP_LISTEN_ADDR requires SPINDLE_ROLE=mill")
		}
		if c.Mill.JumpHostKeyPath == "" {
			return fmt.Errorf("SPINDLE_MILL_JUMP_LISTEN_ADDR requires SPINDLE_MILL_JUMP_HOST_KEY_PATH")
		}
		if c.Mill.MaxJumpConnections <= 0 {
			return fmt.Errorf("SPINDLE_MILL_MAX_JUMP_CONNECTIONS must be greater than zero")
		}
	}
	if math.IsNaN(c.Tracing.SampleRatio) || c.Tracing.SampleRatio < 0 || c.Tracing.SampleRatio > 1 {
		return fmt.Errorf("SPINDLE_TRACING_SAMPLE_RATIO must be between 0 and 1 inclusive, got %f", c.Tracing.SampleRatio)
	}
	if c.Tracing.Endpoint != "" && c.Tracing.ServiceName == "" {
		return fmt.Errorf("SPINDLE_TRACING_SERVICE_NAME must not be empty when tracing is enabled")
	}
	if c.Logging.Endpoint != "" && c.Logging.ServiceName == "" {
		return fmt.Errorf("SPINDLE_LOGGING_SERVICE_NAME must not be empty when logging is enabled")
	}
	_, err := c.ToDefaults()
	return err
}

func isHostPort(addr string) bool {
	host, port, err := net.SplitHostPort(addr)
	n, perr := strconv.ParseUint(port, 10, 16)
	return err == nil && perr == nil && host != "" && n > 0
}

func (s ScopeQuota) resources(scope string, cacheStorageMiB int64) (quota.Resources, error) {
	res := quota.Resources{
		quota.ResourceWorkflows:         s.Workflows,
		quota.ResourceVCPUs:             s.VCPUs,
		quota.ResourceMemoryMiB:         s.MemoryMiB,
		quota.ResourceDiskMiB:           s.DiskMiB,
		quota.ResourceWebhooks:          s.Webhooks,
		quota.ResourceCIMinutesMonthly:  s.CIMinutesMonthly,
		quota.ResourceWorkflowVCPUs:     s.WorkflowVCPUs,
		quota.ResourceWorkflowMemoryMiB: s.WorkflowMemoryMiB,
		quota.ResourceWorkflowDiskMiB:   s.WorkflowDiskMiB,
	}
	for _, resource := range slices.Sorted(maps.Keys(res)) {
		if res[resource] < 0 {
			return nil, fmt.Errorf("%s %s limit cannot be negative, got %d", scope, resource, res[resource])
		}
	}
	switch {
	case cacheStorageMiB < 0:
		return nil, fmt.Errorf("%s cache storage limit cannot be negative, got %d", scope, cacheStorageMiB)
	case cacheStorageMiB > math.MaxInt64>>20:
		return nil, fmt.Errorf("%s cache storage limit %d MiB would overflow bytes", scope, cacheStorageMiB)
	}
	res[quota.ResourceCacheStorageBytes] = cacheStorageMiB << 20
	return res, nil
}

func (c *Config) ToDefaults() (quota.Defaults, error) {
	user, err := c.Quota.User.resources("user", c.Quota.UserCacheStorageMiB)
	if err != nil {
		return nil, err
	}
	repo, err := c.Quota.Repo.resources("repo", c.Quota.RepoCacheStorageMiB)
	if err != nil {
		return nil, err
	}
	return quota.Defaults{quota.ScopeUser: user, quota.ScopeRepo: repo}, nil
}

func LoadQuotaDefaults(ctx context.Context) (quota.Defaults, error) {
	var env quotaEnvironment
	if err := envconfig.Process(ctx, &env); err != nil {
		return nil, err
	}
	cfg := Config{Quota: env.Quota}
	return cfg.ToDefaults()
}

func Load(ctx context.Context) (*Config, error) {
	var cfg Config
	err := envconfig.Process(ctx, &cfg)
	if err != nil {
		return nil, err
	}
	if err := cfg.validate(); err != nil {
		return nil, err
	}
	if err := unknownEnv(os.Environ(), "SPINDLE_NAMESPACE_PIPELINES_", NamespacePipelines{}); err != nil {
		return nil, err
	}

	return &cfg, nil
}

func unknownEnv(environ []string, prefix string, settings any) error {
	known := map[string]bool{}
	t := reflect.TypeOf(settings)
	for i := range t.NumField() {
		name, _, _ := strings.Cut(t.Field(i).Tag.Get("env"), ",")
		known[prefix+name] = true
	}
	var unknown []string
	for _, kv := range environ {
		name, _, _ := strings.Cut(kv, "=")
		if strings.HasPrefix(name, prefix) && !known[name] {
			unknown = append(unknown, name)
		}
	}
	if len(unknown) == 0 {
		return nil
	}
	slices.Sort(unknown)
	return fmt.Errorf("%s isn't a setting this spindle has, it takes %s", strings.Join(unknown, ", "), strings.Join(slices.Sorted(maps.Keys(known)), ", "))
}
