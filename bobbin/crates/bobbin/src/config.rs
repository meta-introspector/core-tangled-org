use std::collections::HashSet;
use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, anyhow};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as Base64;
use bobbin_knot_proxy::Scheme;
use bobbin_xrpc::{Cors, ViewerOrigins};
use confique::Config;
use jacquard_common::types::did::Did;
use serde::Deserialize;
use trusted_proxies::{ProxyNetError, TrustedProxies};
use url::Url;

const SYSTEM_CONFIG_PATH: &str = "/etc/bobbin/config.toml";
const ENV_PREFIX: &str = "BOBBIN_";

const KNOWN_KEYS: &[&str] = &[
    "server.binds",
    "server.shutdown_grace_secs",
    "server.debug_bind",
    "server.trusted_proxies",
    "server.cors_origins",
    "server.viewer_origins",
    "hydrant.url",
    "hydrant.start_cursor",
    "hydrant.chunks",
    "hydrant.http2",
    "ingest.parallelism",
    "ingest.idle_promote_min_events",
    "ingest.author_fill_concurrency",
    "ingest.author_fill_max_wait_secs",
    "ingest.author_held_docs_max",
    "ingest.validate",
    "backpressure.per_request_anon_bytes",
    "backpressure.adjust_interval_ms",
    "backpressure.relieve_below_ratio",
    "backpressure.tighten_above_ratio",
    "backpressure.reserved_index_bytes",
    "slingshot.url",
    "slingshot.http2",
    "service_auth.did",
    "service_auth.viewer_ttl_secs",
    "record_cache.lru_bytes",
    "search.heap_bytes",
    "codesearch.zoekt_url",
    "codesearch.zoekt_auth",
    "mirror.url",
    "mirror.did",
    "mirror.public_url",
    "pocket.url",
    "pocket.service_did",
    "moderation.labeler_did",
    "moderation.labeler_url",
    "log.format",
    "log.filter",
    "otlp.endpoint",
    "otlp.auth",
    "otlp.service_name",
    "posthog.api_key",
    "posthog.host",
    "posthog.environment",
    "private_sync.private_key",
    "private_sync.service_endpoint",
    "private_sync.notify_endpoint",
    "private_sync.notice_topic",
    "private_sync.plc_url",
    "private_sync.poll_secs",
    "private_sync.scheme",
    "private_sync.allow_private_hosts",
    "private_sync.require_https",
];
const KNOWN_ENVS: &[&str] = &[
    "BOBBIN_CONFIG",
    "BOBBIN_BIND",
    "BOBBIN_SHUTDOWN_GRACE_SECS",
    "BOBBIN_DEBUG_BIND",
    "BOBBIN_TRUSTED_PROXIES",
    "BOBBIN_CORS_ORIGINS",
    "BOBBIN_VIEWER_ORIGINS",
    "BOBBIN_HYDRANT_URL",
    "BOBBIN_START_CURSOR",
    "BOBBIN_HYDRANT_CHUNKS",
    "BOBBIN_HYDRANT_HTTP2",
    "BOBBIN_INGEST_PARALLELISM",
    "BOBBIN_INGEST_IDLE_PROMOTE_MIN_EVENTS",
    "BOBBIN_INGEST_AUTHOR_FILL_CONCURRENCY",
    "BOBBIN_INGEST_AUTHOR_FILL_MAX_WAIT_SECS",
    "BOBBIN_INGEST_AUTHOR_HELD_DOCS_MAX",
    "BOBBIN_INGEST_VALIDATE",
    "BOBBIN_BACKPRESSURE_PER_REQUEST_ANON_BYTES",
    "BOBBIN_BACKPRESSURE_ADJUST_INTERVAL_MS",
    "BOBBIN_BACKPRESSURE_RELIEVE_BELOW_RATIO",
    "BOBBIN_BACKPRESSURE_TIGHTEN_ABOVE_RATIO",
    "BOBBIN_BACKPRESSURE_RESERVED_INDEX_BYTES",
    "BOBBIN_SLINGSHOT_URL",
    "BOBBIN_SLINGSHOT_HTTP2",
    "BOBBIN_SERVICE_DID",
    "BOBBIN_VIEWER_TTL_SECS",
    "BOBBIN_RECORD_LRU_BYTES",
    "BOBBIN_SEARCH_HEAP_BYTES",
    "BOBBIN_CODESEARCH_ZOEKT_URL",
    "BOBBIN_CODESEARCH_ZOEKT_AUTH",
    "BOBBIN_MIRROR_URL",
    "BOBBIN_MIRROR_DID",
    "BOBBIN_MIRROR_PUBLIC_URL",
    "BOBBIN_POCKET_URL",
    "BOBBIN_POCKET_SERVICE_DID",
    "BOBBIN_MODERATION_LABELER_DID",
    "BOBBIN_MODERATION_LABELER_URL",
    "BOBBIN_LOG_FORMAT",
    "BOBBIN_LOG",
    "BOBBIN_OTLP_ENDPOINT",
    "BOBBIN_OTLP_AUTH",
    "BOBBIN_OTLP_SERVICE_NAME",
    "BOBBIN_POSTHOG_API_KEY",
    "BOBBIN_POSTHOG_HOST",
    "BOBBIN_POSTHOG_ENV",
    "BOBBIN_PRIVATE_SYNC_PRIVATE_KEY",
    "BOBBIN_PRIVATE_SYNC_SERVICE_ENDPOINT",
    "BOBBIN_PRIVATE_SYNC_NOTIFY_ENDPOINT",
    "BOBBIN_PRIVATE_SYNC_NOTICE_TOPIC",
    "BOBBIN_PRIVATE_SYNC_PLC_URL",
    "BOBBIN_PRIVATE_SYNC_POLL_SECS",
    "BOBBIN_PRIVATE_SYNC_SCHEME",
    "BOBBIN_PRIVATE_SYNC_ALLOW_PRIVATE_HOSTS",
    "BOBBIN_PRIVATE_SYNC_REQUIRE_HTTPS",
];
#[derive(Debug, Config)]
pub struct BobbinConfig {
    #[config(nested)]
    pub server: ServerConfig,

    #[config(nested)]
    pub hydrant: HydrantConfig,

    #[config(nested)]
    pub ingest: IngestConfig,

    #[config(nested)]
    pub backpressure: BackpressureConfig,

    #[config(nested)]
    pub slingshot: SlingshotConfig,

    #[config(nested)]
    pub private_sync: PrivateSyncConfig,

    #[config(nested)]
    pub service_auth: ServiceAuthConfig,
    #[config(nested)]
    pub record_cache: RecordCacheConfig,

    #[config(nested)]
    pub search: SearchConfig,

    #[config(nested)]
    pub codesearch: CodeSearchConfig,

    #[config(nested)]
    pub mirror: MirrorConfig,

    #[config(nested)]
    pub pocket: PocketConfig,

    #[config(nested)]
    pub moderation: ModerationConfig,

    #[config(nested)]
    pub log: LogConfig,

    #[config(nested)]
    pub otlp: OtlpConfig,

    #[config(nested)]
    pub posthog: PosthogConfig,
}

#[derive(Debug, Config)]
pub struct ServerConfig {
    /// Addresses the XRPC server listens on. When using as an env var, comma-separated.
    #[config(
        env = "BOBBIN_BIND",
        parse_env = parse_binds,
        default = ["127.0.0.1:8090", "[::1]:8090"]
    )]
    pub binds: Vec<SocketAddr>,

    /// The amount of time in seconds to allow in-flight requests to drain after sigterm
    /// before forcing the listener closed.
    #[config(env = "BOBBIN_SHUTDOWN_GRACE_SECS", default = 30)]
    pub shutdown_grace_secs: u64,

    /// Address for the `/debug/mem` and `/debug/heap` introspection endpoints,
    /// for example `127.0.0.1:8091`. Empty disables them so the debug surface is
    /// never reachable on the public listener. Bind to loopback only.
    #[config(env = "BOBBIN_DEBUG_BIND", default = "")]
    pub debug_bind: String,

    /// Reverse proxies in front of bobbin,
    /// each a bare IP address without a port or a CIDR block such as `173.245.48.0/20`.
    /// Bobbin will read the client address out of `x-forwarded-for`
    /// and forward that one address to the knot
    /// when a request arrives from a proxy on this list,
    /// so a knot that lists bobbin under its own `xrpc.trusted_proxies`
    /// can rate-limit per browser
    /// instead of pooling everyone bobbin serves into a single bucket.
    /// Bobbin will read the last 32 entries of the chain, at most.
    /// Leave empty when bobbin takes connections directly,
    /// since bobbin would otherwise believe a header any client can write.
    /// When using as an env var, comma-separated.
    #[config(
        env = "BOBBIN_TRUSTED_PROXIES",
        parse_env = trusted_proxies::comma_separated,
        default = []
    )]
    pub trusted_proxies: Vec<String>,

    /// Exact browser origins allowed to call XRPC, or `*` for every origin.
    /// Empty disables CORS. When using as an env var, comma-separated.
    #[config(env = "BOBBIN_CORS_ORIGINS", parse_env = Cors::parse_env, default = [])]
    pub cors_origins: Cors,

    /// Exact browser origins whose pages may sign their viewer in with bobbin's own cookie.
    /// Empty means no cookie ever counts. When using as an env var, comma-separated.
    #[config(env = "BOBBIN_VIEWER_ORIGINS", parse_env = ViewerOrigins::parse_env, default = [])]
    pub viewer_origins: ViewerOrigins,
}

impl ServerConfig {
    pub fn trusted_proxies(&self) -> Result<TrustedProxies, ProxyNetError> {
        TrustedProxies::parse(self.trusted_proxies.iter().map(String::as_str))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BindParseError {
    #[error("BOBBIN_BIND must list at least one address")]
    Empty,
    #[error("invalid bind entry `{0}`: {1}")]
    Invalid(String, std::net::AddrParseError),
}

fn parse_binds(raw: &str) -> Result<Vec<SocketAddr>, BindParseError> {
    let addrs: Vec<SocketAddr> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| SocketAddr::from_str(s).map_err(|e| BindParseError::Invalid(s.to_owned(), e)))
        .collect::<Result<_, _>>()?;
    if addrs.is_empty() {
        return Err(BindParseError::Empty);
    }
    Ok(addrs)
}

#[derive(Debug, Config)]
pub struct HydrantConfig {
    /// Base URL of the hydrant instance - the cursor-replayable /stream lives
    /// under this. Use `ws://` or `wss://` - `http://` and `https://`
    /// are rewritten to the corresponding ws scheme at connection time!
    #[config(env = "BOBBIN_HYDRANT_URL", default = "http://127.0.0.1:13010")]
    pub url: Url,

    /// The cursor to request on first connect. Reconnects ignore this and resume
    /// strictly after the last cursor seen internally.
    #[config(env = "BOBBIN_START_CURSOR", default = 0)]
    pub start_cursor: u64,

    /// cold start loads hydrant's sealed /stream chunks, or replays /stream from 0 when there are none
    #[config(env = "BOBBIN_HYDRANT_CHUNKS", default = true)]
    pub chunks: bool,

    /// plaintext http2 for hydrant's http calls. every call fails against a server that only speaks http1
    #[config(env = "BOBBIN_HYDRANT_HTTP2", default = false)]
    pub http2: bool,
}

#[derive(Debug, Config)]
pub struct IngestConfig {
    /// Concurrent in-flight resolves during ingest. One slot per slingshot rtt.
    /// Default 16 sits at the measured throughput
    /// knee for cold replay against a healthy hydrant. The committer stays
    /// serial so that like, cursor and Spur allocation order are preserved.
    #[config(env = "BOBBIN_INGEST_PARALLELISM", default = 16)]
    pub parallelism: usize,

    /// Events processed before a quiet stream may promote coverage to ready.
    /// The invite listings will be `503 Warming` while a quiet stream is under
    /// said count.
    #[config(env = "BOBBIN_INGEST_IDLE_PROMOTE_MIN_EVENTS", default = 256)]
    pub idle_promote_min_events: u64,

    /// How many repos look up their ticket openers at once. A backfilled ticket
    /// only names its latest editor, so the mirror is the only way to learn who opened it.
    #[config(env = "BOBBIN_INGEST_AUTHOR_FILL_CONCURRENCY", default = 8)]
    pub author_fill_concurrency: usize,

    /// Seconds to keep retrying an unreachable mirror. A starting bobbin waits this
    /// long at most, then goes ready with each ticket's latest editor as its author.
    #[config(env = "BOBBIN_INGEST_AUTHOR_FILL_MAX_WAIT_SECS", default = 30)]
    pub author_fill_max_wait_secs: u64,

    /// How many search docs can wait for their ticket's opener. Past this cap they
    /// index under the latest editor, so a mirror outage can't use unbounded memory.
    #[config(env = "BOBBIN_INGEST_AUTHOR_HELD_DOCS_MAX", default = 20_000)]
    pub author_held_docs_max: usize,

    /// What to do with a record past its lexicon's limits: `enforce` rejects it,
    /// `log` indexes it and warns, `off` doesn't check. `log` shows what `enforce`
    /// would drop before turning it on.
    #[config(env = "BOBBIN_INGEST_VALIDATE", default = "enforce")]
    pub validate: String,
}

#[derive(Debug, Config)]
pub struct BackpressureConfig {
    /// Estimated peak transient anonymous bytes a single hydrating request holds:
    /// roughly the page of decoded records plus its serialized copy. Combined with
    /// the detected cgroup memory limit to size the in-flight cap on heavy
    /// endpoints. Has no effect when no cgroup memory limit is present, the heavy
    /// path stays unbounded exactly as before.
    #[config(
        env = "BOBBIN_BACKPRESSURE_PER_REQUEST_ANON_BYTES",
        default = 2_097_152
    )]
    pub per_request_anon_bytes: u64,

    /// How often the adaptive watcher samples memory.current/memory.max and
    /// adjusts the in-flight cap. Ignored when no cgroup memory limit is present.
    #[config(env = "BOBBIN_BACKPRESSURE_ADJUST_INTERVAL_MS", default = 500)]
    pub adjust_interval_ms: u64,

    /// memory.current/memory.max ratio below which the watcher additively raises
    /// the in-flight cap back toward its ceiling. Sits below the memory.high
    /// throttle band so the kernel, not this loop, handles mild pressure.
    #[config(env = "BOBBIN_BACKPRESSURE_RELIEVE_BELOW_RATIO", default = 0.85)]
    pub relieve_below_ratio: f64,

    /// memory.current/memory.max ratio above which the watcher multiplicatively
    /// cuts the in-flight cap and purges jemalloc arenas. Set above the memory.high
    /// watermark so this loop acts as the anti-OOM backstop, not a duplicate throttle.
    #[config(env = "BOBBIN_BACKPRESSURE_TIGHTEN_ABOVE_RATIO", default = 0.92)]
    pub tighten_above_ratio: f64,

    /// Bytes held back for the edge index, state indexes, and other derived
    /// state that grows after startup. Folded into the heavy-request reserve so
    /// the static in-flight cap leaves the index room to fill. Has no effect when
    /// no cgroup memory limit is present.
    #[config(env = "BOBBIN_BACKPRESSURE_RESERVED_INDEX_BYTES", default = 67_108_864)]
    pub reserved_index_bytes: u64,
}

#[derive(Debug, Config)]
pub struct SlingshotConfig {
    /// Base URL of a slingshot instance. Used for record bodies and identity.
    #[config(env = "BOBBIN_SLINGSHOT_URL", default = "http://127.0.0.1:13011")]
    pub url: Url,

    /// plaintext http2 for slingshot's http calls. every call fails against a server that only speaks http1
    #[config(env = "BOBBIN_SLINGSHOT_HTTP2", default = false)]
    pub http2: bool,
}

#[derive(Debug, Config)]
pub struct ServiceAuthConfig {
    #[config(env = "BOBBIN_SERVICE_DID")]
    pub did: Did,

    /// How long a viewer token stays valid, from `org.tangled.temp.viewer.createToken` or
    /// as the `org.tangled.temp.viewer.createSession` cookie.
    #[config(env = "BOBBIN_VIEWER_TTL_SECS", default = 604_800)]
    pub viewer_ttl_secs: u64,
}

#[derive(Debug, Config)]
pub struct RecordCacheConfig {
    /// record cache budget counts entry overhead, uri, cid, and stored payload
    #[config(env = "BOBBIN_RECORD_LRU_BYTES", default = 67_108_864)]
    pub lru_bytes: u64,
}

#[derive(Debug, Config)]
pub struct SearchConfig {
    /// The heap size in bytes for the in-mem tantivy writer. Larger values
    /// trade RAM for fewer segment merges - the index itself lives in
    /// `RamDirectory` and is rebuilt from hydrant replay on every restart.
    #[config(env = "BOBBIN_SEARCH_HEAP_BYTES", default = 20_000_000)]
    pub heap_bytes: u64,
}

#[derive(Debug, Config)]
pub struct CodeSearchConfig {
    /// Origin of a zoekt-webserver with its JSON api enabled.
    /// Unset disables `org.tangled.temp.search.searchCode`.
    #[config(env = "BOBBIN_CODESEARCH_ZOEKT_URL")]
    pub zoekt_url: Option<Url>,

    /// basic auth credentials in `user:pass` format for the zoekt origin.
    /// unset sends requests without authorization.
    #[config(env = "BOBBIN_CODESEARCH_ZOEKT_AUTH")]
    pub zoekt_auth: Option<BasicAuth>,
}

#[derive(Debug, Config)]
pub struct MirrorConfig {
    /// Origin of the knotmirror XRPC server.
    #[config(env = "BOBBIN_MIRROR_URL")]
    pub url: Option<Url>,
    /// did the mirror signs as. with it and `url` set, private sync reads knots through the
    /// mirror and follows the knot notices it passes on instead of polling. knots then only need
    /// to allow the mirror.
    #[config(env = "BOBBIN_MIRROR_DID")]
    pub did: Option<Did>,
    /// Origin browsers reach the mirror by redirection.
    /// Unset uses `url`, so set it when `url` is an internal address.
    #[config(env = "BOBBIN_MIRROR_PUBLIC_URL")]
    pub public_url: Option<Url>,
}

#[derive(Debug, Config)]
pub struct PocketConfig {
    /// pocket url for preferences and private repo declarations. unset answers 501 on
    /// `com.bad-example.pocket.*` and leaves every private repo unreadable.
    #[config(env = "BOBBIN_POCKET_URL")]
    pub url: Option<Url>,

    /// did pocket keeps the web's records under, the web's `POCKET_SERVICE_DID`.
    /// declarations written for any other did are never found.
    #[config(env = "BOBBIN_POCKET_SERVICE_DID", default = "did:web:tangled.org")]
    pub service_did: Did,
}

#[derive(Debug, Config)]
pub struct ModerationConfig {
    /// DID of the labeler whose moderation decisions bobbin ingests. It is
    /// trusted as configured, so label signatures aren't verified.
    #[config(env = "BOBBIN_MODERATION_LABELER_DID")]
    pub labeler_did: Option<Did>,

    /// Origin of the labeler service (ozone).
    #[config(env = "BOBBIN_MODERATION_LABELER_URL")]
    pub labeler_url: Option<Url>,
}

#[derive(Debug, Config)]
pub struct PrivateSyncConfig {
    /// Multibase secp256k1 key which is used for direct-indexing requests. Having this unset will mean that private sync isn't enabled.
    #[config(env = "BOBBIN_PRIVATE_SYNC_PRIVATE_KEY")]
    pub private_key: Option<String>,

    /// the public base url in bobbin's did doc, the same for every instance.
    #[config(env = "BOBBIN_PRIVATE_SYNC_SERVICE_ENDPOINT")]
    pub service_endpoint: Option<Url>,

    /// where the mirror reaches this instance. defaults to `service_endpoint`.
    #[config(env = "BOBBIN_PRIVATE_SYNC_NOTIFY_ENDPOINT")]
    pub notify_endpoint: Option<Url>,

    /// Google Pub/Sub topic (`projects/<project>/topics/<topic>`) that shares mirror notices between instances. Leave unset when bobbin runs as a single instance.
    #[config(env = "BOBBIN_PRIVATE_SYNC_NOTICE_TOPIC")]
    pub notice_topic: Option<String>,

    /// PLC directory used to resolve private repo DIDs.
    #[config(
        env = "BOBBIN_PRIVATE_SYNC_PLC_URL",
        default = "https://plc.directory/"
    )]
    pub plc_url: Url,

    /// Number of seconds that we wait between poll requests. Unused when `mirror.did` is set.
    #[config(env = "BOBBIN_PRIVATE_SYNC_POLL_SECS", default = 60)]
    pub poll_secs: u64,

    /// Scheme for knots from listHosts; `http` only makes sense on localinfra.
    /// For local dev set to `http`, otherwise `https`.
    #[config(env = "BOBBIN_PRIVATE_SYNC_SCHEME", default = "https")]
    pub scheme: Scheme,

    /// For localinfra; allows knots and did:web issuers on private hosts.
    #[config(env = "BOBBIN_PRIVATE_SYNC_ALLOW_PRIVATE_HOSTS", default = false)]
    pub allow_private_hosts: bool,

    /// For local dev.
    #[config(env = "BOBBIN_PRIVATE_SYNC_REQUIRE_HTTPS", default = true)]
    pub require_https: bool,
}

impl PrivateSyncConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.scheme == Scheme::Http && self.require_https {
            return Err(
                "private_sync.scheme is http but private_sync.require_https is on. Broken situation which rejects all knots, right?"
                    .into(),
            );
        }
        if self.poll_secs == 0 {
            return Err("private_sync.poll_secs must be at least 1 second".into());
        }
        Ok(())
    }
}

pub enum Moderation {
    Off,
    Labeler { did: Did, url: Url },
}

#[derive(Debug, thiserror::Error)]
pub enum ModerationConfigError {
    #[error("moderation.labeler_did is set without moderation.labeler_url")]
    MissingUrl,
    #[error("moderation.labeler_url is set without moderation.labeler_did")]
    MissingDid,
}

impl ModerationConfig {
    pub fn labeler(&self) -> Result<Moderation, ModerationConfigError> {
        match (&self.labeler_did, &self.labeler_url) {
            (Some(did), Some(url)) => Ok(Moderation::Labeler {
                did: did.clone(),
                url: url.clone(),
            }),
            (None, None) => Ok(Moderation::Off),
            (Some(_), None) => Err(ModerationConfigError::MissingUrl),
            (None, Some(_)) => Err(ModerationConfigError::MissingDid),
        }
    }
}

#[derive(Debug, Config)]
pub struct PosthogConfig {
    /// project api key for posthog analytics.
    /// empty disables analytics export.
    #[config(env = "BOBBIN_POSTHOG_API_KEY", default = "")]
    pub api_key: String,

    /// ingestion host for posthog events.
    #[config(env = "BOBBIN_POSTHOG_HOST", default = "https://eu.i.posthog.com")]
    pub host: Url,

    /// environment tag attached to exported posthog events.
    #[config(env = "BOBBIN_POSTHOG_ENV", default = "dev")]
    pub environment: String,
}

#[derive(Debug, Config)]
pub struct LogConfig {
    /// Log emitter format. `text` produces human-readable output for local
    /// development. `json` emits one structured object per line for log
    /// shippers in production.
    #[config(env = "BOBBIN_LOG_FORMAT", default = "text")]
    pub format: String,

    /// `tracing-subscriber` env-filter directive. Defaults to `info` across
    /// every span - override with `BOBBIN_LOG=bobbin_xrpc=debug,info` etc.
    #[config(env = "BOBBIN_LOG", default = "info")]
    pub filter: String,
}

#[derive(Debug, Config)]
pub struct OtlpConfig {
    /// base url of an otlp/http collector for logs and metrics.
    /// unset disables opentelemetry export.
    #[config(env = "BOBBIN_OTLP_ENDPOINT")]
    pub endpoint: Option<Url>,

    /// basic auth credentials in `user:pass` format for the collector.
    /// unset sends requests without authorization.
    #[config(env = "BOBBIN_OTLP_AUTH")]
    pub auth: Option<BasicAuth>,

    /// service name reported in otlp resource attributes.
    #[config(
        env = "BOBBIN_OTLP_SERVICE_NAME",
        default = "bobbin",
        validate = non_empty
    )]
    pub service_name: String,
}

/// `user:pass` credentials, held as the `Authorization` header value they encode to.
#[derive(Deserialize)]
#[serde(try_from = "String")]
pub struct BasicAuth(String);

impl TryFrom<String> for BasicAuth {
    type Error = &'static str;

    fn try_from(credentials: String) -> Result<Self, Self::Error> {
        match credentials.split_once(':') {
            Some((user, _)) if !user.is_empty() => {
                Ok(Self(format!("Basic {}", Base64.encode(credentials))))
            }
            _ => Err("credentials must be `user:pass`"),
        }
    }
}

impl fmt::Debug for BasicAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BasicAuth(<redacted>)")
    }
}

impl BasicAuth {
    pub fn authorization(&self) -> &str {
        &self.0
    }
}

#[allow(clippy::ptr_arg)]
fn non_empty(s: &String) -> Result<(), &'static str> {
    if s.is_empty() {
        Err("must not be empty")
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogFormat {
    Text,
    Json,
}

impl std::str::FromStr for LogFormat {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            other => Err(format!(
                "log format must be `text` or `json`, got `{other}`"
            )),
        }
    }
}

pub fn load(path: Option<&PathBuf>) -> anyhow::Result<BobbinConfig> {
    check_envs(std::env::vars().map(|(k, _)| k));
    if let Some(p) = path {
        check_keys(p)?;
    }
    check_keys(Path::new(SYSTEM_CONFIG_PATH))?;
    let mut builder = BobbinConfig::builder().env();
    if let Some(p) = path {
        builder = builder.file(p);
    }
    let config = builder
        .file(SYSTEM_CONFIG_PATH)
        .load()
        .context("load configuration")?;
    config
        .server
        .trusted_proxies()
        .context("server.trusted_proxies takes a bare IP address or a CIDR block")?;
    Ok(config)
}

pub fn template() -> String {
    confique::toml::template::<BobbinConfig>(confique::toml::FormatOptions::default())
}

fn check_keys(path: &Path) -> anyhow::Result<()> {
    let bytes = match std::fs::read_to_string(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(anyhow!("read {}: {e}", path.display())),
    };
    let value: toml::Value =
        toml::from_str(&bytes).map_err(|e| anyhow!("parse {}: {e}", path.display()))?;
    let known: HashSet<&str> = KNOWN_KEYS.iter().copied().collect();
    let unknown: Vec<String> = collect_paths(&value, "")
        .into_iter()
        .filter(|p| !known.contains(p.as_str()))
        .collect();
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(anyhow!(
            "unknown keys in {}: {}\nrun `bobbin config-template` for the canonical schema",
            path.display(),
            unknown.join(", "),
        ))
    }
}

fn check_envs<I, S>(iter: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let known: HashSet<&str> = KNOWN_ENVS.iter().copied().collect();
    let mut unknown: Vec<String> = iter
        .into_iter()
        .filter_map(|var| {
            let var = var.as_ref();
            (var.starts_with(ENV_PREFIX) && !known.contains(var)).then(|| var.to_owned())
        })
        .collect();
    unknown.sort();
    unknown.dedup();
    if !unknown.is_empty() {
        eprintln!(
            "warning: unknown {ENV_PREFIX}* environment variables: {}\nrun `bobbin config-template` for the canonical schema",
            unknown.join(", "),
        );
    }
    unknown
}

fn collect_paths(value: &toml::Value, prefix: &str) -> Vec<String> {
    match value {
        toml::Value::Table(table) => table
            .iter()
            .flat_map(|(key, child)| {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                match child {
                    toml::Value::Table(_) => collect_paths(child, &path),
                    _ => vec![path],
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
fn template_paths(template: &str) -> Vec<String> {
    template
        .lines()
        .scan(String::new(), |section, line| {
            let trimmed = line.trim_start();
            if let Some(name) = trimmed
                .strip_prefix('[')
                .and_then(|rest| rest.trim_end().strip_suffix(']'))
            {
                *section = name.to_owned();
                return Some(None);
            }
            let path = trimmed
                .strip_prefix('#')
                .and_then(|rest| rest.split_once('='))
                .map(|(key, _)| key.trim())
                .filter(|key| {
                    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                })
                .map(|key| format!("{section}.{key}"));
            Some(path)
        })
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bobbin-config-test-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, body).unwrap();
        path
    }

    fn private_sync(scheme: Scheme, require_https: bool, poll_secs: u64) -> PrivateSyncConfig {
        PrivateSyncConfig {
            private_key: None,
            service_endpoint: None,
            notify_endpoint: None,
            notice_topic: None,
            plc_url: Url::parse("https://plc.directory/").unwrap(),
            poll_secs,
            scheme,
            allow_private_hosts: false,
            require_https,
        }
    }

    #[test]
    fn private_sync_config_shouldnt_allow_bad_combos() {
        assert!(private_sync(Scheme::Https, true, 60).validate().is_ok());
        assert!(private_sync(Scheme::Http, false, 1).validate().is_ok());
        assert!(private_sync(Scheme::Http, true, 60).validate().is_err());
        assert!(private_sync(Scheme::Https, true, 0).validate().is_err());
    }

    #[test]
    fn private_sync_doesnt_allow_yet_unsupported_schemes() {
        let path = write("scheme-ftp", "[private_sync]\nscheme = \"ftp\"\n");
        assert!(load(Some(&path)).is_err());
    }

    #[test]
    fn cors_wildcard_cannot_mix_with_exact_origins() {
        assert!(matches!(Cors::parse_env(""), Ok(Cors::Off)));
        assert!(matches!(Cors::parse_env("*"), Ok(Cors::Any)));
        assert!(Cors::parse_env("*,https://x").is_err());
        assert!(Cors::parse_env("https://x,*").is_err());
    }

    #[test]
    fn basic_auth_is_validated_encoded_and_redacted() {
        let auth = BasicAuth::try_from("user:secretpass".to_owned()).unwrap();
        assert_eq!(auth.authorization(), "Basic dXNlcjpzZWNyZXRwYXNz");
        assert_eq!(format!("{auth:?}"), "BasicAuth(<redacted>)");
        assert!(BasicAuth::try_from("no-colon".to_owned()).is_err());
        assert!(BasicAuth::try_from(":pass".to_owned()).is_err());
    }

    #[test]
    fn known_keys_exactly_match_template_paths() {
        let template = template();
        let from_template: HashSet<String> = template_paths(&template).into_iter().collect();
        let known: HashSet<String> = KNOWN_KEYS.iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(
            from_template, known,
            "KNOWN_KEYS must equal the set of paths the confique template generates",
        );
    }

    #[test]
    fn template_paths_extracts_commented_leaf_assignments_under_each_section() {
        let raw = "[server]\n# Doc comment with = inside.\n#binds = [\"127.0.0.1:8090\"]\n#shutdown_grace_secs = 30\n\n[log]\n#format = \"text\"\n";
        let mut paths = template_paths(raw);
        paths.sort();
        assert_eq!(
            paths,
            vec![
                "log.format".to_owned(),
                "server.binds".to_owned(),
                "server.shutdown_grace_secs".to_owned(),
            ],
        );
    }

    #[test]
    fn unknown_section_rejected() {
        let path = write(
            "unknown_section",
            "[server]\nbinds = [\"127.0.0.1:9000\"]\n\n[mystery]\nfoo = 1\n",
        );
        let err = check_keys(&path).expect_err("must reject");
        assert!(err.to_string().contains("mystery.foo"), "got {err}");
    }

    #[test]
    fn unknown_field_rejected() {
        let path = write("typo", "[server]\nbidns = [\"127.0.0.1:9000\"]\n");
        let err = check_keys(&path).expect_err("must reject");
        assert!(err.to_string().contains("server.bidns"), "got {err}");
    }

    #[test]
    fn missing_file_passes_silently() {
        check_keys(Path::new("/definitely/does/not/exist.toml")).expect("no file is fine");
    }

    #[test]
    fn full_known_config_passes() {
        let path = write("ok", &template());
        check_keys(&path).expect("template must validate against itself");
    }

    #[test]
    fn known_envs_carry_the_env_prefix() {
        KNOWN_ENVS.iter().for_each(|name| {
            assert!(
                name.starts_with(ENV_PREFIX),
                "KNOWN_ENVS entry {name:?} must start with {ENV_PREFIX:?}"
            );
        });
    }

    #[test]
    fn known_envs_matches_every_env_attribute_this_crate_declares() {
        let known: HashSet<&str> = KNOWN_ENVS.iter().copied().collect();
        let declared: HashSet<&str> = [include_str!("config.rs"), include_str!("main.rs")]
            .into_iter()
            .flat_map(|source| {
                source
                    .split("env = \"")
                    .skip(1)
                    .filter_map(|rest| rest.split('"').next())
            })
            .collect();
        assert!(
            declared.contains("BOBBIN_BIND") && declared.contains("BOBBIN_CONFIG"),
            "the scan stopped matching config.rs or main.rs and every name in it would pass unchecked, since it came back with {declared:?}"
        );
        let missing: Vec<&&str> = declared.difference(&known).collect();
        assert!(
            missing.is_empty(),
            "confique reads {missing:?} but KNOWN_ENVS does not list them. Add them to KNOWN_ENVS"
        );
        let stale: Vec<&&str> = known.difference(&declared).collect();
        assert!(
            stale.is_empty(),
            "KNOWN_ENVS lists {stale:?}, which the fields stopped reading. Drop them, or check_envs will keep accepting a name that stopped meaning anything"
        );
    }

    #[test]
    fn retired_mirror_breaker_envs_only_warn() {
        let unknown = check_envs([
            "BOBBIN_MIRROR_BREAKER_THRESHOLD",
            "BOBBIN_MIRROR_BREAKER_COOLDOWN_SECS",
        ]);
        assert_eq!(
            unknown.len(),
            2,
            "a stale deploy still boots, with a warning"
        );
    }

    #[test]
    fn unknown_bobbin_env_warns() {
        let unknown = check_envs(["BOBBIN_BIDNS"]);
        assert_eq!(unknown, vec!["BOBBIN_BIDNS"]);
    }

    #[test]
    fn known_bobbin_env_passes() {
        let unknown = check_envs(["BOBBIN_BIND", "BOBBIN_LOG"]);
        assert!(unknown.is_empty());
    }

    #[test]
    fn non_bobbin_env_ignored() {
        let unknown = check_envs(["PATH", "HOME", "RUST_LOG"]);
        assert!(unknown.is_empty());
    }
}
