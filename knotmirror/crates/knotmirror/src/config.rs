use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    str::FromStr as _,
};

use anyhow::Context as _;
use confique::Config;
use jacquard_common::types::did::Did;

const SYSTEM_CONFIG_PATH: &str = "/etc/knotmirror/config.toml";

#[derive(Debug, Config)]
pub struct MirrorConfig {
    #[config(nested)]
    pub server: ServerConfig,
    #[config(nested)]
    pub repo: RepoConfig,
    #[config(nested)]
    pub git: GitConfig,

    #[config(nested)]
    pub service_auth: ServiceAuthConfig,
    #[config(nested)]
    pub identity: IdentityConfig,
    #[config(nested)]
    pub deliberi: DeliberiConfig,
    #[config(nested)]
    pub proxy: ProxyConfig,

    #[config(nested)]
    pub redis: RedisConfig,
    #[config(nested)]
    pub knot: KnotConfig,
    #[config(nested)]
    pub log: LogConfig,

    #[config(nested)]
    pub database: DatabaseConfig,
    #[config(nested)]
    pub ingest: IngestConfig,
    #[config(nested)]
    pub sync: SyncConfig,
    #[config(nested)]
    pub index: IndexConfig,
    #[config(nested)]
    pub maintenance: MaintenanceConfig,
}

#[derive(Debug, Config)]
pub struct ServerConfig {
    /// Addresses the XRPC server listens on. When using as an env var, comma-separated.
    #[config(
        env = "KNOTMIRROR_BIND",
        parse_env = parse_binds,
        default = ["127.0.0.1:9001", "[::1]:9001"]
    )]
    pub binds: Vec<SocketAddr>,

    /// Addresses the Prometheus metrics endpoint listens on. When using as an env var,
    /// comma-separated; set it empty to disable the endpoint entirely.
    #[config(
        env = "KNOTMIRROR_METRICS_BIND",
        parse_env = parse_optional_binds,
        default = ["127.0.0.1:9091"]
    )]
    pub metrics_binds: Vec<SocketAddr>,

    /// Seconds to let the remaining task drain after the server or ingest stops before aborting it.
    #[config(env = "KNOTMIRROR_SHUTDOWN_GRACE_SECS", default = 30)]
    pub shutdown_grace_secs: u64,

    /// XRPC requests served at once per core, rounded up; the rest get 429 right away.
    /// More lets bigger bursts through, but runs more git work and holds more memory at once.
    #[config(env = "KNOTMIRROR_REQUEST_SLOTS_PER_CORE", default = 2.0)]
    pub request_slots_per_core: f64,

    /// Git workers per core, rounded up, half of them for long reads like walks and archives.
    /// More runs more git at once, which costs cpu and memory before anything is refused.
    #[config(env = "KNOTMIRROR_GIT_WORKERS_PER_CORE", default = 1.5)]
    pub git_workers_per_core: f64,
}

// TODO: share codes with bobbin

#[derive(Debug, thiserror::Error)]
pub enum BindParseError {
    #[error("KNOTMIRROR_BIND must list at least one address")]
    Empty,
    #[error("invalid bind entry `{0}`: {1}")]
    Invalid(String, std::net::AddrParseError),
}

fn parse_optional_binds(raw: &str) -> Result<Vec<SocketAddr>, BindParseError> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| SocketAddr::from_str(s).map_err(|e| BindParseError::Invalid(s.to_owned(), e)))
        .collect()
}

fn parse_binds(raw: &str) -> Result<Vec<SocketAddr>, BindParseError> {
    let addrs = parse_optional_binds(raw)?;
    if addrs.is_empty() {
        return Err(BindParseError::Empty);
    }
    Ok(addrs)
}

#[derive(Debug, Config)]
pub struct RepoConfig {
    #[config(env = "KNOTMIRROR_SCAN_PATH")]
    pub scan_path: PathBuf,

    /// where repos only some viewers may read are kept. it must not be inside `scan_path`
    /// or contain it. unset means the mirror holds and serves no such repos
    #[config(env = "KNOTMIRROR_PRIVATE_PATH")]
    pub private_path: Option<PathBuf>,

    /// Largest blob getBlob will serve. gix cannot stream objects, so this bounds how much
    /// a single request reads into memory.
    #[config(env = "KNOTMIRROR_MAX_BLOB_BYTES", default = 26_214_400)]
    pub max_blob_bytes: u64,

    #[config(env = "KNOTMIRROR_MAX_ARCHIVE_BYTES", default = 1_073_741_824)]
    pub max_archive_bytes: u64,
}

#[derive(Debug, Config)]
pub struct GitConfig {
    /// Unencrypted OpenSSH private key file to sign the commits written by knotmirror.
    /// Unset leaves them unsigned.
    #[config(env = "KNOTMIRROR_COMMIT_SIGNING_KEY_PATH")]
    pub commit_signing_key_path: Option<PathBuf>,
}

#[derive(Debug, Config)]
pub struct ServiceAuthConfig {
    /// This service's own DID, e.g. `did:web:mirror.tangled.network`.
    #[config(env = "KNOTMIRROR_SERVICE_DID")]
    pub did: Did,

    /// multibase secp256k1 private key (`z...`) for outgoing service auth and `/.well-known/did.json`.
    /// needed to call deliberi.
    #[config(env = "KNOTMIRROR_SERVICE_PRIVATE_KEY")]
    pub private_key: Option<String>,
}

#[derive(Debug, Config)]
pub struct DeliberiConfig {
    /// deliberi base url for verified emails. unset counts only commits whose committer email is the did.
    #[config(env = "KNOTMIRROR_DELIBERI_URL")]
    pub url: Option<knotmirror_types::OpsEndpoint>,

    /// audience of the service auth sent to deliberi.
    #[config(env = "KNOTMIRROR_DELIBERI_DID")]
    pub did: Option<Did>,
}

#[derive(Debug, Config)]
pub struct ProxyConfig {
    /// services that reach private repos through the mirror. each has a `did`, the methods it
    /// may call (`lxm`). instances register for notices with `org.tangled.space.registerNotify`.
    ///
    /// ```toml
    /// { did = "did:web:bobbin.example", lxm = ["org.tangled.space.listSpaces"] }
    /// ```
    ///
    /// the env var takes the same list as json. needs `service_auth.private_key`.
    #[config(env = "KNOTMIRROR_PROXY_SERVICES", parse_env = parse_services, default = [])]
    pub services: Vec<knotmirror_types::ProxiedService>,

    /// this instance's https base url registered with knots and published in its did document
    #[config(env = "KNOTMIRROR_PROXY_ENDPOINT")]
    pub endpoint: Option<url::Url>,
}

fn parse_services(raw: &str) -> Result<Vec<knotmirror_types::ProxiedService>, serde_json::Error> {
    serde_json::from_str(raw)
}

#[derive(Debug, Config)]
pub struct IdentityConfig {
    #[config(env = "KNOTMIRROR_PLC_URL", default = "https://plc.directory")]
    pub plc_url: String,
}

#[derive(Debug, Config)]
pub struct RedisConfig {
    #[config(env = "KNOTMIRROR_REDIS_URL")]
    pub url: Option<String>,
}

#[derive(Debug, Config)]
pub struct KnotConfig {
    /// Allow knot endpoints on private or loopback addresses.
    #[config(env = "KNOTMIRROR_KNOT_ALLOW_PRIVATE", default = false)]
    pub allow_private: bool,

    /// Require https on knot endpoints.
    #[config(env = "KNOTMIRROR_KNOT_REQUIRE_HTTPS", default = true)]
    pub require_https: bool,
}

#[derive(Debug, Config)]
pub struct LogConfig {
    /// `tracing-subscriber` env-filter directive, e.g. `knotmirror_xrpc=debug,info`.
    #[config(env = "KNOTMIRROR_LOG", default = "info")]
    pub filter: String,

    /// Full OTLP/HTTP endpoint logs are exported to, e.g.
    /// `http://prometheus:3100/otlp/v1/logs`. Empty disables log export.
    #[config(env = "KNOTMIRROR_LOG_ENDPOINT", default = "")]
    pub endpoint: String,

    /// `service.name` carried by exported logs
    #[config(env = "KNOTMIRROR_LOG_SERVICE_NAME", default = "gitmirror")]
    pub service_name: String,
}

#[derive(Debug, Config)]
pub struct DatabaseConfig {
    /// Postgres connection string, e.g. `postgres://user:pass@host/gitmirror`.
    #[config(env = "KNOTMIRROR_DATABASE_URL")]
    pub url: String,

    #[config(env = "KNOTMIRROR_DATABASE_MAX_CONNECTIONS", default = 16)]
    pub max_connections: u32,
}

#[derive(Debug, Config)]
pub struct IngestConfig {
    /// Base URL of the hydrant instance - the cursor-replayable /stream lives
    /// under this. Use `ws://` or `wss://` - `http://` and `https://`
    /// are rewritten to the corresponding ws scheme at connection time!
    #[config(env = "KNOTMIRROR_HYDRANT_URL", default = "http://127.0.0.1:3000")]
    pub hydrant_url: url::Url,

    /// Seconds between cursor checkpoints for stretches of events that touched no row.
    #[config(env = "KNOTMIRROR_CHECKPOINT_INTERVAL_SECS", default = 10)]
    pub checkpoint_interval_secs: u64,
}

#[derive(Debug, Config)]
pub struct SyncConfig {
    /// How many repositories may be fetched at once.
    #[config(env = "KNOTMIRROR_SYNC_CONCURRENCY", default = 8)]
    pub concurrency: usize,

    /// How many of those may target the same knot, so one slow host cannot take every slot.
    #[config(env = "KNOTMIRROR_SYNC_PER_KNOT_CONCURRENCY", default = 4)]
    pub per_knot_concurrency: usize,

    /// Seconds the sync worker waits before rescanning the queue when it found nothing to do.
    /// Also the resolution at which a repo's `retry_after` comes due.
    #[config(env = "KNOTMIRROR_SYNC_POLL_INTERVAL_SECS", default = 5)]
    pub poll_interval_secs: u64,
}

#[derive(Debug, Config)]
pub struct IndexConfig {
    /// How many repositories may be indexed at once.
    #[config(env = "KNOTMIRROR_INDEX_CONCURRENCY", default = 4)]
    pub concurrency: usize,

    /// Seconds the index worker waits before rescanning the queue when it found nothing to do.
    #[config(env = "KNOTMIRROR_INDEX_POLL_INTERVAL_SECS", default = 5)]
    pub poll_interval_secs: u64,

    /// Seconds a language analysis may run before it stops and keeps what it counted so far.
    #[config(env = "KNOTMIRROR_INDEX_LANGS_TIMEOUT_SECS", default = 60)]
    pub langs_timeout_secs: u64,
}

#[derive(Debug, Config)]
pub struct MaintenanceConfig {
    #[config(env = "KNOTMIRROR_MAINTENANCE_ENABLED", default = true)]
    pub enabled: bool,

    /// Seconds between maintenance sweeps. The first sweep runs one interval after startup.
    #[config(env = "KNOTMIRROR_MAINTENANCE_INTERVAL_SECS", default = 21600)]
    pub interval_secs: u64,

    /// Repos whose reachable set exceeds this many objects are not repacked.
    #[config(
        env = "KNOTMIRROR_MAINTENANCE_REPACK_MAX_OBJECTS",
        default = 16_000_000
    )]
    pub repack_max_objects: u64,

    #[config(env = "KNOTMIRROR_MAINTENANCE_REPACK_GEOMETRIC_FACTOR", default = 2)]
    pub repack_geometric_factor: u64,

    /// Seconds an unreachable object is kept before it is pruned.
    #[config(env = "KNOTMIRROR_MAINTENANCE_PRUNE_GRACE_SECS", default = 1_209_600)]
    pub prune_grace_secs: u64,

    #[config(env = "KNOTMIRROR_MAINTENANCE_COMMIT_GRAPH", default = true)]
    pub commit_graph: bool,

    #[config(env = "KNOTMIRROR_MAINTENANCE_MULTI_PACK_INDEX", default = true)]
    pub multi_pack_index: bool,

    #[config(env = "KNOTMIRROR_MAINTENANCE_BITMAP", default = false)]
    pub bitmap: bool,
}

pub fn load(path: Option<&PathBuf>) -> anyhow::Result<MirrorConfig> {
    let mut builder = MirrorConfig::builder().env();
    if let Some(p) = path {
        builder = builder.file(p);
    }
    let cfg: MirrorConfig = builder
        .file(SYSTEM_CONFIG_PATH)
        .load()
        .context("load configuration")?;
    if let Some(private) = &cfg.repo.private_path {
        ensure_disjoint(&cfg.repo.scan_path, private)?;
    }
    Ok(cfg)
}

/// public workers walk `scan_path`. a private root inside it would be served as public.
/// a private root above it would let the public side reach the private repos
fn ensure_disjoint(scan_path: &Path, private_path: &Path) -> anyhow::Result<()> {
    let scan = resolve(scan_path).with_context(|| format!("resolve {}", scan_path.display()))?;
    let private =
        resolve(private_path).with_context(|| format!("resolve {}", private_path.display()))?;
    if private.starts_with(&scan) || scan.starts_with(&private) {
        anyhow::bail!(
            "KNOTMIRROR_PRIVATE_PATH {} must not be inside or contain KNOTMIRROR_SCAN_PATH {}",
            private_path.display(),
            scan_path.display()
        );
    }
    Ok(())
}

/// canonicalize fails on a missing path, which is why only the existing part gets resolved
fn resolve(path: &Path) -> std::io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let mut missing = Vec::new();
    let mut existing = path.as_path();
    loop {
        match existing.canonicalize() {
            Ok(mut resolved) => {
                resolved.extend(missing.iter().rev());
                return Ok(resolved);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                    return Err(e);
                };
                missing.push(name);
                existing = parent;
            }
            Err(e) => return Err(e),
        }
    }
}

pub fn template() -> String {
    confique::toml::template::<MirrorConfig>(confique::toml::FormatOptions::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_root_must_sit_beside_the_scan_path() {
        let dir = tempfile::tempdir().unwrap();
        let scan = dir.path().join("repos");
        std::fs::create_dir(&scan).unwrap();

        assert!(ensure_disjoint(&scan, &dir.path().join("private")).is_ok());
        assert!(ensure_disjoint(&scan, &dir.path().join("repos-private")).is_ok());
        assert!(ensure_disjoint(&scan, &scan.join("private")).is_err());
        assert!(ensure_disjoint(&scan, &scan).is_err());
        assert!(ensure_disjoint(&scan, dir.path()).is_err());
    }

    #[test]
    fn a_symlink_does_not_hide_the_overlap() {
        let dir = tempfile::tempdir().unwrap();
        let scan = dir.path().join("repos");
        std::fs::create_dir(&scan).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&scan, &link).unwrap();

        assert!(ensure_disjoint(&scan, &link.join("private")).is_err());
        assert!(ensure_disjoint(&link, &scan).is_err());
    }
}
