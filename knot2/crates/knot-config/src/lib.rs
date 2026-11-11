use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use confique::Config;
use knot_runtime::HttpLimits;
use knot_types::{
    AccountDid, AdmissionPolicy, AppviewEndpoint, BranchName, ContributionPolicy, Indexer,
    IndexerError, Indexers, KnotHostname, KnotServiceUrl, Nsid, ObjectFormat, ServiceDid,
    TrustedProxies, comma_separated,
};
use serde::Deserialize;
use url::Url;

#[derive(Debug, Config)]
pub struct KnotConfig {
    #[config(nested)]
    pub server: ServerConfig,
    #[config(nested)]
    pub tls: TlsConfig,
    #[config(nested)]
    pub acl: AclConfig,
    #[config(nested)]
    pub repo: RepoConfig,
    #[config(nested)]
    pub git: GitConfig,
    #[config(nested)]
    pub secrets: SecretsConfig,
    #[config(nested)]
    pub http: HttpConfig,
    #[config(nested)]
    pub atproto: AtprotoConfig,
    #[config(nested)]
    pub xrpc: XrpcConfig,
    #[config(nested)]
    pub maintenance: MaintenanceConfig,
    #[config(nested)]
    pub pack_cache: PackCacheConfig,
    #[config(nested)]
    pub pack: PackConfig,
    #[config(nested)]
    pub lfs: LfsConfig,
    #[config(nested)]
    pub social: SocialConfig,
    #[config(nested)]
    pub keyfill: KeyfillConfig,
    #[config(nested)]
    pub leases: LeasesConfig,
    #[config(nested)]
    pub migrate: MigrateConfig,
    #[config(nested)]
    pub resources: ResourcesConfig,
    #[config(nested)]
    pub homepage: HomepageConfig,
    #[config(nested)]
    pub links: LinksConfig,
    #[config(nested)]
    pub contact: ContactConfig,
    #[config(nested)]
    pub sync: SyncConfig,

    #[config(nested)]
    pub messages: knot_messages::MessagesConfig,
}

#[derive(Debug, Config)]
pub struct AclConfig {
    #[config(env = "KNOT_ADMISSION", default = "closed")]
    pub admission: AdmissionPolicy,

    #[config(env = "KNOT_LEGACY_ADMIN_SECRET_ENV")]
    pub legacy_admin_secret_env: Option<String>,
}

#[derive(Debug, Config)]
pub struct TlsConfig {
    #[config(env = "KNOT_TLS_CERT_PATH")]
    pub cert_path: Option<PathBuf>,

    #[config(env = "KNOT_TLS_KEY_PATH")]
    pub key_path: Option<PathBuf>,

    #[config(env = "KNOT_TLS_HTTP3", default = true)]
    pub http3: bool,

    #[config(env = "KNOT_TLS_ACME_ENABLED", default = false)]
    pub acme_enabled: bool,

    #[config(env = "KNOT_TLS_ACME_CACHE_DIR")]
    pub acme_cache_dir: Option<PathBuf>,

    #[config(env = "KNOT_TLS_ACME_CONTACT")]
    pub acme_contact: Option<String>,

    #[config(env = "KNOT_TLS_ACME_STAGING", default = false)]
    pub acme_staging: bool,

    #[config(env = "KNOT_TLS_MTLS_ENABLED", default = false)]
    pub mtls_enabled: bool,

    #[config(env = "KNOT_TLS_MTLS_CLIENT_CA_PATH")]
    pub mtls_client_ca_path: Option<PathBuf>,

    #[config(env = "KNOT_TLS_MTLS_ADMIN_SPKI_PIN")]
    pub mtls_admin_spki_pin: Option<String>,
}

#[derive(Debug, Config)]
pub struct ServerConfig {
    #[config(env = "KNOT_HOSTNAME")]
    pub hostname: KnotHostname,

    #[config(env = "KNOT_ADMINS", parse_env = parse_admins)]
    pub admins: Vec<AccountDid>,

    #[config(env = "KNOT_LISTEN_ADDR", default = "[::]:5555")]
    pub listen_addr: SocketAddr,

    #[config(env = "KNOT_LISTEN_HEADER_TIMEOUT_MS", default = 10_000)]
    pub listen_header_timeout_ms: u64,

    #[config(env = "KNOT_LISTEN_IDLE_TIMEOUT_MS", default = 60_000)]
    pub listen_idle_timeout_ms: u64,

    #[config(env = "KNOT_LISTEN_MAX_CONNECTIONS", default = 1_024)]
    pub listen_max_connections: u32,

    #[config(env = "KNOT_LISTEN_RATE_LIMIT_PER_SECOND", default = 50)]
    pub listen_rate_limit_per_second: u32,

    #[config(env = "KNOT_LISTEN_RATE_LIMIT_BURST", default = 200)]
    pub listen_rate_limit_burst: u32,

    #[config(env = "KNOT_LISTEN_MAX_INFLIGHT_REQUESTS", default = 1_024)]
    pub listen_max_inflight_requests: u32,

    #[config(env = "KNOT_LISTEN_REQUEST_TIMEOUT_MS", default = 60_000)]
    pub listen_request_timeout_ms: u64,

    #[config(env = "KNOT_LISTEN_BODY_TIMEOUT_MS", default = 30_000)]
    pub listen_body_timeout_ms: u64,

    #[config(env = "KNOT_LISTEN_WRITE_REQUEST_TIMEOUT_MS", default = 1_800_000)]
    pub listen_write_request_timeout_ms: u64,

    #[config(env = "KNOT_INTERNAL_LISTEN_ADDR", default = "[::1]:5444")]
    pub internal_listen_addr: SocketAddr,

    #[config(env = "KNOT_SSH_LISTEN_ADDR", default = "[::]:2222")]
    pub ssh_listen_addr: SocketAddr,

    #[config(env = "KNOT_SSH_HOST_KEY_FILE")]
    pub ssh_host_key_file: PathBuf,

    #[config(env = "KNOT_SSH_MAX_PACK_BYTES", default = 8_589_934_592u64)]
    pub ssh_max_pack_bytes: u64,

    /// Maximum number of SSH git operations that one client address can run at the same time.
    #[config(env = "KNOT_SSH_MAX_INFLIGHT_PER_PEER", default = 4)]
    pub ssh_max_inflight_per_peer: u32,

    /// Addresses allowed to prefix an ssh connection with a PROXY protocol v1 header,
    /// each a bare IP without a port or a CIDR block,
    /// for ex the address of a TCP proxy such as nginx `stream` with `proxy_protocol on`.
    /// The knot will rate-limit the connection by the source address in the header.
    /// The knot never reads the header from any other address.
    #[config(
        env = "KNOT_SSH_PROXY_PROTOCOL_FROM",
        parse_env = comma_separated,
        default = []
    )]
    pub ssh_proxy_protocol_from: Vec<String>,

    #[config(env = "KNOT_APPVIEW_ENDPOINT", default = "https://tangled.org")]
    pub appview_endpoint: AppviewEndpoint,
}

#[derive(Debug, Config)]
pub struct RepoConfig {
    #[config(env = "KNOT_SCAN_PATH")]
    pub scan_path: PathBuf,

    #[config(env = "KNOT_DEFAULT_BRANCH", default = "main")]
    pub default_branch: BranchName,

    #[config(env = "KNOT_CONTRIBUTION_POLICY", default = "anyone")]
    pub contribution_policy: ContributionPolicy,

    #[config(env = "KNOT_REPO_WRITE_BURST", default = 30)]
    pub write_burst: u32,
    #[config(env = "KNOT_REPO_WRITE_REFILL_MS", default = 500)]
    pub write_refill_ms: u64,
}

#[derive(Debug, Config)]
pub struct SyncConfig {
    /// The indexer list every new private repo starts with, each a `did`, the
    /// read methods it may call, and an optional `ttl` in seconds, for example
    /// `{ did = "did:web:bobbin.example", lxm = ["com.atproto.sync.getRepo"], ttl = 604800 }`.
    /// The repo's owner edits the list after that, and every indexer on a repo's
    /// list hears its notices. The env var takes the same list as JSON.
    #[config(env = "KNOT_SYNC_INDEXERS", parse_env = parse_indexers, default = [])]
    pub indexers: Vec<IndexerConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IndexerConfig {
    pub did: ServiceDid,
    pub lxm: Vec<Nsid>,
    #[serde(default)]
    pub ttl: Option<u64>,
}

#[derive(Debug, Config)]
pub struct HomepageConfig {
    #[config(env = "KNOT_HOMEPAGE_ENABLED", default = true)]
    pub enabled: bool,

    #[config(env = "KNOT_HOMEPAGE_PATH")]
    pub path: Option<PathBuf>,
}

/// Policy documents `org.tangled.knot.describeKnot` points to.
#[derive(Debug, Config)]
pub struct LinksConfig {
    #[config(env = "KNOT_LINKS_PRIVACY_POLICY")]
    pub privacy_policy: Option<Url>,

    #[config(env = "KNOT_LINKS_TERMS_OF_SERVICE")]
    pub terms_of_service: Option<Url>,
}

/// How to reach the knot operator, served by `org.tangled.knot.describeKnot`.
#[derive(Debug, Config)]
pub struct ContactConfig {
    #[config(env = "KNOT_CONTACT_EMAIL")]
    pub email: String,
}

#[derive(Debug)]
pub enum HomepageSource {
    Disabled,
    Default,
    File(PathBuf),
}

impl HomepageConfig {
    pub fn source(&self) -> HomepageSource {
        match (self.enabled, self.path.as_ref()) {
            (false, _) => HomepageSource::Disabled,
            (true, None) => HomepageSource::Default,
            (true, Some(path)) => HomepageSource::File(path.clone()),
        }
    }
}

#[derive(Debug, Config)]
pub struct GitConfig {
    #[config(env = "KNOT_GIT_OBJECT_FORMAT", default = "sha256")]
    pub object_format: ObjectFormat,
}

#[derive(Debug, Config)]
pub struct SecretsConfig {
    #[config(env = "KNOT_SEALED_KEY_FILE")]
    pub sealed_key_file: PathBuf,

    #[config(env = "KNOT_MASTER_KEY_ENV")]
    pub master_key_env: String,
}

#[derive(Debug, Config)]
pub struct HttpConfig {
    #[config(env = "KNOT_HTTP_CONNECT_TIMEOUT_MS", default = 5_000)]
    pub connect_timeout_ms: u64,

    #[config(env = "KNOT_HTTP_READ_TIMEOUT_MS", default = 30_000)]
    pub read_timeout_ms: u64,

    #[config(env = "KNOT_HTTP_REQUEST_TIMEOUT_MS", default = 60_000)]
    pub request_timeout_ms: u64,

    #[config(env = "KNOT_HTTP_MAX_RESPONSE_BYTES", default = 16_777_216)]
    pub max_response_bytes: u64,

    #[config(env = "KNOT_HTTP_BLOCK_PRIVATE_ADDRESSES", default = true)]
    pub block_private_addresses: bool,
}

#[derive(Debug, Config)]
pub struct AtprotoConfig {
    #[config(env = "KNOT_PLC_DIRECTORY")]
    pub plc_directory: Url,
    /// How many PLC documents the reconciler sweep checks against the directory concurrently.
    #[config(env = "KNOT_PLC_SWEEP_WIDTH", default = 1)]
    pub plc_sweep_width: u32,
    /// Read atproto records through slingshot.
    /// When disabled, the knot reads them from each account's PDS directly.
    #[config(env = "KNOT_SLINGSHOT_ENABLED", default = true)]
    pub slingshot_enabled: bool,
    #[config(
        env = "KNOT_SLINGSHOT_ENDPOINT",
        default = "https://index.tangled.network"
    )]
    pub slingshot_endpoint: Url,

    /// An archive of the per-repo signing keys,
    /// that gotta get squished into the canonical key store here
    /// at knot start time.
    /// If unset, the knot will attempt just `repo-signing-keys.json`
    /// next to `secrets.sealed_key_file` if that file exists too.
    #[config(env = "KNOT_REPO_SIGNING_KEYS")]
    pub repo_signing_keys: Option<std::path::PathBuf>,

    /// Relays that get a com.atproto.sync.requestCrawl for this knot on startup.
    #[config(env = "KNOT_CRAWLERS", parse_env = comma_separated, default = [
        "https://index.tangled.network",
        "https://relay.fire.hose.cam",
        "https://relay3.fr.hose.cam",
        "https://bsky.network",
        "https://northamerica.firehose.network",
        "https://europe.firehose.network",
        "https://asia.firehose.network",
        "https://atproto.africa",
        "https://relay.upcloud.world",
    ])]
    pub crawlers: Vec<String>,
}

#[derive(Debug, Config)]
pub struct XrpcConfig {
    /// Default XRPC request body limit in bytes. `createRecord` and `putRecord`
    /// use at least the record byte limit plus room for the JSON envelope.
    #[config(env = "KNOT_XRPC_MAX_BODY_BYTES", default = 65_536)]
    pub max_body_bytes: u64,

    #[config(env = "KNOT_XRPC_MAX_RESPONSE_BYTES", default = 10_485_760)]
    pub max_response_bytes: u64,

    /// Upper bound on bytes that a single archive spools,
    /// across all our surfaces: the org.tangled.git.getArchive query,
    /// `git archive --remote` over SSH,
    /// and the smart HTTP archive route.
    /// The knot will refuse writing smth that would blast an archive past this bound.
    #[config(env = "KNOT_XRPC_MAX_ARCHIVE_BYTES", default = 1_073_741_824)]
    pub max_archive_bytes: u64,

    #[config(env = "KNOT_XRPC_TREE_LAST_COMMIT_BUDGET_MS", default = 300)]
    pub tree_last_commit_budget_ms: u64,

    #[config(env = "KNOT_XRPC_BLOB_LAST_COMMIT_BUDGET_MS", default = 2_000)]
    pub blob_last_commit_budget_ms: u64,

    #[config(env = "KNOT_XRPC_LANGUAGES_BUDGET_MS", default = 1_000)]
    pub languages_budget_ms: u64,

    /// Body limit for the seedRepo procedure, whose record batches routinely
    /// exceed the general XRPC body limit.
    #[config(env = "KNOT_XRPC_MAX_PATCH_BYTES", default = 16_777_216)]
    pub max_patch_bytes: u64,

    /// Limit on the total decompressed size of a patch the merge procedures parse,
    /// bounding binary-delta inflation and hunk expansion apart from the
    /// compressed body limit above.
    #[config(env = "KNOT_XRPC_MAX_PATCH_DECOMPRESSED_BYTES", default = 134_217_728)]
    pub max_patch_decompressed_bytes: u64,

    #[config(env = "KNOT_XRPC_PREAUTH_BURST", default = 20)]
    pub preauth_burst: u32,

    #[config(env = "KNOT_XRPC_PREAUTH_REFILL_MS", default = 100)]
    pub preauth_refill_ms: u64,

    #[config(env = "KNOT_XRPC_PER_PEER_INFLIGHT", default = 8)]
    pub per_peer_inflight: u32,

    #[config(env = "KNOT_XRPC_GLOBAL_INFLIGHT", default = 64)]
    pub global_inflight: u32,

    #[config(env = "KNOT_XRPC_MAX_PENDING_RESERVATIONS", default = 256)]
    pub max_pending_reservations: u32,

    /// Per-account limit on reserved repository keys awaiting creation, so one
    /// account cannot consume the whole pending-reservation budget.
    #[config(env = "KNOT_XRPC_PER_ACTOR_RESERVATIONS", default = 32)]
    pub per_actor_reservations: u32,

    /// How long a reserved repository key is held before it lapses and its
    /// sealed key is reclaimed, in seconds.
    #[config(env = "KNOT_XRPC_RESERVATION_TTL_SECS", default = 3600)]
    pub reservation_ttl_secs: u64,

    #[config(env = "KNOT_XRPC_FORK_MAX_PACK_BYTES", default = 1_073_741_824)]
    pub fork_max_pack_bytes: u64,

    #[config(env = "KNOT_XRPC_IMPORT_MAX_PACK_BYTES", default = 268_435_456)]
    pub import_max_pack_bytes: u64,

    #[config(env = "KNOT_XRPC_FORK_FETCH_TIMEOUT_MS", default = 600_000)]
    pub fork_fetch_timeout_ms: u64,

    /// When the knot runs behind a trusted reverse proxy that terminates TLS,
    /// set this to the header the proxy appends the client address to,
    /// for example x-forwarded-for.
    /// The knot will read the chain right -> left
    /// and take the first entry that `trusted_proxies` doesn't cover.
    /// Leave unset when the knot is directly exposed so the socket peer address is used.
    /// Only set this when a trusted proxy overwrites or appends the header,
    /// since a client can forge it otherwise.
    #[config(env = "KNOT_XRPC_TRUSTED_PROXY_HEADER")]
    pub trusted_proxy_header: Option<String>,

    /// Addresses whose `trusted_proxy_header` the knot honors,
    /// each a bare IP without a port or a CIDR block such as 173.245.48.0/20,
    /// for ex the loopback address of a reverse proxy on the same host.
    /// The knot will rate-limit a request from any other address
    /// by its own socket address and ignore the header.
    /// These same addresses are hops the knot will iterate over when it reads
    /// the header, so list every proxy you control in the path.
    /// A proxy that the knot doesn't know about becomes the entry it keys on,
    /// and everyone that proxy serves will then share one rate-limit bucket.
    /// The knot will read the last 32 entries of the chain, at most.
    /// When the list covers all 32, the knot
    /// will rate-limit by the address the request connected from.
    /// Leave empty to honor the header from every peer and take its rightmost
    /// entry, which is safe *only* while every route to this knot passes
    /// through the proxy.
    #[config(
        env = "KNOT_XRPC_TRUSTED_PROXIES",
        parse_env = comma_separated,
        default = []
    )]
    pub trusted_proxies: Vec<String>,

    #[config(env = "KNOT_XRPC_EVENTS_REPLAY_BUFFER", default = 4096)]
    pub events_replay_buffer: u32,

    #[config(env = "KNOT_XRPC_EVENTS_REPLAY_BYTES", default = 67_108_864)]
    pub events_replay_bytes: u64,

    #[config(env = "KNOT_XRPC_EVENTS_MAX_SUBSCRIBERS", default = 256)]
    pub events_max_subscribers: u32,

    #[config(env = "KNOT_XRPC_EVENTS_MAX_PER_PEER", default = 8)]
    pub events_max_per_peer: u32,

    /// Push events the knot has in flight to one spindle at once.
    /// Each waits on the spindle syncing the push, and the default matches
    /// the spindle's default notify slots.
    #[config(env = "KNOT_XRPC_OUTBOX_MAX_IN_FLIGHT_PER_SPINDLE", default = 64)]
    pub outbox_max_in_flight_per_spindle: u32,
}

#[derive(Debug, Config)]
pub struct MaintenanceConfig {
    #[config(env = "KNOT_MAINTENANCE_ENABLED", default = true)]
    pub enabled: bool,

    #[config(env = "KNOT_MAINTENANCE_COMMIT_GRAPH", default = true)]
    pub commit_graph: bool,

    #[config(env = "KNOT_MAINTENANCE_MULTI_PACK_INDEX", default = true)]
    pub multi_pack_index: bool,

    #[config(env = "KNOT_MAINTENANCE_BITMAP", default = true)]
    pub bitmap: bool,

    #[config(env = "KNOT_MAINTENANCE_INTERVAL_SECS", default = 21_600)]
    pub interval_secs: u64,

    #[config(env = "KNOT_MAINTENANCE_REPACK_MAX_OBJECTS", default = 16_000_000)]
    pub repack_max_objects: u64,

    #[config(env = "KNOT_MAINTENANCE_REPACK_GEOMETRIC_FACTOR", default = 2)]
    pub repack_geometric_factor: u64,

    #[config(env = "KNOT_MAINTENANCE_REPACK_LOOSE_THRESHOLD", default = 6700)]
    pub repack_loose_threshold: u64,

    #[config(env = "KNOT_MAINTENANCE_PRUNE_GRACE_SECS", default = 1_209_600)]
    pub prune_grace_secs: u64,

    #[config(env = "KNOT_MAINTENANCE_FULL_REPACK_INTERVAL_SECS", default = 432_000)]
    pub full_repack_interval_secs: u64,

    #[config(env = "KNOT_MAINTENANCE_REFLOG_EXPIRE_SECS", default = 7_776_000)]
    pub reflog_expire_secs: u64,

    #[config(env = "KNOT_MAINTENANCE_LARGE_PUSH_BYTES", default = 52_428_800)]
    pub large_push_bytes: u64,
}

#[derive(Debug, Config)]
pub struct PackCacheConfig {
    #[config(env = "KNOT_PACK_CACHE_ENABLED", default = true)]
    pub enabled: bool,

    #[config(env = "KNOT_PACK_CACHE_TTL_SECS", default = 60)]
    pub ttl_secs: u64,

    #[config(env = "KNOT_PACK_CACHE_MAX_ENTRY_BYTES", default = 67_108_864)]
    pub max_entry_bytes: u64,

    #[config(env = "KNOT_PACK_CACHE_MAX_TOTAL_BYTES", default = 2_147_483_648u64)]
    pub max_total_bytes: u64,
}

#[derive(Debug, Config)]
pub struct PackConfig {
    #[config(env = "KNOT_PACK_MAX_OBJECTS", default = 16_000_000)]
    pub max_objects: u32,

    #[config(env = "KNOT_PACK_MAX_TOTAL_BYTES", default = 68_719_476_736u64)]
    pub max_total_bytes: u64,

    #[config(env = "KNOT_PACK_SELECTION_MAX_OBJECTS", default = 16_000_000)]
    pub selection_max_objects: u32,

    #[config(env = "KNOT_PACK_SELECTION_TIME_BUDGET_SECS", default = 600)]
    pub selection_time_budget_secs: u64,
}

#[derive(Debug, Config)]
pub struct LfsConfig {
    #[config(env = "KNOT_LFS_STORE_PATH")]
    pub store_path: PathBuf,

    #[config(env = "KNOT_LFS_MAX_OBJECT_BYTES", default = 5_368_709_120u64)]
    pub max_object_bytes: u64,

    #[config(env = "KNOT_LFS_FREE_SPACE_FLOOR_BYTES", default = 1_073_741_824u64)]
    pub free_space_floor_bytes: u64,

    #[config(env = "KNOT_LFS_GC_GRACE_SECS", default = 1_209_600)]
    pub gc_grace_secs: u64,

    #[config(env = "KNOT_LFS_GC_INTERVAL_SECS", default = 21_600)]
    pub gc_interval_secs: u64,

    #[config(env = "KNOT_LFS_MAX_SSH_TRANSFERS", default = 16)]
    pub max_ssh_transfers: u32,

    #[config(env = "KNOT_LFS_MAX_HTTP_DOWNLOADS", default = 64)]
    pub max_http_downloads: u32,
}

#[derive(Debug, Config)]
pub struct SocialConfig {
    /// Byte budget over the live record versions of one repository, summed from every atproto collection in the projection.
    /// An edit swaps the old version's bytes for the new one's, and a delete frees the record's bytes back out of the budget.
    /// A write past the budget 429s.
    #[config(env = "KNOT_SOCIAL_REPO_BUDGET_BYTES", default = 1_073_741_824u64)]
    pub repo_budget_bytes: u64,
    /// The "Foster Knot" from whom this knot will pull "shadowed" records from during a one-time upgrade, at boot time.
    /// Defaults to the "Tangled production foster knot",
    /// so there's not much use of it outside this one-time upgrade required
    /// on 2026-10-28.
    /// We are sorry for designing our distributed system
    /// in such a way that warrants what Lewis would call
    /// "phoning home" but the alternative is that each knot pings
    /// the entire atproto dataset, trying to hunt down the social records
    /// that it will be taking on as COBs starting 2026-10-28.
    /// We have this "Foster Knot" that has not only done this for you
    /// already, but also shadow-serves these social records on your knot's
    /// behalf until you upgrade, so there's no perceived incompatibility-time
    /// for reading on https://tangled.org .
    /// If you're uncomfortable with this enough that you want to unset this,
    /// please ping all of atproto to hunt down those social records
    /// regarding the git repos on this knot, and add them here.
    /// If this knot is being spun up for the first time and the current
    /// day is *after* 2026-10-28, please disregard. This
    /// setting will be gutted once all knots are upgraded.
    #[config(
        env = "KNOT_SOCIAL_FOSTER_URL",
        default = "https://knot2.mock.tangled.org"
    )]
    pub foster_url: String,
    /// How many handovers that the upgrade of a knot2 at boot-time from a foster knot pull will run concurrently.
    #[config(env = "KNOT_SOCIAL_FOSTER_BOOT_WIDTH", default = 4)]
    pub foster_boot_width: u32,

    /// The following are for the "foster knot", you don't need to touch.
    #[config(env = "KNOT_SOCIAL_FOSTER_ACK_SKIP_KNOT_SERVICE", default = false)]
    pub foster_ack_skip_knot_service: bool,
    #[config(env = "KNOT_SOCIAL_FOSTER_ACK_SKIP_ORIGIN_CHECKS", default = false)]
    pub foster_ack_skip_origin_checks: bool,
    #[config(env = "KNOT_SOCIAL_FOSTER_LIAR_HYDRANT_URL", default = "")]
    pub foster_liar_hydrant_url: String,
    /// This knot is a foster knot: it serves read-only. Every XRPC write and every push is refused.
    #[config(env = "KNOT_SOCIAL_FOSTER", default = false)]
    pub foster: bool,
}

#[derive(Debug, Config)]
pub struct MigrateConfig {
    /// How many repos the startup migration converts concurrently.
    #[config(env = "KNOT_MIGRATE_WIDTH", default = 4)]
    pub width: u32,
}

#[derive(Debug, Config)]
pub struct KeyfillConfig {
    #[config(env = "KNOT_KEYFILL_KEY_BUDGET_MIB", default = 64)]
    pub key_budget_mib: u32,

    #[config(env = "KNOT_KEYFILL_TTL_SECS", default = 3_600)]
    pub ttl_secs: u64,

    #[config(env = "KNOT_KEYFILL_REPRIEVE_RETRY_SECS", default = 300)]
    pub reprieve_retry_secs: u64,

    #[config(env = "KNOT_KEYFILL_REPRIEVE_BUDGET_SECS", default = 21_600)]
    pub reprieve_budget_secs: u64,
}

#[derive(Debug, Config)]
pub struct LeasesConfig {
    #[config(env = "KNOT_LEASES_TTL_DAYS", default = 3)]
    pub ttl_days: u32,

    #[config(env = "KNOT_LEASES_MIN_DAYS", default = 1)]
    pub min_days: u32,

    #[config(env = "KNOT_LEASES_MAX_DAYS", default = 30)]
    pub max_days: u32,
}

#[derive(Debug, Config)]
pub struct ResourcesConfig {
    #[config(env = "KNOT_MAX_THREADS", default = 0)]
    pub max_threads: u32,

    #[config(env = "KNOT_MAX_MEMORY_BYTES", default = 0)]
    pub max_memory_bytes: u64,
}

fn parse_admins(raw: &str) -> Result<Vec<AccountDid>, knot_types::ParseError> {
    raw.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(AccountDid::new)
        .collect()
}

fn parse_indexers(raw: &str) -> Result<Vec<IndexerConfig>, serde_json::Error> {
    serde_json::from_str(raw)
}

impl KnotConfig {
    pub fn indexers(&self) -> Result<Indexers, IndexerError> {
        self.sync
            .indexers
            .iter()
            .map(|indexer| {
                Indexer::new(indexer.did.clone(), indexer.lxm.clone())
                    .map(|entry| entry.with_ttl(indexer.ttl.map(Duration::from_secs)))
            })
            .collect::<Result<_, _>>()
            .and_then(Indexers::new)
    }

    pub fn tls_enabled(&self) -> bool {
        self.static_cert_enabled() || self.tls.acme_enabled
    }

    pub fn static_cert_enabled(&self) -> bool {
        self.tls.cert_path.is_some() && self.tls.key_path.is_some()
    }

    pub fn http_limits(&self) -> HttpLimits {
        HttpLimits {
            connect_timeout: Duration::from_millis(self.http.connect_timeout_ms),
            read_timeout: Duration::from_millis(self.http.read_timeout_ms),
            request_timeout: Duration::from_millis(self.http.request_timeout_ms),
            max_response_bytes: self.http.max_response_bytes,
            block_private_addresses: self.http.block_private_addresses,
        }
    }

    pub fn fork_http_limits(&self) -> HttpLimits {
        HttpLimits {
            connect_timeout: Duration::from_millis(self.http.connect_timeout_ms),
            read_timeout: Duration::from_millis(self.http.read_timeout_ms),
            request_timeout: Duration::from_millis(self.xrpc.fork_fetch_timeout_ms),
            max_response_bytes: self
                .xrpc
                .fork_max_pack_bytes
                .saturating_add(self.xrpc.fork_max_pack_bytes / 64)
                .saturating_add(1_048_576),
            block_private_addresses: self.http.block_private_addresses,
        }
    }

    pub fn repo_signing_keys(&self) -> Option<std::path::PathBuf> {
        if let Some(archive) = &self.atproto.repo_signing_keys {
            return Some(archive.clone());
        }
        let archive = self
            .secrets
            .sealed_key_file
            .parent()?
            .join("repo-signing-keys.json");
        archive.exists().then_some(archive)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let errors: Vec<String> = [
            check(
                !self.server.admins.is_empty(),
                "server.admins must list at least one DID",
            ),
            absolute(Field::RepoScanPath, Some(&self.repo.scan_path)),
            check(
                self.repo.write_burst > 0,
                "repo.write_burst must be at least 1",
            ),
            check(
                (1..=MAX_WRITE_REFILL_MS).contains(&self.repo.write_refill_ms),
                "repo.write_refill_ms must be between one millisecond and one minute",
            ),
            absolute(Field::SealedKeyFile, Some(&self.secrets.sealed_key_file)),
            absolute(Field::SshHostKeyFile, Some(&self.server.ssh_host_key_file)),
            check(
                self.tls.cert_path.is_some() == self.tls.key_path.is_some(),
                "tls.cert_path and tls.key_path must both be set or both unset",
            ),
            absolute(Field::TlsCertPath, self.tls.cert_path.as_deref()),
            absolute(Field::TlsKeyPath, self.tls.key_path.as_deref()),
            check(
                !(self.tls.acme_enabled && self.static_cert_enabled()),
                "tls.acme_enabled cannot combine with a static tls.cert_path and tls.key_path",
            ),
            check(
                !self.tls.acme_enabled || self.tls.acme_cache_dir.is_some(),
                "tls.acme_cache_dir is required when tls.acme_enabled is set",
            ),
            absolute(Field::TlsAcmeCacheDir, self.tls.acme_cache_dir.as_deref()),
            check(
                !self.tls.acme_enabled
                    || self
                        .tls
                        .acme_contact
                        .as_deref()
                        .is_some_and(is_contact_email),
                "tls.acme_contact must be a contact email when tls.acme_enabled is set",
            ),
            check(
                !self.tls.mtls_enabled || self.tls_enabled(),
                "tls.mtls_enabled requires a server certificate via static paths or ACME",
            ),
            check(
                !self.tls.mtls_enabled || self.tls.mtls_client_ca_path.is_some(),
                "tls.mtls_client_ca_path is required when tls.mtls_enabled is set",
            ),
            absolute(Field::TlsMtlsClientCaPath, self.tls.mtls_client_ca_path.as_deref()),
            check(
                !self.tls.mtls_enabled
                    || self
                        .tls
                        .mtls_admin_spki_pin
                        .as_deref()
                        .is_some_and(is_spki_pin),
                "tls.mtls_admin_spki_pin must be a base64 SHA-256 pin when tls.mtls_enabled is set",
            ),
            check(
                is_env_var_name(&self.secrets.master_key_env),
                "secrets.master_key_env must be valid environment variable name",
            ),
            check(
                self.server.ssh_max_pack_bytes > 0,
                "server.ssh_max_pack_bytes must be greater than zero",
            ),
            check(
                self.server.ssh_max_inflight_per_peer > 0,
                "server.ssh_max_inflight_per_peer must be greater than zero",
            ),
            check(
                self.server.listen_header_timeout_ms > 0,
                "server.listen_header_timeout_ms must be greater than zero",
            ),
            check(
                self.server.listen_idle_timeout_ms > 0,
                "server.listen_idle_timeout_ms must be greater than zero",
            ),
            check(
                self.server.listen_idle_timeout_ms >= self.server.listen_header_timeout_ms,
                "server.listen_idle_timeout_ms must be at least server.listen_header_timeout_ms",
            ),
            check(
                self.server.listen_max_connections > 0,
                "server.listen_max_connections must be greater than zero",
            ),
            check(
                self.server.listen_rate_limit_per_second > 0,
                "server.listen_rate_limit_per_second must be greater than zero",
            ),
            check(
                self.server.listen_rate_limit_burst > 0,
                "server.listen_rate_limit_burst must be greater than zero",
            ),
            check(
                self.server.listen_max_inflight_requests > 0,
                "server.listen_max_inflight_requests must be greater than zero",
            ),
            check(
                self.server.listen_request_timeout_ms > 0,
                "server.listen_request_timeout_ms must be greater than zero",
            ),
            check(
                self.server.listen_body_timeout_ms > 0,
                "server.listen_body_timeout_ms must be greater than zero",
            ),
            check(
                self.server.listen_write_request_timeout_ms > 0,
                "server.listen_write_request_timeout_ms must be greater than zero",
            ),
            check(
                self.http.connect_timeout_ms > 0,
                "http.connect_timeout_ms must be greater than zero",
            ),
            check(
                self.http.read_timeout_ms > 0,
                "http.read_timeout_ms must be greater than zero",
            ),
            check(
                self.http.request_timeout_ms > 0,
                "http.request_timeout_ms must be greater than zero",
            ),
            check(
                self.http.max_response_bytes > 0,
                "http.max_response_bytes must be greater than zero",
            ),
            check(
                self.atproto.plc_directory.scheme() == "https",
                "atproto.plc_directory must be https URL",
            ),
            check(
                self.atproto.plc_directory.host().is_some(),
                "atproto.plc_directory must have host",
            ),
            check(
                (1..=MAX_PLC_SWEEP_WIDTH).contains(&self.atproto.plc_sweep_width),
                "atproto.plc_sweep_width must be between 1 and 64",
            ),
            check(
                self.atproto
                    .repo_signing_keys
                    .as_ref()
                    .is_none_or(|path| !path.as_os_str().is_empty()),
                "atproto.repo_signing_keys must name the migration key archive",
            ),
            check(
                self.xrpc.max_body_bytes > 0,
                "xrpc.max_body_bytes must be greater than zero",
            ),
            check(
                self.xrpc.max_response_bytes > 0,
                "xrpc.max_response_bytes must be greater than zero",
            ),
            check(
                self.xrpc.max_archive_bytes > 0,
                "xrpc.max_archive_bytes must be greater than zero",
            ),
            check(
                self.xrpc.tree_last_commit_budget_ms > 0,
                "xrpc.tree_last_commit_budget_ms must be greater than zero",
            ),
            check(
                self.xrpc.blob_last_commit_budget_ms > 0,
                "xrpc.blob_last_commit_budget_ms must be greater than zero",
            ),
            check(
                self.xrpc.languages_budget_ms > 0,
                "xrpc.languages_budget_ms must be greater than zero",
            ),
            check(
                self.xrpc.max_patch_bytes > 0,
                "xrpc.max_patch_bytes must be greater than zero",
            ),
            check(
                self.xrpc.max_patch_decompressed_bytes > 0,
                "xrpc.max_patch_decompressed_bytes must be greater than zero",
            ),
            check(
                self.xrpc.fork_max_pack_bytes > 0,
                "xrpc.fork_max_pack_bytes must be greater than zero",
            ),
            check(
                self.xrpc.fork_fetch_timeout_ms > 0,
                "xrpc.fork_fetch_timeout_ms must be greater than zero",
            ),
            check(
                self.xrpc.preauth_burst > 0,
                "xrpc.preauth_burst must be greater than zero",
            ),
            check(
                self.xrpc.preauth_refill_ms > 0,
                "xrpc.preauth_refill_ms must be greater than zero",
            ),
            check(
                self.xrpc.per_peer_inflight > 0,
                "xrpc.per_peer_inflight must be greater than zero",
            ),
            check(
                self.xrpc.global_inflight >= self.xrpc.per_peer_inflight,
                "xrpc.global_inflight must be at least xrpc.per_peer_inflight",
            ),
            check(
                self.xrpc.per_actor_reservations > 0,
                "xrpc.per_actor_reservations must be greater than zero",
            ),
            check(
                self.xrpc.max_pending_reservations >= self.xrpc.per_actor_reservations,
                "xrpc.max_pending_reservations must be at least xrpc.per_actor_reservations",
            ),
            check(
                self.xrpc.reservation_ttl_secs > 0,
                "xrpc.reservation_ttl_secs must be greater than zero",
            ),
            check(
                self.xrpc.events_replay_buffer > 0,
                "xrpc.events_replay_buffer must be greater than zero",
            ),
            check(
                self.xrpc.events_replay_bytes > 0,
                "xrpc.events_replay_bytes must be greater than zero",
            ),
            check(
                self.xrpc.events_max_subscribers > 0,
                "xrpc.events_max_subscribers must be greater than zero",
            ),
            check(
                self.xrpc.events_max_per_peer > 0,
                "xrpc.events_max_per_peer must be greater than zero",
            ),
            check(
                self.xrpc.events_max_subscribers >= self.xrpc.events_max_per_peer,
                "xrpc.events_max_subscribers must be at least xrpc.events_max_per_peer",
            ),
            check(
                self.xrpc.outbox_max_in_flight_per_spindle > 0,
                "xrpc.outbox_max_in_flight_per_spindle must be greater than zero",
            ),
            check(
                (1..=MAX_KEYFILL_BUDGET_MIB).contains(&self.keyfill.key_budget_mib),
                "keyfill.key_budget_mib must be between one mebibyte and one tebibyte",
            ),
            check(
                (1..=MAX_SPAN_SECS).contains(&self.keyfill.ttl_secs),
                "keyfill.ttl_secs must be between one second and one year",
            ),
            check(
                (1..=MAX_SPAN_SECS).contains(&self.keyfill.reprieve_retry_secs),
                "keyfill.reprieve_retry_secs must be between one second and one year",
            ),
            check(
                (1..=MAX_SPAN_SECS).contains(&self.keyfill.reprieve_budget_secs),
                "keyfill.reprieve_budget_secs must be between one second and one year",
            ),
            check(
                self.keyfill.reprieve_budget_secs >= self.keyfill.reprieve_retry_secs,
                "keyfill.reprieve_budget_secs must be at least keyfill.reprieve_retry_secs",
            ),
            check(
                (1..=MAX_SPAN_SECS / 86_400).contains(&u64::from(self.leases.ttl_days)),
                "leases.ttl_days must be between one day and one year",
            ),
            check(
                (1..=MAX_SPAN_SECS / 86_400).contains(&u64::from(self.leases.min_days)),
                "leases.min_days must be between one day and one year",
            ),
            check(
                (1..=MAX_SPAN_SECS / 86_400).contains(&u64::from(self.leases.max_days)),
                "leases.max_days must be between one day and one year",
            ),
            check(
                (self.leases.min_days..=self.leases.max_days).contains(&self.leases.ttl_days),
                "leases.ttl_days must be between leases.min_days and leases.max_days",
            ),
            check(
                self.maintenance.interval_secs > 0,
                "maintenance.interval_secs must be greater than zero",
            ),
            check(
                self.maintenance.repack_max_objects > 0,
                "maintenance.repack_max_objects must be greater than zero",
            ),
            check(
                self.maintenance.repack_geometric_factor >= 2,
                "maintenance.repack_geometric_factor must be at least 2",
            ),
            check(
                self.maintenance.large_push_bytes > 0,
                "maintenance.large_push_bytes must be greater than zero",
            ),
            check(
                self.pack_cache.ttl_secs > 0,
                "pack_cache.ttl_secs must be greater than zero",
            ),
            check(
                self.pack_cache.max_entry_bytes > 0,
                "pack_cache.max_entry_bytes must be greater than zero",
            ),
            check(
                self.pack_cache.max_total_bytes > 0,
                "pack_cache.max_total_bytes must be greater than zero",
            ),
            check(
                self.pack_cache.max_total_bytes >= self.pack_cache.max_entry_bytes,
                "pack_cache.max_total_bytes must be at least pack_cache.max_entry_bytes",
            ),
            check(
                self.pack.max_objects > 0,
                "pack.max_objects must be greater than zero",
            ),
            check(
                self.pack.max_total_bytes > 0,
                "pack.max_total_bytes must be greater than zero",
            ),
            check(
                self.pack.selection_max_objects > 0,
                "pack.selection_max_objects must be greater than zero",
            ),
            check(
                self.pack.selection_time_budget_secs > 0,
                "pack.selection_time_budget_secs must be greater than zero",
            ),
            absolute(Field::LfsStorePath, Some(&self.lfs.store_path)),
            disjoint(
                Field::LfsStorePath,
                &self.lfs.store_path,
                Field::RepoScanPath,
                &self.repo.scan_path,
            ),
            check(
                self.social.repo_budget_bytes > 0,
                "social.repo_budget_bytes must be at least 1",
            ),
            check(
                (1..=MAX_FOSTER_BOOT_WIDTH).contains(&self.social.foster_boot_width),
                "social.foster_boot_width must be between 1 and 256",
            ),
            check(
                (1..=MAX_MIGRATE_WIDTH).contains(&self.migrate.width),
                "migrate.width must be between 1 and 256",
            ),
            check(
                self.lfs.max_object_bytes > 0,
                "lfs.max_object_bytes must be greater than zero",
            ),
            check(
                self.lfs.gc_interval_secs > 0,
                "lfs.gc_interval_secs must be greater than zero",
            ),
            check(
                self.lfs.max_ssh_transfers > 0,
                "lfs.max_ssh_transfers must be greater than zero",
            ),
            check(
                self.lfs.max_http_downloads > 0,
                "lfs.max_http_downloads must be greater than zero",
            ),
            self.xrpc
                .trusted_proxy_header
                .as_ref()
                .filter(|header| !is_http_token(header))
                .map(|_| "xrpc.trusted_proxy_header isn't valid HTTP header name".to_string()),
            check(
                self.xrpc.trusted_proxy_header.is_some() || self.xrpc.trusted_proxies.is_empty(),
                "xrpc.trusted_proxies needs xrpc.trusted_proxy_header, the header the knot honors from those addresses",
            ),
            self.indexers()
                .err()
                .map(|error| format!("sync.indexers: {error}")),
            self.sync.indexers.iter().find_map(|indexer| {
                let bounds = u64::from(self.leases.min_days) * 86_400
                    ..=u64::from(self.leases.max_days) * 86_400;
                indexer
                    .ttl
                    .filter(|ttl| !bounds.contains(ttl))
                    .map(|_| {
                        format!(
                            "sync.indexers: {} ttl must be between leases.min_days and leases.max_days",
                            indexer.did
                        )
                    })
            }),
            self.acl
                .legacy_admin_secret_env
                .as_deref()
                .filter(|name| !is_env_var_name(name))
                .map(|_| {
                    "acl.legacy_admin_secret_env must be valid environment variable name"
                        .to_string()
                }),
            check(
                is_contact_email(&self.contact.email),
                "contact.email must be a contact email",
            ),
            match self.homepage.source() {
                HomepageSource::File(path) => absolute(Field::HomepagePath, Some(&path)),
                _ => None,
            },
        ]
        .into_iter()
        .flatten()
        .chain(self.port_collisions())
        .collect();

        if errors.is_empty() {
            Ok(())
        } else {
            Err(ConfigError { errors })
        }
    }

    fn port_collisions(&self) -> Vec<String> {
        let binds = [
            ("server.listen_addr", self.server.listen_addr),
            (
                "server.internal_listen_addr",
                self.server.internal_listen_addr,
            ),
            ("server.ssh_listen_addr", self.server.ssh_listen_addr),
        ];
        [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .filter(|&(a, b)| binds[a].1.port() == binds[b].1.port())
            .map(|(a, b)| {
                format!(
                    "{} and {} cannot bind same port {}",
                    binds[a].0,
                    binds[b].0,
                    binds[a].1.port()
                )
            })
            .collect()
    }
}

fn check(ok: bool, message: &str) -> Option<String> {
    (!ok).then(|| message.to_string())
}

#[derive(Clone, Copy)]
enum Field {
    RepoScanPath,
    SealedKeyFile,
    SshHostKeyFile,
    TlsCertPath,
    TlsKeyPath,
    TlsAcmeCacheDir,
    TlsMtlsClientCaPath,
    LfsStorePath,
    HomepagePath,
}

impl Field {
    const fn as_str(self) -> &'static str {
        match self {
            Self::RepoScanPath => "repo.scan_path",
            Self::SealedKeyFile => "secrets.sealed_key_file",
            Self::SshHostKeyFile => "server.ssh_host_key_file",
            Self::TlsCertPath => "tls.cert_path",
            Self::TlsKeyPath => "tls.key_path",
            Self::TlsAcmeCacheDir => "tls.acme_cache_dir",
            Self::TlsMtlsClientCaPath => "tls.mtls_client_ca_path",
            Self::LfsStorePath => "lfs.store_path",
            Self::HomepagePath => "homepage.path",
        }
    }
}

fn absolute(field: Field, path: Option<&Path>) -> Option<String> {
    path.filter(|path| !path.is_absolute())
        .map(|_| format!("{} must be absolute path", field.as_str()))
}

fn disjoint(field: Field, a: &Path, other: Field, b: &Path) -> Option<String> {
    (a.starts_with(b) || b.starts_with(a))
        .then(|| format!("{} mustn't overlap {}", field.as_str(), other.as_str()))
}

fn is_http_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

pub fn is_contact_email(value: &str) -> bool {
    let mut parts = value.splitn(2, '@');
    matches!(
        (parts.next(), parts.next()),
        (Some(local), Some(domain))
            if !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !value.chars().any(char::is_whitespace)
    )
}

fn is_spki_pin(value: &str) -> bool {
    base64::engine::general_purpose::STANDARD
        .decode(value)
        .is_ok_and(|bytes| bytes.len() == 32)
}

fn is_env_var_name(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with(|c: char| c.is_ascii_digit())
        && value
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

#[derive(Debug, thiserror::Error)]
pub struct ConfigError {
    pub errors: Vec<String>,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{} configuration problem(s):", self.errors.len())?;
        self.errors
            .iter()
            .try_for_each(|error| writeln!(f, " - {error}"))
    }
}

pub struct Validated {
    config: KnotConfig,
    crawlers: Vec<KnotServiceUrl>,
    catalog: Arc<knot_messages::Catalog>,
    trusted_proxies: TrustedProxies,
    ssh_proxy_protocol_from: TrustedProxies,
}

impl Validated {
    fn new(config: KnotConfig) -> Result<Self, ConfigError> {
        config.validate()?;
        let catalog =
            knot_messages::Catalog::parse(&config.messages).map_err(|error| ConfigError {
                errors: vec![error.to_string()],
            })?;
        let trusted_proxies = TrustedProxies::parse(
            config.xrpc.trusted_proxies.iter().map(String::as_str),
        )
        .map_err(|error| ConfigError {
            errors: vec![format!("xrpc.trusted_proxies: {error}")],
        })?;
        let ssh_proxy_protocol_from = TrustedProxies::parse(
            config
                .server
                .ssh_proxy_protocol_from
                .iter()
                .map(String::as_str),
        )
        .map_err(|error| ConfigError {
            errors: vec![format!("server.ssh_proxy_protocol_from: {error}")],
        })?;
        let crawlers = config
            .atproto
            .crawlers
            .iter()
            .map(|raw| KnotServiceUrl::new(raw.as_str()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| ConfigError {
                errors: vec![format!("atproto.crawlers: {error}")],
            })?;
        Ok(Self {
            config,
            crawlers,
            catalog: Arc::new(catalog),
            trusted_proxies,
            ssh_proxy_protocol_from,
        })
    }

    pub fn knot_hostname(&self) -> &KnotHostname {
        &self.config.server.hostname
    }

    pub fn crawlers(&self) -> &[KnotServiceUrl] {
        &self.crawlers
    }

    pub fn catalog(&self) -> Arc<knot_messages::Catalog> {
        Arc::clone(&self.catalog)
    }

    pub fn trusted_proxies(&self) -> TrustedProxies {
        self.trusted_proxies.clone()
    }

    pub fn ssh_proxy_protocol_from(&self) -> TrustedProxies {
        self.ssh_proxy_protocol_from.clone()
    }

    pub fn verify_environment(&self) -> Result<(), EnvError> {
        verify_writable_dir("repo.scan_path", &self.config.repo.scan_path)?;
        verify_writable_dir("lfs.store_path", &self.config.lfs.store_path)?;
        verify_homepage(self.config.homepage.source())?;
        verify_master_key(&self.config.secrets.master_key_env)
    }
}

impl std::ops::Deref for Validated {
    type Target = KnotConfig;

    fn deref(&self) -> &Self::Target {
        &self.config
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EnvError {
    #[error("{field} {path} isn't accessible")]
    DirInaccessible {
        field: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{field} {path} isn't directory")]
    DirNotDir { field: &'static str, path: PathBuf },
    #[error("{field} {path} isn't writable")]
    DirNotWritable {
        field: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("homepage.path {path} isn't accessible")]
    HomepageInaccessible {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("homepage.path {path} isn't a regular file")]
    HomepageNotFile { path: PathBuf },
    #[error("master key env var {name} isn't set")]
    MasterKeyUnset { name: String },
    #[error("master key env var {name} is empty")]
    MasterKeyEmpty { name: String },
    #[error("master key env var {name} isn't valid base64")]
    MasterKeyNotBase64 {
        name: String,
        #[source]
        source: base64::DecodeError,
    },
    #[error(
        "master key env var {name} decodes to only {len} of minimum {MASTER_KEY_MIN_BYTES} bytes"
    )]
    MasterKeyTooShort { name: String, len: usize },
}

const MASTER_KEY_MIN_BYTES: usize = 32;

const MAX_SPAN_SECS: u64 = 365 * 24 * 60 * 60;

const MAX_KEYFILL_BUDGET_MIB: u32 = 1024 * 1024;

const MAX_WRITE_REFILL_MS: u64 = 60_000;

const MAX_FOSTER_BOOT_WIDTH: u32 = 256;
const MAX_MIGRATE_WIDTH: u32 = 256;

const MAX_PLC_SWEEP_WIDTH: u32 = 64;

fn verify_writable_dir(field: &'static str, path: &Path) -> Result<(), EnvError> {
    let metadata = std::fs::metadata(path).map_err(|source| EnvError::DirInaccessible {
        field,
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_dir() {
        return Err(EnvError::DirNotDir {
            field,
            path: path.to_path_buf(),
        });
    }
    tempfile::Builder::new()
        .prefix(".knot-write-probe")
        .tempfile_in(path)
        .map(drop)
        .map_err(|source| EnvError::DirNotWritable {
            field,
            path: path.to_path_buf(),
            source,
        })
}

fn verify_homepage(source: HomepageSource) -> Result<(), EnvError> {
    let HomepageSource::File(path) = source else {
        return Ok(());
    };
    let file = std::fs::File::open(&path).map_err(|source| EnvError::HomepageInaccessible {
        path: path.clone(),
        source,
    })?;
    let is_file = file
        .metadata()
        .map_err(|source| EnvError::HomepageInaccessible {
            path: path.clone(),
            source,
        })?
        .is_file();
    is_file
        .then_some(())
        .ok_or(EnvError::HomepageNotFile { path })
}

fn verify_master_key(name: &str) -> Result<(), EnvError> {
    let value = std::env::var(name).ok();
    validate_master_key(name, value.as_deref())
}

fn validate_master_key(name: &str, value: Option<&str>) -> Result<(), EnvError> {
    let raw = value.ok_or_else(|| EnvError::MasterKeyUnset {
        name: name.to_string(),
    })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EnvError::MasterKeyEmpty {
            name: name.to_string(),
        });
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|source| EnvError::MasterKeyNotBase64 {
            name: name.to_string(),
            source,
        })?;
    (decoded.len() >= MASTER_KEY_MIN_BYTES)
        .then_some(())
        .ok_or(EnvError::MasterKeyTooShort {
            name: name.to_string(),
            len: decoded.len(),
        })
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("config file not found: {0}")]
    Missing(PathBuf),
    #[error(transparent)]
    Confique(#[from] confique::Error),
    #[error(transparent)]
    Invalid(#[from] ConfigError),
}

pub fn load(path: Option<&Path>) -> Result<Validated, LoadError> {
    if let Some(path) = path
        && !path.exists()
    {
        return Err(LoadError::Missing(path.to_path_buf()));
    }
    let mut builder = KnotConfig::builder().env();
    if let Some(path) = path {
        builder = builder.file(path);
    }
    let config = builder.file("/etc/knot/config.toml").load()?;
    Ok(Validated::new(config)?)
}

pub fn template() -> String {
    confique::toml::template::<KnotConfig>(confique::toml::FormatOptions::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_toml_is_the_generated_template() {
        assert_eq!(
            template(),
            include_str!("../../../example.toml"),
            "regenerate example.toml with `just gen-config` after changing config"
        );
    }

    fn sample() -> KnotConfig {
        KnotConfig {
            server: ServerConfig {
                hostname: KnotHostname::new("oyster.cafe").unwrap(),
                admins: vec![AccountDid::new("did:plc:nel").unwrap()],
                listen_addr: "[::]:5555".parse().unwrap(),
                listen_header_timeout_ms: 10_000,
                listen_idle_timeout_ms: 60_000,
                listen_max_connections: 1_024,
                listen_rate_limit_per_second: 50,
                listen_rate_limit_burst: 200,
                listen_max_inflight_requests: 1_024,
                listen_request_timeout_ms: 60_000,
                listen_body_timeout_ms: 30_000,
                listen_write_request_timeout_ms: 1_800_000,
                internal_listen_addr: "[::1]:5444".parse().unwrap(),
                ssh_listen_addr: "[::]:2222".parse().unwrap(),
                ssh_host_key_file: PathBuf::from("/var/lib/knot/ssh_host_key"),
                ssh_max_pack_bytes: 8_589_934_592,
                ssh_max_inflight_per_peer: 4,
                ssh_proxy_protocol_from: vec![],
                appview_endpoint: AppviewEndpoint::new("https://tangled.org").unwrap(),
            },
            tls: TlsConfig {
                cert_path: None,
                key_path: None,
                http3: true,
                acme_enabled: false,
                acme_cache_dir: None,
                acme_contact: None,
                acme_staging: false,
                mtls_enabled: false,
                mtls_client_ca_path: None,
                mtls_admin_spki_pin: None,
            },
            acl: AclConfig {
                admission: AdmissionPolicy::Closed,
                legacy_admin_secret_env: None,
            },
            repo: RepoConfig {
                scan_path: PathBuf::from("/srv/git"),
                default_branch: BranchName::new("main").unwrap(),
                contribution_policy: ContributionPolicy::Collaborators,
                write_burst: 30,
                write_refill_ms: 500,
            },
            git: GitConfig {
                object_format: ObjectFormat::SHA1,
            },
            secrets: SecretsConfig {
                sealed_key_file: PathBuf::from("/var/lib/knot/keys.sealed"),
                master_key_env: "KNOT_MASTER_KEY".to_string(),
            },
            http: HttpConfig {
                connect_timeout_ms: 5_000,
                read_timeout_ms: 30_000,
                request_timeout_ms: 60_000,
                max_response_bytes: 16_777_216,
                block_private_addresses: true,
            },
            atproto: AtprotoConfig {
                plc_directory: Url::parse("https://plc.nel.pet/").unwrap(),
                plc_sweep_width: 1,
                slingshot_enabled: true,
                slingshot_endpoint: Url::parse("https://index.tangled.network").unwrap(),
                repo_signing_keys: None,
                crawlers: Vec::new(),
            },
            xrpc: XrpcConfig {
                max_body_bytes: 65_536,
                max_response_bytes: 10_485_760,
                max_archive_bytes: 1_073_741_824,
                tree_last_commit_budget_ms: 300,
                blob_last_commit_budget_ms: 2_000,
                languages_budget_ms: 1_000,
                max_patch_bytes: 16_777_216,
                max_patch_decompressed_bytes: 134_217_728,
                preauth_burst: 20,
                preauth_refill_ms: 100,
                per_peer_inflight: 8,
                global_inflight: 64,
                max_pending_reservations: 256,
                per_actor_reservations: 32,
                reservation_ttl_secs: 3_600,
                fork_max_pack_bytes: 1_073_741_824,
                import_max_pack_bytes: 268_435_456,
                fork_fetch_timeout_ms: 600_000,
                trusted_proxy_header: None,
                trusted_proxies: Vec::new(),
                events_replay_buffer: 4_096,
                events_replay_bytes: 67_108_864,
                events_max_subscribers: 256,
                events_max_per_peer: 8,
                outbox_max_in_flight_per_spindle: 64,
            },
            maintenance: MaintenanceConfig {
                enabled: true,
                commit_graph: true,
                multi_pack_index: true,
                bitmap: true,
                interval_secs: 21_600,
                repack_max_objects: 16_000_000,
                repack_geometric_factor: 2,
                repack_loose_threshold: 6700,
                prune_grace_secs: 1_209_600,
                full_repack_interval_secs: 432_000,
                reflog_expire_secs: 7_776_000,
                large_push_bytes: 52_428_800,
            },
            pack_cache: PackCacheConfig {
                enabled: true,
                ttl_secs: 60,
                max_entry_bytes: 67_108_864,
                max_total_bytes: 536_870_912,
            },
            pack: PackConfig {
                max_objects: 16_000_000,
                max_total_bytes: 68_719_476_736,
                selection_max_objects: 16_000_000,
                selection_time_budget_secs: 600,
            },
            lfs: LfsConfig {
                store_path: PathBuf::from("/srv/lfs"),
                max_object_bytes: 5_368_709_120,
                free_space_floor_bytes: 1_073_741_824,
                gc_grace_secs: 1_209_600,
                gc_interval_secs: 21_600,
                max_ssh_transfers: 16,
                max_http_downloads: 64,
            },
            social: SocialConfig {
                repo_budget_bytes: 1_073_741_824,
                foster_url: String::new(),
                foster_boot_width: 4,
                foster_ack_skip_knot_service: false,
                foster_ack_skip_origin_checks: false,
                foster_liar_hydrant_url: String::new(),
                foster: false,
            },
            migrate: MigrateConfig { width: 4 },
            keyfill: KeyfillConfig {
                key_budget_mib: 64,
                ttl_secs: 3_600,
                reprieve_retry_secs: 300,
                reprieve_budget_secs: 21_600,
            },
            leases: LeasesConfig {
                ttl_days: 3,
                min_days: 1,
                max_days: 30,
            },
            resources: ResourcesConfig {
                max_threads: 0,
                max_memory_bytes: 0,
            },
            messages: knot_messages::MessagesConfig::defaults(),
            homepage: HomepageConfig {
                enabled: true,
                path: None,
            },
            links: LinksConfig {
                privacy_policy: None,
                terms_of_service: None,
            },
            contact: ContactConfig {
                email: "knot@nel.pet".to_string(),
            },
            sync: SyncConfig {
                indexers: Vec::new(),
            },
        }
    }

    fn indexer(did: &str, lxm: &[&str]) -> IndexerConfig {
        IndexerConfig {
            did: ServiceDid::new(did).unwrap(),
            lxm: lxm
                .iter()
                .map(|nsid| Nsid::new_owned(*nsid).unwrap())
                .collect(),
            ttl: None,
        }
    }

    fn apply_acme(config: &mut KnotConfig) {
        config.tls.acme_enabled = true;
        config.tls.acme_cache_dir = Some(PathBuf::from("/var/lib/knot/acme"));
        config.tls.acme_contact = Some("nel@oyster.cafe".to_string());
    }

    fn apply_mtls(config: &mut KnotConfig) {
        config.tls.cert_path = Some(PathBuf::from("/etc/knot/tls/cert.pem"));
        config.tls.key_path = Some(PathBuf::from("/etc/knot/tls/key.pem"));
        config.tls.mtls_enabled = true;
        config.tls.mtls_client_ca_path = Some(PathBuf::from("/etc/knot/tls/admin-ca.pem"));
        config.tls.mtls_admin_spki_pin =
            Some(base64::engine::general_purpose::STANDARD.encode([7u8; 32]));
    }

    #[test]
    fn accepts_valid_config() {
        type Case = (&'static str, fn(&mut KnotConfig), bool, bool);
        let cases: &[Case] = &[
            ("valid_config_passes", |_| {}, false, false),
            (
                "matched_absolute_tls_paths",
                |config| {
                    config.tls.cert_path = Some(PathBuf::from("/etc/knot/tls/cert.pem"));
                    config.tls.key_path = Some(PathBuf::from("/etc/knot/tls/key.pem"));
                },
                true,
                true,
            ),
            ("acme_enables_tls", apply_acme, true, false),
            ("mtls_with_server_cert_and_pin", apply_mtls, true, true),
            (
                "an_immediate_prune_grace",
                |config| config.maintenance.prune_grace_secs = 0,
                false,
                false,
            ),
            (
                "one_byte_social_repo_budget",
                |config| config.social.repo_budget_bytes = 1,
                false,
                false,
            ),
            (
                "the_widest_foster_boot_width",
                |config| config.social.foster_boot_width = MAX_FOSTER_BOOT_WIDTH,
                false,
                false,
            ),
            (
                "the_widest_plc_sweep_width",
                |config| config.atproto.plc_sweep_width = MAX_PLC_SWEEP_WIDTH,
                false,
                false,
            ),
            (
                "a_declared_indexer",
                |config| {
                    config.sync.indexers = vec![indexer(
                        "did:web:bobbin.example",
                        &["com.atproto.sync.getRepo"],
                    )]
                },
                false,
                false,
            ),
            (
                "a_legacy_admin_secret_env_var",
                |config| {
                    config.acl.legacy_admin_secret_env =
                        Some("KNOT_LEGACY_ADMIN_SECRET".to_string())
                },
                false,
                false,
            ),
        ];
        cases
            .iter()
            .for_each(|(label, mutate, tls_enabled, static_cert)| {
                let mut config = sample();
                mutate(&mut config);
                assert!(config.validate().is_ok(), "{label}");
                assert_eq!(config.tls_enabled(), *tls_enabled, "{label} tls_enabled");
                assert_eq!(
                    config.static_cert_enabled(),
                    *static_cert,
                    "{label} static_cert_enabled"
                );
            });
    }

    #[test]
    fn rejects_invalid_config() {
        type Case = (&'static str, fn(&mut KnotConfig), &'static str);
        let cases: &[Case] = &[
            (
                "a_cert_without_a_key",
                |config| config.tls.cert_path = Some(PathBuf::from("/etc/knot/tls/cert.pem")),
                "both be set or both unset",
            ),
            (
                "a_relative_cert_path",
                |config| {
                    config.tls.cert_path = Some(PathBuf::from("tls/cert.pem"));
                    config.tls.key_path = Some(PathBuf::from("tls/key.pem"));
                },
                "tls.cert_path",
            ),
            (
                "acme_cannot_combine_with_static",
                |config| {
                    apply_acme(config);
                    config.tls.cert_path = Some(PathBuf::from("/etc/knot/tls/cert.pem"));
                    config.tls.key_path = Some(PathBuf::from("/etc/knot/tls/key.pem"));
                },
                "cannot combine",
            ),
            (
                "acme_without_a_cache_dir",
                |config| {
                    apply_acme(config);
                    config.tls.acme_cache_dir = None;
                },
                "tls.acme_cache_dir is required",
            ),
            (
                "acme_without_a_valid_contact",
                |config| {
                    apply_acme(config);
                    config.tls.acme_contact = Some("not-an-email".to_string());
                },
                "tls.acme_contact",
            ),
            (
                "mtls_without_a_server_certificate",
                |config| {
                    apply_mtls(config);
                    config.tls.cert_path = None;
                    config.tls.key_path = None;
                },
                "tls.mtls_enabled requires a server certificate",
            ),
            (
                "mtls_with_a_malformed_pin",
                |config| {
                    apply_mtls(config);
                    config.tls.mtls_admin_spki_pin =
                        Some(base64::engine::general_purpose::STANDARD.encode([0u8; 16]));
                },
                "tls.mtls_admin_spki_pin",
            ),
            (
                "empty_admin_list",
                |config| config.server.admins = Vec::new(),
                "admins",
            ),
            (
                "a_malformed_legacy_admin_secret_env_var_name",
                |config| config.acl.legacy_admin_secret_env = Some("9_NOT_A_VAR".to_string()),
                "acl.legacy_admin_secret_env",
            ),
            (
                "a_zero_maintenance_interval",
                |config| config.maintenance.interval_secs = 0,
                "maintenance.interval_secs",
            ),
            (
                "a_zero_repack_object_limit",
                |config| config.maintenance.repack_max_objects = 0,
                "maintenance.repack_max_objects",
            ),
            (
                "a_geometric_factor_below_two",
                |config| config.maintenance.repack_geometric_factor = 1,
                "maintenance.repack_geometric_factor",
            ),
            (
                "a_zero_large_push_threshold",
                |config| config.maintenance.large_push_bytes = 0,
                "maintenance.large_push_bytes",
            ),
            (
                "a_zero_pack_cache_ttl",
                |config| config.pack_cache.ttl_secs = 0,
                "pack_cache.ttl_secs",
            ),
            (
                "a_zero_write_burst",
                |config| config.repo.write_burst = 0,
                "repo.write_burst",
            ),
            (
                "a_zero_write_refill",
                |config| config.repo.write_refill_ms = 0,
                "repo.write_refill_ms",
            ),
            (
                "a_write_refill_past_a_minute",
                |config| config.repo.write_refill_ms = 60_001,
                "repo.write_refill_ms",
            ),
            (
                "zero_social_repo_budget",
                |config| config.social.repo_budget_bytes = 0,
                "social.repo_budget_bytes",
            ),
            (
                "a_zero_pack_cache_entry_limit",
                |config| config.pack_cache.max_entry_bytes = 0,
                "pack_cache.max_entry_bytes",
            ),
            (
                "a_zero_pack_cache_total_limit",
                |config| config.pack_cache.max_total_bytes = 0,
                "pack_cache.max_total_bytes",
            ),
            (
                "a_pack_cache_total_below_one_entry",
                |config| {
                    config.pack_cache.max_entry_bytes = 1_000;
                    config.pack_cache.max_total_bytes = 500;
                },
                "at least pack_cache.max_entry_bytes",
            ),
            (
                "relative_scan_path",
                |config| config.repo.scan_path = PathBuf::from("relative/git"),
                "scan_path",
            ),
            (
                "a_relative_lfs_store_path",
                |config| config.lfs.store_path = PathBuf::from("relative/lfs"),
                "lfs.store_path must be absolute path",
            ),
            (
                "an_lfs_store_inside_the_scan_path",
                |config| config.lfs.store_path = config.repo.scan_path.join("lfs"),
                "lfs.store_path mustn't overlap repo.scan_path",
            ),
            (
                "a_scan_path_inside_the_lfs_store",
                |config| {
                    config.lfs.store_path = PathBuf::from("/srv/media");
                    config.repo.scan_path = PathBuf::from("/srv/media/git");
                },
                "lfs.store_path mustn't overlap repo.scan_path",
            ),
            (
                "a_zero_ssh_inflight_per_peer_limit",
                |config| config.server.ssh_max_inflight_per_peer = 0,
                "server.ssh_max_inflight_per_peer",
            ),
            (
                "a_zero_lfs_object_limit",
                |config| config.lfs.max_object_bytes = 0,
                "lfs.max_object_bytes",
            ),
            (
                "a_zero_lfs_gc_interval",
                |config| config.lfs.gc_interval_secs = 0,
                "lfs.gc_interval_secs",
            ),
            (
                "a_zero_lfs_ssh_transfer_limit",
                |config| config.lfs.max_ssh_transfers = 0,
                "lfs.max_ssh_transfers",
            ),
            (
                "a_zero_lfs_http_download_limit",
                |config| config.lfs.max_http_downloads = 0,
                "lfs.max_http_downloads",
            ),
            (
                "bad_master_key_env_name",
                |config| config.secrets.master_key_env = "9 bad name".to_string(),
                "master_key_env",
            ),
            (
                "zero_http_timeout",
                |config| config.http.request_timeout_ms = 0,
                "request_timeout_ms",
            ),
            (
                "zero_tree_last_commit_budget",
                |config| config.xrpc.tree_last_commit_budget_ms = 0,
                "tree_last_commit_budget_ms",
            ),
            (
                "zero_blob_last_commit_budget",
                |config| config.xrpc.blob_last_commit_budget_ms = 0,
                "blob_last_commit_budget_ms",
            ),
            (
                "zero_languages_budget",
                |config| config.xrpc.languages_budget_ms = 0,
                "languages_budget_ms",
            ),
            (
                "zero_events_replay_buffer",
                |config| config.xrpc.events_replay_buffer = 0,
                "events_replay_buffer",
            ),
            (
                "zero_events_replay_bytes",
                |config| config.xrpc.events_replay_bytes = 0,
                "events_replay_bytes",
            ),
            (
                "zero_events_max_subscribers",
                |config| config.xrpc.events_max_subscribers = 0,
                "events_max_subscribers",
            ),
            (
                "zero_events_max_per_peer",
                |config| config.xrpc.events_max_per_peer = 0,
                "events_max_per_peer",
            ),
            (
                "zero_outbox_max_in_flight_per_spindle",
                |config| config.xrpc.outbox_max_in_flight_per_spindle = 0,
                "outbox_max_in_flight_per_spindle",
            ),
            (
                "a_per_peer_limit_above_the_global_limit",
                |config| {
                    config.xrpc.events_max_subscribers = 4;
                    config.xrpc.events_max_per_peer = 8;
                },
                "events_max_subscribers must be at least",
            ),
            (
                "a_key_budget_too_small_for_any_key",
                |config| config.keyfill.key_budget_mib = 0,
                "keyfill.key_budget_mib",
            ),
            (
                "a_key_budget_past_what_any_machine_has",
                |config| config.keyfill.key_budget_mib = u32::MAX,
                "keyfill.key_budget_mib",
            ),
            (
                "a_key_ttl_that_expires_on_the_read",
                |config| config.keyfill.ttl_secs = 0,
                "keyfill.ttl_secs",
            ),
            (
                "a_key_ttl_past_what_a_unix_timestamp_can_represent",
                |config| config.keyfill.ttl_secs = u64::MAX,
                "keyfill.ttl_secs",
            ),
            (
                "a_zero_second_reprieve_retry",
                |config| config.keyfill.reprieve_retry_secs = 0,
                "keyfill.reprieve_retry_secs",
            ),
            (
                "a_reprieve_budget_under_one_retry",
                |config| {
                    config.keyfill.reprieve_retry_secs = 600;
                    config.keyfill.reprieve_budget_secs = 300;
                },
                "keyfill.reprieve_budget_secs must be at least",
            ),
            (
                "a_lease_ttl_of_zero_days",
                |config| config.leases.ttl_days = 0,
                "leases.ttl_days",
            ),
            (
                "a_lease_ttl_past_a_year",
                |config| config.leases.ttl_days = 366,
                "leases.ttl_days",
            ),
            (
                "a_lease_min_of_zero_days",
                |config| config.leases.min_days = 0,
                "leases.min_days",
            ),
            (
                "a_lease_max_past_a_year",
                |config| config.leases.max_days = 366,
                "leases.max_days",
            ),
            (
                "a_default_lease_ttl_below_the_min",
                |config| {
                    config.leases.min_days = 4;
                    config.leases.max_days = 8;
                },
                "leases.ttl_days must be between",
            ),
            (
                "a_default_lease_ttl_above_the_max",
                |config| config.leases.max_days = 2,
                "leases.ttl_days must be between",
            ),
            (
                "a_non_https_plc_directory",
                |config| {
                    config.atproto.plc_directory = Url::parse("http://plc.nel.pet/").unwrap();
                },
                "plc_directory",
            ),
            (
                "a_zero_plc_sweep_width",
                |config| config.atproto.plc_sweep_width = 0,
                "atproto.plc_sweep_width must be between 1 and",
            ),
            (
                "an_overly_wide_plc_sweep_width",
                |config| config.atproto.plc_sweep_width = MAX_PLC_SWEEP_WIDTH + 1,
                "atproto.plc_sweep_width must be between 1 and",
            ),
            (
                "an_idle_timeout_below_the_header_timeout",
                |config| {
                    config.server.listen_header_timeout_ms = 10_000;
                    config.server.listen_idle_timeout_ms = 5_000;
                },
                "listen_idle_timeout_ms must be at least",
            ),
            (
                "colliding_bind_ports",
                |config| config.server.internal_listen_addr = config.server.listen_addr,
                "same port",
            ),
            (
                "a_relative_homepage_path",
                |config| config.homepage.path = Some(PathBuf::from("homepage.html")),
                "homepage.path must be absolute path",
            ),
            (
                "a_blank_contact_email",
                |config| config.contact.email = " ".to_string(),
                "contact.email must be a contact email",
            ),
            (
                "a_zero_foster_boot_width",
                |config| config.social.foster_boot_width = 0,
                "social.foster_boot_width must be between 1 and",
            ),
            (
                "an_overly_wide_foster_boot_width",
                |config| config.social.foster_boot_width = MAX_FOSTER_BOOT_WIDTH + 1,
                "social.foster_boot_width must be between 1 and",
            ),
            (
                "an_indexer_with_no_methods",
                |config| config.sync.indexers = vec![indexer("did:web:bobbin.example", &[])],
                "lists no methods",
            ),
            (
                "an_indexer_declared_twice",
                |config| {
                    config.sync.indexers = vec![
                        indexer("did:web:bobbin.example", &["com.atproto.sync.getRepo"]),
                        indexer("did:web:bobbin.example", &["com.atproto.sync.listRepos"]),
                    ]
                },
                "is declared twice",
            ),
            (
                "an_indexer_ttl_below_the_min",
                |config| {
                    let mut entry =
                        indexer("did:web:bobbin.example", &["com.atproto.sync.getRepo"]);
                    entry.ttl = Some(3_600);
                    config.sync.indexers = vec![entry];
                },
                "ttl must be between leases.min_days and leases.max_days",
            ),
            (
                "an_indexer_ttl_above_the_max",
                |config| {
                    let mut entry =
                        indexer("did:web:bobbin.example", &["com.atproto.sync.getRepo"]);
                    entry.ttl = Some(31 * 86_400);
                    config.sync.indexers = vec![entry];
                },
                "ttl must be between leases.min_days and leases.max_days",
            ),
            (
                "trusted_proxies_without_the_header_the_knot_honors",
                |config| config.xrpc.trusted_proxies = vec!["127.0.0.1".to_owned()],
                "needs xrpc.trusted_proxy_header",
            ),
        ];
        cases.iter().for_each(|(label, mutate, expected)| {
            let mut config = sample();
            mutate(&mut config);
            let errors = config.validate().unwrap_err().errors;
            assert!(
                errors.iter().any(|error| error.contains(expected)),
                "{label}: expected an error containing {expected}, got {errors:?}"
            );
        });
    }

    #[test]
    fn homepage_source_resolves_states() {
        let disabled = HomepageConfig {
            enabled: false,
            path: Some(PathBuf::from("/etc/knot/home.html")),
        };
        assert!(matches!(disabled.source(), HomepageSource::Disabled));

        let default = HomepageConfig {
            enabled: true,
            path: None,
        };
        assert!(matches!(default.source(), HomepageSource::Default));

        let file = HomepageConfig {
            enabled: true,
            path: Some(PathBuf::from("/etc/knot/home.html")),
        };
        match file.source() {
            HomepageSource::File(path) => assert_eq!(path, PathBuf::from("/etc/knot/home.html")),
            other => panic!("expected File, got {other:?}"),
        }
    }

    #[test]
    fn validates_master_key() {
        let short = base64::engine::general_purpose::STANDARD.encode([0u8; 16]);
        let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
        type Case<'a> = (Option<&'a str>, fn(&Result<(), EnvError>) -> bool);
        let cases: Vec<Case<'_>> = vec![
            (None, |result| {
                matches!(result, Err(EnvError::MasterKeyUnset { .. }))
            }),
            (Some("   "), |result| {
                matches!(result, Err(EnvError::MasterKeyEmpty { .. }))
            }),
            (Some("not base64 *** value"), |result| {
                matches!(result, Err(EnvError::MasterKeyNotBase64 { .. }))
            }),
            (Some(short.as_str()), |result| {
                matches!(result, Err(EnvError::MasterKeyTooShort { .. }))
            }),
            (Some(key.as_str()), |result| result.is_ok()),
        ];
        cases.iter().for_each(|(input, expect)| {
            assert!(expect(&validate_master_key("KNOT_MASTER_KEY", *input)));
        });
    }

    #[test]
    fn indexers_parse_from_json_env() {
        let parsed = parse_indexers(
            r#"[{ "did": "did:web:bobbin.example", "lxm": ["com.atproto.sync.getRepo"], "ttl": 604800 }]"#,
        )
        .unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].lxm[0].as_str(), "com.atproto.sync.getRepo");
        assert_eq!(parsed[0].ttl, Some(604_800));
        assert!(parse_indexers("did:web:bobbin.example").is_err());
        assert!(
            parse_indexers(r#"[{ "did": "bobbin", "lxm": ["com.atproto.sync.getRepo"] }]"#)
                .is_err()
        );
        assert!(
            parse_indexers(r#"[{ "did": "did:web:bobbin.example", "lxm": ["getRepo"] }]"#).is_err()
        );
    }

    #[test]
    fn declared_indexers_resolve_by_did() {
        let mut config = sample();
        let mut entry = indexer("did:web:bobbin.example", &["com.atproto.sync.getRepo"]);
        entry.ttl = Some(7 * 86_400);
        config.sync.indexers = vec![entry];
        let indexers = config.indexers().unwrap();
        let bobbin = AccountDid::new("did:web:bobbin.example").unwrap();
        let method = knot_types::Nsid::new_owned("com.atproto.sync.getRepo").unwrap();
        assert!(indexers.get(&bobbin).unwrap().allows(&method));
        assert_eq!(
            indexers.get(&bobbin).unwrap().ttl(),
            Some(Duration::from_secs(7 * 86_400))
        );
        assert!(
            indexers
                .get(&AccountDid::new("did:plc:nel").unwrap())
                .is_none()
        );
    }

    #[test]
    fn admins_parse_from_comma_separated_env() {
        let parsed = parse_admins("did:plc:nel, did:plc:olaren").unwrap();
        assert_eq!(parsed.len(), 2);
        assert!(parse_admins("not-a-did").is_err());
    }

    #[test]
    fn a_trusted_proxy_entry_takes_an_address_or_a_cidr_block() {
        let listing = |entries: &[&str]| {
            let mut config = sample();
            config.xrpc.trusted_proxy_header = Some("x-forwarded-for".to_owned());
            config.xrpc.trusted_proxies = entries.iter().map(|&e| e.to_owned()).collect();
            config
        };
        let proxies = Validated::new(listing(&["127.0.0.1", "173.245.48.0/20", "2400:cb00::/32"]))
            .unwrap()
            .trusted_proxies();
        assert!(proxies.contains("173.245.48.7".parse().unwrap()));
        assert!(proxies.contains("2400:cb00::1".parse().unwrap()));

        [
            (
                "127.0.0.1:5555",
                "127.0.0.1:5555",
                "xrpc.trusted_proxies takes a bare address or a CIDR block, so the failure must quote the rejected entry",
            ),
            (
                " ",
                "blank entry",
                "parse refuses a blank in the file instead of reading a list the operator filled in as empty, because the knot honors the header from every peer while the list is empty. `comma_separated` discards the same blank from the env var, since it can't tell that blank from the gap a trailing separator leaves",
            ),
        ]
        .iter()
        .for_each(|&(entry, quoted, why)| {
            let report = Validated::new(listing(&[entry])).err().unwrap().to_string();
            assert!(report.contains(quoted), "{why}: {report}");
        });
    }

    #[test]
    fn http_limits_map_from_config() {
        let limits = sample().http_limits();
        assert_eq!(limits.connect_timeout, Duration::from_millis(5_000));
        assert_eq!(limits.request_timeout, Duration::from_millis(60_000));
        assert_eq!(limits.max_response_bytes, 16_777_216);
        assert!(limits.block_private_addresses);
    }

    #[test]
    fn private_addresses_can_be_allowed_for_every_outbound_client() {
        let mut config = sample();
        config.http.block_private_addresses = false;
        assert!(!config.http_limits().block_private_addresses);
        assert!(!config.fork_http_limits().block_private_addresses);
    }

    #[test]
    fn missing_dir_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("no-such-dir");
        assert!(matches!(
            verify_writable_dir("repo.scan_path", &absent),
            Err(EnvError::DirInaccessible { .. })
        ));
    }

    #[test]
    fn file_in_place_of_dir_is_rejected() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(matches!(
            verify_writable_dir("lfs.store_path", file.path()),
            Err(EnvError::DirNotDir { .. })
        ));
    }

    #[test]
    fn writable_dir_passes() {
        let dir = tempfile::tempdir().unwrap();
        assert!(verify_writable_dir("repo.scan_path", dir.path()).is_ok());
    }

    #[test]
    fn verify_homepage_accepts_absent_and_default_sources() {
        assert!(verify_homepage(HomepageSource::Disabled).is_ok());
        assert!(verify_homepage(HomepageSource::Default).is_ok());
    }

    #[test]
    fn verify_homepage_rejects_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("no-such-page.html");
        assert!(matches!(
            verify_homepage(HomepageSource::File(absent)),
            Err(EnvError::HomepageInaccessible { .. })
        ));
    }

    #[test]
    fn verify_homepage_rejects_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            verify_homepage(HomepageSource::File(dir.path().to_path_buf())),
            Err(EnvError::HomepageNotFile { .. })
        ));
    }

    #[test]
    fn verify_homepage_accepts_readable_file() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(verify_homepage(HomepageSource::File(file.path().to_path_buf())).is_ok());
    }

    #[test]
    fn disabled_homepage_ignores_relative_path() {
        let mut config = sample();
        config.homepage.enabled = false;
        config.homepage.path = Some(PathBuf::from("homepage.html"));
        assert!(config.validate().is_ok());
    }

    #[test]
    fn migration_key_archive_auto_discovered_beside_sealed_key_store_if_unset() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = sample();
        config.secrets.sealed_key_file = dir.path().join("sealed-keys");
        assert_eq!(
            config.repo_signing_keys(),
            None,
            "knots that never needed an archive in the first place won't have the signing keys set anyway"
        );

        let archive = dir.path().join("repo-signing-keys.json");
        std::fs::write(&archive, "[]").unwrap();
        assert_eq!(config.repo_signing_keys(), Some(archive));

        config.atproto.repo_signing_keys = Some(dir.path().join("elsewhere.json"));
        assert_eq!(
            config.repo_signing_keys(),
            Some(dir.path().join("elsewhere.json"))
        );
    }
}
