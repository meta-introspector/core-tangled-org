mod admin;
mod allocator;
mod doctor;

#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[allow(non_upper_case_globals)]
#[unsafe(export_name = "_rjem_malloc_conf")]
pub static malloc_conf: &[u8] =
    b"background_thread:true,retain:false,dirty_decay_ms:0,muzzy_decay_ms:0\0";

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::num::{NonZeroU32, NonZeroU64};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio_util::sync::CancellationToken;

use anyhow::Context;
use axum::Json;
use axum::response::Html;
use axum::routing::get;
use base64::Engine;
use clap::{Parser, Subcommand};
use knot_atproto::Atproto;
use knot_config::HomepageSource;
use knot_index::Index;
use knot_runtime::{Clock, HttpTransport, OsEntropy, ReqwestHttp, SystemClock};
use knot_secrets::{MasterKey, SealedStore};
use knot_types::{KnotHostname, KnotServiceUrl, ObjectCount};
use knot_xrpc::XrpcState;
use tower_http::services::ServeFile;

const MAINTENANCE_SHUTDOWN_DRAIN: Duration = Duration::from_secs(30);
const KEYFILL_SHUTDOWN_DRAIN: Duration = Duration::from_secs(10);
const SWEEPER_SHUTDOWN_DRAIN: Duration = Duration::from_secs(10);
const EDGE_SHUTDOWN_DRAIN: Duration = Duration::from_secs(40);
const REPO_INDEX_SAVE_INTERVAL_SECS: u64 = 300;
const SEQ_PERSIST_INTERVAL_SECS: u64 = 10;
const UNREADABLE_RETRY: Duration = Duration::from_secs(60);

// Let's see in practice if this needs some sorta auto-tune. For now KISS.
const CRAWL_RETRY_PAUSE: Duration = Duration::from_secs(30);
const EDGE_PROBE_PAUSE: Duration = Duration::from_millis(50);

const DEFAULT_HOMEPAGE: &str = include_str!("homepage.html");

struct IndexRepos(Arc<Index>);

impl knot_maintenance::RepoSource for IndexRepos {
    fn repos(&self) -> Vec<knot_types::RepoDid> {
        self.ready_repos().unwrap_or_default()
    }

    fn ready_repos(&self) -> Option<Vec<knot_types::RepoDid>> {
        self.0
            .hosted_repos()
            .inspect_err(|error| tracing::error!(%error, "maintenance skips this pass"))
            .ok()
    }
}

struct AtprotoDeclarationResolver<H, C> {
    atproto: Arc<Atproto<H, C>>,
    index: Arc<Index>,
}

impl<H: HttpTransport, C: Clock> knot_pack::DeclarationResolver
    for AtprotoDeclarationResolver<H, C>
{
    fn resolve(
        &self,
        owner: knot_types::OwnerRef,
        path: knot_types::ClonePath,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<knot_types::RepoDid>> + Send + '_>>
    {
        Box::pin(async move {
            let owner_did = match &owner {
                knot_types::OwnerRef::Did(did) => Some(did.clone()),
                knot_types::OwnerRef::Handle(handle) => self
                    .atproto
                    .resolve_handle_to_did(handle)
                    .await
                    .ok()
                    .map(Into::into),
            };
            let local = owner_did.and_then(|owner| {
                path.rkeys().find_map(|rkey| {
                    let slug = knot_types::RepoRkey::new(rkey.as_str().to_lowercase()).ok()?;
                    self.index.lookup_repo(&owner, &slug)
                })
            });
            if local.is_some() {
                return local;
            }
            self.atproto
                .try_find_declaration(&owner, &path)
                .await
                .ok()
                .flatten()
        })
    }
}

// nothing else reopens a repo the knot couldn't read, so its collaborators stay locked out
async fn retry_unreadable(index: Arc<Index>) {
    let mut tick = tokio::time::interval(UNREADABLE_RETRY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let index = Arc::clone(&index);
        let _ = tokio::task::spawn_blocking(move || index.retry_unreadable()).await;
    }
}

async fn materialize_surfaces<H: HttpTransport, C: Clock>(state: Arc<XrpcState<H, C>>) {
    let _ =
        tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state)).await;
}

fn persist_durable<H: HttpTransport, C: Clock>(state: &XrpcState<H, C>) {
    knot_xrpc::persist_seq(&state.firehose, &state.repos, &state.knot_did);
    knot_xrpc::persist_leases(&state.index, &state.repos, &state.knot_did, state.now());
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}

fn validate(config: &knot_config::Validated, config_only: bool) -> anyhow::Result<()> {
    if !config_only {
        config
            .verify_environment()
            .context("verify runtime environment")?;
    }
    println!("configuration is valid");
    Ok(())
}

fn keyfill_pace(config: &knot_config::KeyfillConfig) -> knot_keyfill::Pace {
    knot_keyfill::Pace {
        ttl: knot_index::KeyTtl::from_secs(config.ttl_secs),
        reprieve: knot_index::KeyReprieve::from_secs(
            config.reprieve_retry_secs,
            config.reprieve_budget_secs,
        ),
        ..knot_keyfill::Pace::default()
    }
}

#[derive(Parser)]
#[command(name = "knot")]
struct Cli {
    /// Path to a TOML config file. Environment variables override file values
    /// for any `KNOT_*` setting; `/etc/knot/config.toml` is consulted as a
    /// final fallback so distro packaging can drop a default in place.
    #[arg(short, long, global = true, value_name = "FILE", env = "KNOT_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

// Commands that run without a configuration.
#[derive(Subcommand)]
enum Command {
    /// Print a fully-commented TOML template to stdout. Use this to seed
    /// `config.toml` for a fresh deploy.
    ConfigTemplate,
    #[command(flatten)]
    Configured(ConfiguredCommand),
}

#[derive(Subcommand)]
enum ConfiguredCommand {
    /// Load and validate the configuration without starting the server.
    Validate {
        /// Skip runtime environment checks (paths, permissions) and only
        /// validate the configuration itself.
        #[arg(long)]
        config_only: bool,
    },
    /// Administer a running knot.
    Admin {
        #[command(subcommand)]
        command: admin::AdminCommand,
    },
    /// Diagnose the knot.
    Doctor,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
        .context("disable core dumps and ptrace attachment")?;

    let cli = Cli::parse();

    let command = match cli.command {
        Some(Command::ConfigTemplate) => {
            print!("{}", knot_config::template());
            return Ok(());
        }
        Some(Command::Configured(command)) => Some(command),
        None => None,
    };

    let config = knot_config::load(cli.config.as_deref()).context("load configuration")?;

    match command {
        None => serve(config).await,
        Some(ConfiguredCommand::Validate { config_only }) => validate(&config, config_only),
        Some(ConfiguredCommand::Admin { command }) => admin::run(&config, command).await,
        Some(ConfiguredCommand::Doctor) => doctor::run(&config).await,
    }
}

async fn serve(config: knot_config::Validated) -> anyhow::Result<()> {
    config
        .verify_environment()
        .context("verify runtime environment")?;
    init_tracing();
    run(config).await
}

async fn run(config: knot_config::Validated) -> anyhow::Result<()> {
    tracing::info!("!");
    tracing::info!("!");
    tracing::info!("!");
    tracing::info!("> If knot1 was so good then why isn't there a... ( ˶°ㅁ°)");
    tracing::info!("...");
    tracing::info!("Welcome to knot2!");
    tracing::info!("This code was made with love.");
    tracing::info!("Hachapuri is sho tasty, definitely worth a try. Better than pizza tbh.");
    tracing::info!("!");
    tracing::info!("!");
    tracing::info!("!");

    let resources = knot_resource::init(knot_resource::Ceilings {
        max_threads: match config.resources.max_threads {
            0 => None,
            n => Some(knot_resource::ThreadCount::new(n as usize)),
        },
        max_memory: match config.resources.max_memory_bytes {
            0 => None,
            n => Some(knot_resource::MemoryBudget::new(n)),
        },
    });
    tracing::info!(
        threads = resources.threads.get(),
        memory_bytes = resources.memory.map(knot_resource::MemoryBudget::get),
        memory_source = ?resources.memory_source,
        memory_high_bytes = resources
            .memory_high_bytes
            .map(knot_resource::MemoryHighBytes::get),
        "resource governor initialized"
    );
    allocator::install();

    let hostname = config.knot_hostname().clone();
    let knot_did = hostname.knot_did();
    let object_format = config.git.object_format;
    let default_branch = config.repo.default_branch.clone();
    let layout = knot_git::Layout::new(&config.repo.scan_path)
        .with_default_branch(default_branch)
        .with_object_format(object_format)
        .reserving_meta(&knot_did)
        .context("reserve meta-repo path")?;

    let swept = knot_pack::sweep_incoming(&config.repo.scan_path);
    if swept > 0 {
        tracing::info!(swept, "swept abandoned receive staging directories");
    }

    layout
        .bootstrap_meta(&knot_did)
        .context("bootstrap meta-repo")?;
    let meta_path = layout
        .meta_path(&knot_did)
        .context("resolve meta-repo path")?;

    let meta_repo =
        knot_git::Repo::open(&meta_path).context("open the meta-repo for the legacy ref sweep")?;
    let migrated = knot_upgrade::legacy_1_20::meta_refs(&meta_repo)
        .map_err(|error| anyhow::anyhow!(error))
        .context("migrate legacy sh.tangled cob refs in the meta-repo")?;
    if migrated > 0 {
        tracing::info!(
            migrated,
            "meta-repo cob refs renamed to org.tangled on boot"
        );
    }

    let knot_repo = knot_repo(&knot_did)?;

    let key_pace = keyfill_pace(&config.keyfill);
    let index_config = knot_index::IndexConfig {
        key_budget: knot_index::KeyBudget::from_mib(config.keyfill.key_budget_mib as usize),
        lease_ttl: knot_index::LeaseTtl::from_days(config.leases.ttl_days),
        lease_bounds: knot_index::LeaseBounds {
            min: knot_index::LeaseTtl::from_days(config.leases.min_days),
            max: knot_index::LeaseTtl::from_days(config.leases.max_days),
        },
        ..knot_index::IndexConfig::default()
    };
    let repos = knot_acl::Repos::new(layout.clone());

    {
        let layout = layout.clone();
        let swept = tokio::task::spawn_blocking(move || legacy_repo_refs(&layout))
            .await
            .context("join the legacy ref sweep")?;
        if swept > 0 {
            tracing::info!(swept, "legacy sh.tangled refs swept on boot");
        }
    }

    let http = ReqwestHttp::new(config.http_limits()).context("build outbound HTTP client")?;
    let git_http: Arc<dyn knot_runtime::HttpTransport> = Arc::new(
        ReqwestHttp::new(config.fork_http_limits()).context("build outbound git fetch client")?,
    );
    let atproto = Arc::new(Atproto::new(
        http,
        SystemClock,
        knot_did.clone(),
        knot_atproto::PlcDirectory::new(config.atproto.plc_directory.clone())
            .context("atproto.plc_directory isn't a valid PLC base URL")?,
        config
            .atproto
            .slingshot_enabled
            .then(|| knot_atproto::Slingshot::new(config.atproto.slingshot_endpoint.clone()))
            .transpose()
            .context("atproto.slingshot_endpoint isn't a valid slingshot base URL")?,
    ));
    let admins: BTreeSet<_> = config.server.admins.iter().cloned().collect();
    let indexers = config.indexers()?;
    if let Some(method) = indexers
        .iter()
        .flat_map(|indexer| indexer.lxm())
        .find(|method| !knot_xrpc::indexer_may_call(method.as_str()))
    {
        anyhow::bail!(
            "sync.indexers lists {method}, and an indexer may only be given read methods"
        );
    }
    let admission = config.acl.admission;
    let contribution_policy = config.repo.contribution_policy;
    let write_limits = knot_resource::RateLimit {
        burst: knot_xrpc::Burst::of(config.repo.write_burst)
            .context("repo.write_burst must be at least 1")?,
        refill: knot_xrpc::RefillMicros::of(config.repo.write_refill_ms.saturating_mul(1_000))
            .context("repo.write_refill_ms must be at least 1")?,
    };
    let social_budget = knot_resource::SocialBudgetBytes::new(config.social.repo_budget_bytes);
    let read_only = config.social.foster;
    let foster = if read_only {
        None
    } else {
        foster_pull(&config)?
    };
    let liar_hydrant = liar_pull(&config)?;
    let boot_width = config.social.foster_boot_width as usize;
    let sweep_width = config.atproto.plc_sweep_width as usize;
    let service_owner = config
        .server
        .admins
        .first()
        .cloned()
        .context("at least one admin is configured")?;

    let master_key = master_key(&config)?;
    if !config.secrets.sealed_key_file.exists() {
        tracing::info!(
            path = %config.secrets.sealed_key_file.display(),
            "the knot will seal a new signing identity, since it can't find a key store at this path"
        );
    }
    let secrets = Arc::new(
        SealedStore::open(
            &config.secrets.sealed_key_file,
            &master_key,
            Box::new(OsEntropy),
        )
        .context("open sealed key store")?,
    );
    if let Some(archive) = config.repo_signing_keys() {
        knot_xrpc::plc::ingest_legacy_keys(&secrets, &archive)
            .map_err(|error| anyhow::anyhow!(error.to_string()).context("sealing the migration per-repo signing keys"))
            .map(|count| {
                tracing::info!(count, path = %archive.display(), "sealed migrated per-repo signing keys")
            })?;
    }
    let knot_signing_key = secrets
        .ensure(&knot_did)
        .context("seal knot's own signing key")?;
    let migrated_repos = layout.repos().context("list hosted repos to migrate")?;
    let migrated_floor = knot_upgrade::startup(
        Arc::new(knot_upgrade::cob2::Cob2::new(
            secrets
                .signer(&knot_did)
                .context("the knot's signing key")?,
            meta_path.clone(),
        )),
        migrated_repos
            .iter()
            .map(|did| {
                layout
                    .repo_path(did)
                    .map(|git_dir| knot_upgrade::Target {
                        did: did.clone(),
                        git_dir,
                    })
            })
            .collect::<Result<_, _>>()
            .context("resolve the repo paths to migrate")?,
        knot_upgrade::Target {
            did: knot_repo.clone(),
            git_dir: meta_path.clone(),
        },
        config.migrate.width as usize,
    )
    .await
    .map_err(|error| anyhow::anyhow!(error))
    .context("migrate every repo to knot-cob2 before serving")?;
    let (index, repo_indexes) =
        Index::with_config(&knot_did, layout.clone(), index_config).split_repo_indexes();
    let repo_indexes = knot_acl::RepoIndexes::new(repo_indexes);
    let index = Arc::new(index);
    index.rebuild().context("rebuild index from meta-repo")?;
    tracing::info!("index ready");

    let warm = Arc::clone(&index);
    tokio::task::spawn_blocking(move || warm.warm_collaborators());
    tokio::spawn(retry_unreadable(Arc::clone(&index)));
    let warm = Arc::clone(&index);
    tokio::task::spawn_blocking(move || warm.warm_declarations());
    let appview_endpoint = config.server.appview_endpoint.clone();
    let knot_service_url = hostname.service_url();
    let did_document =
        knot_atproto::knot_did_document(&knot_did, &knot_signing_key, &knot_service_url);

    let http_addr = config.server.listen_addr;
    let listen_limits = knot_edge::ListenLimits::new(
        knot_edge::HeaderTimeout::from_millis(
            NonZeroU64::new(config.server.listen_header_timeout_ms)
                .context("server.listen_header_timeout_ms must be greater than zero")?,
        ),
        knot_edge::IdleTimeout::from_millis(
            NonZeroU64::new(config.server.listen_idle_timeout_ms)
                .context("server.listen_idle_timeout_ms must be greater than zero")?,
        ),
        NonZeroU32::new(config.server.listen_max_connections)
            .context("server.listen_max_connections must be greater than zero")?,
    );
    // A header name that doesn't parse will never match,
    // `ProxyTrust::client_peer` falls back to socket,
    // and every request in the world shares
    // the proxy's address + its one ratelimit bucket.
    // So... better to refuse to start.
    let trusted_proxy_header = config
        .xrpc
        .trusted_proxy_header
        .as_deref()
        .map(|header| axum::http::HeaderName::from_bytes(header.as_bytes()))
        .transpose()
        .context("xrpc.trusted_proxy_header isn't a valid HTTP header name")?;
    let proxy_trust = knot_types::ProxyTrust::new(trusted_proxy_header, config.trusted_proxies());
    if proxy_trust.trusts_any_peer() && !http_addr.ip().is_loopback() {
        tracing::warn!(
            bind = %http_addr,
            "xrpc.trusted_proxy_header is set without xrpc.trusted_proxies while the HTTP surface takes connections from off-host, so a client that reaches this knot without passing the proxy can forge the header and pick its own rate-limit bucket. List the proxy's address in xrpc.trusted_proxies."
        );
    }
    let edge_guards = knot_edge::EdgeGuards::new(
        knot_edge::RequestsPerSecond::new(
            NonZeroU32::new(config.server.listen_rate_limit_per_second)
                .context("server.listen_rate_limit_per_second must be greater than zero")?,
        ),
        knot_edge::BurstSize::new(
            NonZeroU32::new(config.server.listen_rate_limit_burst)
                .context("server.listen_rate_limit_burst must be greater than zero")?,
        ),
        knot_edge::MaxInflightRequests::new(
            NonZeroU32::new(config.server.listen_max_inflight_requests)
                .context("server.listen_max_inflight_requests must be greater than zero")?,
        ),
        knot_edge::RequestTimeout::from_millis(
            NonZeroU64::new(config.server.listen_request_timeout_ms)
                .context("server.listen_request_timeout_ms must be greater than zero")?,
        ),
        knot_edge::BodyInactivityTimeout::from_millis(
            NonZeroU64::new(config.server.listen_body_timeout_ms)
                .context("server.listen_body_timeout_ms must be greater than zero")?,
        ),
        knot_edge::WriteRequestTimeout::from_millis(
            NonZeroU64::new(config.server.listen_write_request_timeout_ms)
                .context("server.listen_write_request_timeout_ms must be greater than zero")?,
        ),
        proxy_trust.clone(),
    );
    let tls_setup = build_tls_setup(&config, &hostname).context("assemble TLS configuration")?;
    if config.tls.http3 && tls_setup.is_none() {
        tracing::warn!(
            "tls.http3 is set without any TLS certificate, so HTTP/3 won't start. Configure a static cert or ACME to serve h3."
        );
    }
    if tls_setup.is_none() && config.xrpc.trusted_proxy_header.is_none() {
        tracing::warn!(
            "running plaintext behind a reverse proxy without xrpc.trusted_proxy_header. Per-IP rate limiting will key on the proxy socket address, throttling all clients as one. Set xrpc.trusted_proxy_header to the header your proxy appends, and xrpc.trusted_proxies to the address it connects from."
        );
    }
    if config.tls.acme_enabled && http_addr.port() != 443 {
        tracing::warn!(
            listen_port = http_addr.port(),
            "ACME validation over TLS-ALPN-01 needs the certificate authority to reach this host on TCP 443. Map 443 to the listen port if it differs."
        );
    }
    if config.tls.acme_enabled && config.tls.acme_staging {
        tracing::warn!(
            "ACME is using the Let's Encrypt staging directory. Its certificates aren't browser-trusted. Unset tls.acme_staging for real certificates."
        );
    }
    let ssh_addr = config.server.ssh_listen_addr;
    let ssh_max_pack_bytes = config.server.ssh_max_pack_bytes as usize;
    let pack_limits = knot_pack::PackLimits {
        max_objects: ObjectCount::from(config.pack.max_objects),
        max_total_bytes: knot_pack::MaxTotalBytes::new(config.pack.max_total_bytes),
        ..knot_pack::PackLimits::default()
    };
    knot_pack::init_selection_limits(knot_pack::SelectionLimits {
        max_objects: ObjectCount::from(config.pack.selection_max_objects),
        time_budget: Duration::from_secs(config.pack.selection_time_budget_secs),
    });
    if !config.server.ssh_host_key_file.exists() {
        tracing::info!(
            path = %config.server.ssh_host_key_file.display(),
            "the knot will generate an ssh host key, since it can't find a key at this path. \
             Anyone who already has this knot's fingerprint cached will see it change"
        );
    }
    let host_key = knot_ssh::load_or_create_host_key(&config.server.ssh_host_key_file)
        .context("load or create SSH host key")?;

    let xrpc_limits = knot_xrpc::LimitConfig {
        rate: Some(knot_xrpc::RateLimit {
            burst: knot_xrpc::Burst::of(config.xrpc.preauth_burst)
                .context("xrpc.preauth_burst must be at least 1")?,
            refill: knot_xrpc::RefillMicros::of(
                config.xrpc.preauth_refill_ms.saturating_mul(1_000),
            )
            .context("xrpc.preauth_refill_ms must be at least 1")?,
        }),
        per_peer_inflight: Some(knot_xrpc::PerPeerInflight::new(
            config.xrpc.per_peer_inflight as usize,
        )),
        global_inflight: Some(knot_xrpc::GlobalInflight::new(
            config.xrpc.global_inflight as usize,
        )),
    };
    let byte_limits = knot_xrpc::ByteLimits {
        body: knot_xrpc::BodyLimit::new(config.xrpc.max_body_bytes as usize),
        patch: knot_xrpc::PatchLimit::new(config.xrpc.max_patch_bytes as usize),
        patch_decompressed: knot_xrpc::PatchDecompressedLimit::new(
            config.xrpc.max_patch_decompressed_bytes,
        ),
        response: knot_xrpc::ResponseLimit::new(config.xrpc.max_response_bytes as usize),
        archive: knot_xrpc::ArchiveLimit::new(config.xrpc.max_archive_bytes),
        fork_pack: knot_xrpc::ForkPackLimit::new(config.xrpc.fork_max_pack_bytes),
        import_pack: knot_xrpc::ImportPackLimit::new(config.xrpc.import_max_pack_bytes),
        pack: knot_xrpc::MaxWireBytes::new(ssh_max_pack_bytes),
    };
    let budgets = knot_xrpc::Budgets {
        tree_last_commit: knot_xrpc::TreeReadBudget::new(knot_xrpc::ReadBudget::Within(
            Duration::from_millis(config.xrpc.tree_last_commit_budget_ms),
        )),
        blob_last_commit: knot_xrpc::BlobReadBudget::new(knot_xrpc::ReadBudget::Within(
            Duration::from_millis(config.xrpc.blob_last_commit_budget_ms),
        )),
        languages: knot_xrpc::LanguagesReadBudget::new(knot_xrpc::ReadBudget::Within(
            Duration::from_millis(config.xrpc.languages_budget_ms),
        )),
    };
    let reservations = Arc::new(knot_xrpc::Reservations::new(
        knot_xrpc::ReservationTtl::new(config.xrpc.reservation_ttl_secs as i64),
        knot_xrpc::PerActorQuota::new(config.xrpc.per_actor_reservations as usize),
        knot_xrpc::GlobalQuota::new(config.xrpc.max_pending_reservations as usize),
    ));
    let replay_bounds = knot_events::ReplayBounds::new(
        knot_events::ReplayEvents::new(config.xrpc.events_replay_buffer as usize)
            .context("xrpc.events_replay_buffer must be greater than zero")?,
        knot_events::ReplayBytes::new(config.xrpc.events_replay_bytes as usize)
            .context("xrpc.events_replay_bytes must be greater than zero")?,
    );
    let firehose_floor = knot_git::Repo::open(&meta_path)
        .map(|meta| knot_xrpc::firehose_floor(&meta))
        .context("open the meta repo to seed the firehose seq floor")?;
    let firehose = Arc::new(
        knot_events::EventLog::new(SystemClock, replay_bounds)
            .with_frame_log(&meta_path.join("firehose"))
            .context("open the firehose frame log")?
            .with_boot_floor(firehose_floor),
    );
    if let Some(floor) = migrated_floor {
        firehose.raise_floor(floor);
        knot_xrpc::persist_seq(&firehose, &repos, &knot_did);
    }
    let subscriber_admission = Arc::new(knot_events::SubscriberAdmission::new(
        knot_events::GlobalSubscriberLimit::new(config.xrpc.events_max_subscribers as usize),
        knot_events::PerPeerSubscriberLimit::new(config.xrpc.events_max_per_peer as usize),
    ));

    let maintenance_enabled = config.maintenance.enabled;
    let maintenance_options = knot_maintenance::Options::from_config(&config.maintenance);
    let maintenance_interval = Duration::from_secs(config.maintenance.interval_secs);
    let maintenance_large_push =
        knot_maintenance::PushBytes::new(config.maintenance.large_push_bytes);

    let lfs_handle = knot_lfs::LfsHandle::open(
        knot_lfs::LfsStorePath::new(&config.lfs.store_path),
        knot_lfs::LfsSize::new(config.lfs.max_object_bytes),
        knot_lfs::FreeSpaceFloor::new(config.lfs.free_space_floor_bytes),
    )
    .inspect(|_| {
        tracing::info!(store = %config.lfs.store_path.display(), "git-lfs store opened");
    })
    .context("open LFS object store")?;
    let lfs_max_ssh_transfers = config.lfs.max_ssh_transfers as usize;
    let lfs_max_http_downloads = config.lfs.max_http_downloads as usize;
    let lfs_gc_grace = knot_maintenance::lfs_grace(
        knot_maintenance::GcGrace::from_secs(config.lfs.gc_grace_secs),
        knot_maintenance::ReflogRetention::from_secs(config.maintenance.reflog_expire_secs),
    );
    let lfs_gc_interval =
        knot_maintenance::SweepInterval::new(Duration::from_secs(config.lfs.gc_interval_secs));
    if !maintenance_enabled {
        tracing::warn!(
            "maintenance is disabled, so unreferenced LFS objects and attachments will accumulate with no garbage collection or orphan sweep."
        );
    }

    let pack_cache_config = knot_pack::CacheConfig {
        enabled: config.pack_cache.enabled,
        ttl: Duration::from_secs(config.pack_cache.ttl_secs),
        max_entry_bytes: knot_pack::MaxEntryBytes::new(config.pack_cache.max_entry_bytes as usize),
        max_total_bytes: knot_pack::MaxCacheBytes::new(
            knot_resource::pack_cache_bytes(config.pack_cache.max_total_bytes).get() as usize,
        ),
    };

    let homepage = config.homepage.source();
    let catalog = config.catalog();
    let legacy_admin = legacy_admin_secret(&config);
    let description = knot_xrpc::KnotDescription {
        links: knot_xrpc::Links {
            privacy_policy: config.links.privacy_policy.clone(),
            terms_of_service: config.links.terms_of_service.clone(),
        },
        contact: knot_xrpc::Contact {
            email: config.contact.email.clone(),
        },
    };
    let ssh_proxy_protocol_from = config.ssh_proxy_protocol_from();
    let foster_ack_skip_knot_service = config.social.foster_ack_skip_knot_service;
    let foster_ack_skip_origin_checks = config.social.foster_ack_skip_origin_checks;

    let outbox = knot_xrpc::Outbox::open(
        &meta_path,
        knot_xrpc::OutboxLimits {
            max_in_flight_per_spindle: config.xrpc.outbox_max_in_flight_per_spindle as usize,
            ..Default::default()
        },
    );
    let (maintenance_scheduler, maintenance_handle) = if maintenance_enabled {
        let (scheduler, handle) = knot_maintenance::Scheduler::new(
            layout.clone(),
            Arc::new(IndexRepos(Arc::clone(&index))),
            SystemClock,
            maintenance_options,
            maintenance_interval,
            maintenance_large_push,
            knot_maintenance::LfsGc::new(
                Arc::clone(&lfs_handle.store),
                lfs_gc_grace,
                lfs_gc_interval,
            ),
        );
        let scheduler = scheduler.with_attachment_roots(Arc::new(knot_xrpc::RepoAttachments::new(
            repos.clone(),
            repo_indexes.clone(),
        )));
        (Some(scheduler), handle)
    } else {
        (None, knot_maintenance::MaintenanceHandle::disabled())
    };

    let slots = knot_resource::Slots::for_machine();
    let (imports, import_jobs) = knot_xrpc::imports::ImportQueue::channel();
    let (notify, notices) = knot_xrpc::notify::NotifyQueue::channel();

    let ssh_base = knot_ssh::SshState::new(knot_ssh::SshConfig {
        repos: repos.clone(),
        index: Arc::clone(&index),
        atproto: Arc::clone(&atproto),
        hostname: hostname.clone(),
        appview: appview_endpoint.clone(),
        admins: admins.clone(),
        admission,
        max_pack_bytes: byte_limits.pack,
        archive_limit: byte_limits.archive,
        lfs: lfs_handle.clone(),
        lfs_max_transfers: lfs_max_ssh_transfers,
        max_inflight_per_peer: config.server.ssh_max_inflight_per_peer as usize,
    })
    .with_maintenance(maintenance_handle.clone())
    .with_limits(pack_limits)
    .with_slots(slots.clone())
    .with_key_ttl(key_pace.ttl)
    .with_proxy_protocol_from(ssh_proxy_protocol_from)
    .with_indexers(indexers.clone())
    .with_catalog(Arc::clone(&catalog))
    .with_read_only(read_only);
    let xrpc_state = Arc::new(XrpcState {
        repos: repos.clone(),
        index: Arc::clone(&index),
        repo_indexes,
        atproto: Arc::clone(&atproto),
        secrets,
        entropy: Arc::new(OsEntropy),
        invite_codes: Default::default(),
        admins,
        admission,
        contribution_policy,
        knot_did,
        knot_repo,
        knot_hostname: hostname,
        meta_path,
        knot_service_url,
        writes: Arc::new(knot_resource::SubjectLimiter::new(write_limits)),
        social_budget,
        limiter: Arc::new(knot_xrpc::PreAuthLimiter::with_config(xrpc_limits)),
        cob_locks: Arc::new(knot_xrpc::CobLocks::default()),
        reservations,
        proxy_trust,
        byte_limits,
        budgets,
        git_http,
        pack_limits,
        service_owner,
        legacy_admin_secret: legacy_admin.clone(),
        description,
        subscriber_admission,
        maintenance: maintenance_handle,
        appview: appview_endpoint,
        slots: slots.clone(),
        imports,
        handover_sessions: Arc::new(knot_xrpc::handover::HandoverSessions::default()),
        firehose,
        lfs: knot_xrpc::LfsWeb::new(
            knot_acl::Lfs::new(lfs_handle.clone()),
            lfs_max_http_downloads,
        ),
        catalog: Arc::clone(&catalog),
        rkeys: Default::default(),
        outbox,
        indexers,
        notify,
        read_only,
    });
    let ssh_state = Arc::new(
        ssh_base.with_ref_surface(Arc::new(knot_xrpc::RefProjection {
            state: Arc::clone(&xrpc_state),
        })),
    );
    let (maintenance_shutdown, maintenance_task) = maintenance_scheduler
        .map(|scheduler| {
            let (shutdown, rx) = tokio::sync::watch::channel(false);
            let task = tokio::spawn(scheduler.run(rx));
            tracing::info!(
                interval_secs = maintenance_interval.as_secs(),
                "maintenance scheduler running"
            );
            (shutdown, task)
        })
        .unzip();
    tokio::spawn(materialize_surfaces(Arc::clone(&xrpc_state)));
    let seq_state = Arc::clone(&xrpc_state);
    knot_xrpc::load_leases(
        &index,
        &seq_state.repos,
        &seq_state.knot_did,
        seq_state.now(),
    );
    let resolver = knot_pack::index_resolver(Arc::clone(&index));
    let receive_advertiser = knot_xrpc::receive_advertiser(Arc::clone(&xrpc_state));
    let declaration_resolver: Arc<dyn knot_pack::DeclarationResolver> =
        Arc::new(AtprotoDeclarationResolver {
            atproto: Arc::clone(&atproto),
            index: Arc::clone(&index),
        });
    let (write_routes, early_data_safe) = knot_pack::edge_routes(knot_pack::EdgeConfig {
        receive: Some(receive_advertiser),
        authenticator: Some(knot_xrpc::read_authenticator(Arc::clone(&xrpc_state))),
        declaration_resolver: Some(declaration_resolver),
        pack_slots: slots.pack.clone(),
        cache: pack_cache_config,
        catalog: Arc::clone(&catalog),
        hostname: xrpc_state.knot_hostname.clone(),
        archive_limit: byte_limits.archive,
        ..knot_pack::EdgeConfig::serving(repos, resolver, Arc::new(SystemClock))
    });
    let legacy_admin_routes = legacy_admin.as_ref().filter(|_| !read_only).map(|_| {
        tracing::warn!(
            route = knot_xrpc::legacy_admin::CREATE_INVITE_CODE_ROUTE,
            "serving the legacy basic-auth admin route"
        );
        knot_xrpc::legacy_admin::router(Arc::clone(&xrpc_state))
    });
    let foster_routes = legacy_admin.as_ref().map(|_| {
        tracing::warn!(
            route = knot_xrpc::foster::SEED_ROUTE,
            "serving the foster basic-auth seed route"
        );
        if liar_hydrant.is_none() {
            tracing::warn!(
                "social.foster_liar_hydrant_url is empty, so every shadow this foster retires keeps the liar hydrant resolving these repos here"
            );
        }
        knot_xrpc::foster::router(
            Arc::clone(&xrpc_state),
            foster_ack_skip_knot_service,
            foster_ack_skip_origin_checks,
            liar_hydrant.clone(),
        )
    });
    let base_router = write_routes
        .merge(knot_xrpc::router(Arc::clone(&xrpc_state)))
        .route(
            knot_edge::DID_DOCUMENT_PATH,
            get(move || {
                let document = did_document.clone();
                async move { Json(document) }
            }),
        );
    let base_router = match legacy_admin_routes {
        Some(routes) => base_router.merge(routes),
        None => base_router,
    };
    let base_router = match foster_routes {
        Some(routes) => base_router.merge(routes),
        None => base_router,
    };
    let base_router = match homepage {
        HomepageSource::Disabled => base_router,
        HomepageSource::Default => base_router.route("/", get(|| async { Html(DEFAULT_HOMEPAGE) })),
        HomepageSource::File(path) => base_router.route_service("/", ServeFile::new(path)),
    };
    let app = knot_edge::RequiresFullHandshake::new(base_router);
    let scheme = if tls_setup.is_some() { "https" } else { "http" };
    let edge_bind = knot_edge::PublicBind::new(http_addr);
    let edge_config = knot_edge::EdgeConfig {
        http_addr: edge_bind,
        limits: listen_limits,
        guards: edge_guards,
        tls: tls_setup,
    };
    tracing::info!("listening on {scheme}://{http_addr} and ssh://{ssh_addr}");

    let shutdown = CancellationToken::new();
    {
        let (import_stop, import_stop_rx) = tokio::sync::watch::channel(false);
        let import_shutdown = shutdown.clone();
        tokio::spawn(async move {
            import_shutdown.cancelled().await;
            let _ = import_stop.send(true);
        });
        let import_state = Arc::clone(&xrpc_state);
        tokio::spawn(knot_xrpc::imports::run(
            import_state,
            import_jobs,
            import_stop_rx,
        ));
        tracing::info!("import worker running");
    }
    {
        let state = Arc::clone(&xrpc_state);
        let shutdown = shutdown.clone();
        let foster = foster.clone();
        tokio::spawn(async move {
            knot_xrpc::handover::run_boot(Arc::clone(&state), shutdown.clone(), foster, boot_width)
                .await;
            knot_xrpc::keep_sweep::run(state, shutdown, boot_width).await;
        });
    }
    let sweeper_task = {
        let (notify_stop, notify_stop_rx) = tokio::sync::watch::channel(false);
        let notify_shutdown = shutdown.clone();
        tokio::spawn(async move {
            notify_shutdown.cancelled().await;
            let _ = notify_stop.send(true);
        });
        tokio::spawn(knot_xrpc::notify::run(
            Arc::clone(&xrpc_state),
            notices,
            notify_stop_rx,
        ));
        tokio::spawn(knot_xrpc::notify::run_sweeper(
            Arc::clone(&xrpc_state),
            shutdown.clone(),
        ))
    };
    tokio::spawn(allocator::govern_decay(shutdown.clone()));
    let keyfill_task = knot_keyfill::spawn(
        Arc::clone(&index),
        Arc::clone(&atproto),
        slots.clone(),
        key_pace,
        xrpc_state.indexers.clone(),
        shutdown.clone(),
    );
    {
        let state = Arc::clone(&seq_state);
        let seq_shutdown = shutdown.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(SEQ_PERSIST_INTERVAL_SECS));
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    () = seq_shutdown.cancelled() => break,
                }
                let state = Arc::clone(&state);
                let _ = tokio::task::spawn_blocking(move || persist_durable(&state)).await;
            }
        });
    }
    {
        let repo_indexes = xrpc_state.repo_indexes.clone();
        let index_shutdown = shutdown.clone();
        tokio::spawn(async move {
            let mut tick =
                tokio::time::interval(Duration::from_secs(REPO_INDEX_SAVE_INTERVAL_SECS));
            tick.tick().await;
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    () = index_shutdown.cancelled() => break,
                }
                let repo_indexes = repo_indexes.clone();
                let _ = tokio::task::spawn_blocking(move || repo_indexes.save_all()).await;
            }
        });
    }
    tokio::spawn(knot_xrpc::outbox::run(
        Arc::clone(&xrpc_state),
        shutdown.clone(),
    ));
    if !read_only {
        tokio::spawn(knot_xrpc::blocklist::run_cascade(
            Arc::clone(&xrpc_state),
            shutdown.clone(),
        ));
        tokio::spawn(knot_xrpc::plc::run_sweeper(
            Arc::clone(&xrpc_state),
            shutdown.clone(),
            sweep_width,
        ));
    }
    tokio::spawn(request_crawls(
        edge_bind,
        config.crawlers().to_vec(),
        config.knot_hostname().clone(),
        shutdown.clone(),
        CRAWL_RETRY_PAUSE,
    ));
    let mut edge_task = tokio::spawn(knot_edge::serve(
        edge_config,
        app,
        early_data_safe,
        shutdown.clone(),
    ));
    let mut ssh_task = {
        let shutdown = shutdown.clone();
        tokio::spawn(async move { knot_ssh::serve(ssh_addr, host_key, ssh_state, shutdown).await })
    };
    if migrated_floor.is_some() {
        let mut repos = migrated_repos;
        repos.push(xrpc_state.knot_repo.clone());
        tokio::spawn(knot_xrpc::announce_tips(
            Arc::clone(&xrpc_state),
            repos,
            shutdown.clone(),
        ));
    }

    let exit = tokio::select! {
        result = &mut edge_task => FirstExit::Edge(result),
        result = &mut ssh_task => FirstExit::Ssh(result),
        () = shutdown_signal() => {
            tracing::info!("shutdown signal received");
            FirstExit::Signal
        }
    };
    shutdown.cancel();
    let drain = async {
        match &exit {
            FirstExit::Edge(_) => {
                let _ = (&mut ssh_task).await;
            }
            FirstExit::Ssh(_) => {
                let _ = (&mut edge_task).await;
            }
            FirstExit::Signal => {
                let _ = (&mut edge_task).await;
                let _ = (&mut ssh_task).await;
            }
        }
    };
    if tokio::time::timeout(EDGE_SHUTDOWN_DRAIN, drain)
        .await
        .is_err()
    {
        tracing::warn!(
            timeout_secs = EDGE_SHUTDOWN_DRAIN.as_secs(),
            "aborting edge drain after timeout"
        );
    }
    if tokio::time::timeout(KEYFILL_SHUTDOWN_DRAIN, keyfill_task)
        .await
        .is_err()
    {
        tracing::warn!(
            timeout_secs = KEYFILL_SHUTDOWN_DRAIN.as_secs(),
            "aborting key fill drain after timeout"
        );
    }
    if tokio::time::timeout(SWEEPER_SHUTDOWN_DRAIN, sweeper_task)
        .await
        .is_err()
    {
        tracing::warn!(
            timeout_secs = SWEEPER_SHUTDOWN_DRAIN.as_secs(),
            "aborting notify sweeper drain after timeout"
        );
    }
    let _ = tokio::task::spawn_blocking(move || persist_durable(&seq_state)).await;
    {
        let repo_indexes = xrpc_state.repo_indexes.clone();
        let _ = tokio::task::spawn_blocking(move || repo_indexes.save_all()).await;
    }
    if let Some(shutdown) = maintenance_shutdown {
        let _ = shutdown.send(true);
    }
    if let Some(task) = maintenance_task
        && tokio::time::timeout(MAINTENANCE_SHUTDOWN_DRAIN, task)
            .await
            .is_err()
    {
        tracing::warn!(
            timeout_secs = MAINTENANCE_SHUTDOWN_DRAIN.as_secs(),
            "aborting maintenance drain after timeout :3"
        );
    }
    match exit {
        FirstExit::Edge(result) => result
            .context("edge server task panicked")?
            .context("serve edge")?,
        FirstExit::Ssh(result) => result
            .context("ssh server task panicked")?
            .context("serve ssh")?,
        FirstExit::Signal => {}
    }
    Ok(())
}

enum FirstExit {
    Edge(Result<Result<(), knot_edge::EdgeError>, tokio::task::JoinError>),
    Ssh(Result<Result<(), knot_ssh::SshError>, tokio::task::JoinError>),
    Signal,
}

fn legacy_admin_secret(
    config: &knot_config::Validated,
) -> Option<knot_xrpc::legacy_admin::LegacyAdminSecret> {
    let name = config.acl.legacy_admin_secret_env.as_deref()?;
    let value = zeroize::Zeroizing::new(std::env::var(name).unwrap_or_default());
    match knot_xrpc::legacy_admin::LegacyAdminSecret::new(&value) {
        Ok(secret) => Some(secret),
        Err(_) => {
            tracing::warn!(
                secret_env = name,
                "the environment variable in acl.legacy_admin_secret_env is unset or empty, so we won't serve the admin route"
            );
            None
        }
    }
}

fn foster_pull(
    config: &knot_config::Validated,
) -> anyhow::Result<Option<(knot_xrpc::handover::FosterKnot, knot_atproto::Slingshot)>> {
    let raw = config.social.foster_url.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let foster = knot_xrpc::handover::FosterKnot::new(raw)
        .map_err(|error| anyhow::anyhow!(error).context("social.foster_url"))?;
    let slingshot = knot_atproto::Slingshot::new(config.atproto.slingshot_endpoint.clone())
        .context("atproto.slingshot_endpoint isn't a valid slingshot base URL")?;
    Ok(Some((foster, slingshot)))
}

fn liar_pull(
    config: &knot_config::Validated,
) -> anyhow::Result<Option<knot_xrpc::foster::LiarHydrant>> {
    let raw = config.social.foster_liar_hydrant_url.trim();
    (!raw.is_empty())
        .then(|| knot_xrpc::foster::LiarHydrant::new(raw))
        .transpose()
        .map_err(|error| anyhow::anyhow!(error).context("social.foster_liar_hydrant_url"))
}

async fn request_crawls(
    edge_bind: knot_edge::PublicBind,
    crawlers: Vec<KnotServiceUrl>,
    hostname: KnotHostname,
    shutdown: CancellationToken,
    retry_pause: Duration,
) {
    if crawlers.is_empty() {
        return;
    }
    wait_for_edge(edge_bind, &shutdown).await;
    crawlers.into_iter().for_each(|crawler| {
        tokio::spawn(request_crawl_until_accepted(
            crawler,
            hostname.clone(),
            shutdown.clone(),
            retry_pause,
        ));
    });
}

async fn wait_for_edge(edge_bind: knot_edge::PublicBind, shutdown: &CancellationToken) {
    let probe = match edge_bind.get() {
        SocketAddr::V4(v4) if v4.ip().is_unspecified() => {
            SocketAddr::from((Ipv4Addr::LOCALHOST, v4.port()))
        }
        SocketAddr::V6(v6) if v6.ip().is_unspecified() => {
            SocketAddr::from((Ipv6Addr::LOCALHOST, v6.port()))
        }
        bound => bound,
    };
    loop {
        tokio::select! {
            connected = TcpStream::connect(probe) => {
                if connected.is_ok() {
                    return;
                }
            }
            () = shutdown.cancelled() => return,
        }
        tokio::select! {
            _ = tokio::time::sleep(EDGE_PROBE_PAUSE) => {}
            () = shutdown.cancelled() => return,
        }
    }
}

async fn request_crawl_until_accepted(
    crawler: KnotServiceUrl,
    hostname: KnotHostname,
    shutdown: CancellationToken,
    retry_pause: Duration,
) {
    let url = format!("{}/xrpc/com.atproto.sync.requestCrawl", crawler.as_str());
    let body = serde_json::json!({ "hostname": hostname.as_str() });
    let client = reqwest::Client::new();
    loop {
        let response = tokio::select! {
            () = shutdown.cancelled() => return,
            response = client
                .post(&url)
                .timeout(Duration::from_secs(30))
                .json(&body)
                .send() => response.and_then(reqwest::Response::error_for_status),
        };
        match response {
            Ok(_) => {
                tracing::info!(crawler = %url, "requested crawl");
                return;
            }
            Err(error) => match error.status() {
                Some(status)
                    if status.is_client_error()
                        && status != reqwest::StatusCode::TOO_MANY_REQUESTS =>
                {
                    tracing::error!(
                        crawler = %url,
                        %status,
                        "requestCrawl got rejected! Hint taken, giving up on this specific endpoint"
                    );
                    return;
                }
                _ => tracing::warn!(crawler = %url, %error, "requestCrawl has failed"),
            },
        }
        tokio::select! {
            _ = tokio::time::sleep(retry_pause) => {}
            () = shutdown.cancelled() => return,
        }
    }
}

fn build_tls_setup(
    config: &knot_config::KnotConfig,
    hostname: &knot_types::KnotHostname,
) -> anyhow::Result<Option<knot_edge::TlsSetup>> {
    let tls = &config.tls;
    let source = if tls.acme_enabled {
        knot_edge::CertSource::Acme(knot_edge::AcmeParams {
            domains: vec![hostname.clone()],
            contact: knot_edge::AcmeContact::new(
                tls.acme_contact
                    .clone()
                    .context("tls.acme_contact is required when ACME is enabled")?,
            )?,
            cache_dir: knot_edge::AcmeCacheDir::new(
                tls.acme_cache_dir
                    .clone()
                    .context("tls.acme_cache_dir is required when ACME is enabled")?,
            ),
            production: !tls.acme_staging,
        })
    } else {
        match (&tls.cert_path, &tls.key_path) {
            (Some(cert_path), Some(key_path)) => {
                knot_edge::CertSource::Static(knot_edge::StaticCertPaths {
                    cert_path: knot_edge::CertChainPath::new(cert_path.clone()),
                    key_path: knot_edge::PrivateKeyPath::new(key_path.clone()),
                })
            }
            _ => return Ok(None),
        }
    };

    let internal = match tls.mtls_enabled {
        true => Some(knot_edge::InternalTls {
            addr: knot_edge::InternalBind::new(config.server.internal_listen_addr),
            client_ca_path: knot_edge::ClientCaPath::new(
                tls.mtls_client_ca_path
                    .clone()
                    .context("tls.mtls_client_ca_path is required when mTLS is enabled")?,
            ),
            spki_pin: knot_edge::SpkiPin::from_base64(
                tls.mtls_admin_spki_pin
                    .as_deref()
                    .context("tls.mtls_admin_spki_pin is required when mTLS is enabled")?,
            )
            .context("parse tls.mtls_admin_spki_pin")?,
        }),
        false => None,
    };

    Ok(Some(knot_edge::TlsSetup {
        source,
        http3: tls.http3,
        internal,
    }))
}

fn knot_repo(knot_did: &knot_types::KnotId) -> anyhow::Result<knot_types::RepoDid> {
    knot_types::DidRkey::new(knot_did.as_str())
        .with_context(|| {
            format!(
                "{} is a did:web with a port or a path, a development form that isn't valid \
                 as a record key, so the knot account can't exist",
                knot_did.as_str()
            )
        })
        .map(|rkey| knot_types::RepoDid::from(&rkey))
}

fn master_key(config: &knot_config::Validated) -> anyhow::Result<MasterKey> {
    MasterKey::new(
        base64::engine::general_purpose::STANDARD
            .decode(
                std::env::var(&config.secrets.master_key_env)
                    .context("read master key from environment")?
                    .trim(),
            )
            .context("decode master key as base64")?,
    )
    .context("master key from environment")
}

async fn shutdown_signal() {
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}

/// Pre-1.20 ref upgrades in every hosted repo; a repo that fails keeps its refs.
fn legacy_repo_refs(layout: &knot_git::Layout) -> usize {
    let repos = match layout.repos() {
        Ok(repos) => repos,
        Err(error) => {
            tracing::error!(%error, "the legacy ref sweep left every repo alone");
            return 0;
        }
    };
    repos
        .into_iter()
        .map(|repo| {
            let swept = layout.open(&repo).map_err(Into::into).and_then(|git| {
                knot_upgrade::legacy_1_20::repo_refs(&knot_git::RepoRefs::shared(git))
            });
            swept.unwrap_or_else(|error| {
                tracing::warn!(repo = %repo, %error, "the legacy ref sweep left this repo alone");
                0
            })
        })
        .sum()
}

#[cfg(test)]
mod retry_tests {
    use super::*;
    use knot_index::Resolved;
    use knot_types::RepoDid;

    #[tokio::test(start_paused = true)]
    async fn retry_reopens_repos_at_start_and_after_a_minute() {
        let dir = tempfile::tempdir().unwrap();
        let layout = knot_git::Layout::new(dir.path().join("repos"));
        let knot = knot_types::KnotId::new("did:web:knot.test").unwrap();
        let (index, writer) = Index::new(&knot, layout.clone()).split_repo_indexes();
        let index = Arc::new(index);
        let host = |repo: &RepoDid| {
            std::fs::remove_dir(layout.repo_path(repo).unwrap()).unwrap();
            layout.create(repo).unwrap();
            let owner = knot_types::OwnerDid::new("did:plc:owner").unwrap();
            let body = knot_record::manifest::ManifestRecord::new(
                owner.clone(),
                knot_types::RepoName::new("repo").unwrap(),
                knot_record::manifest::ManifestMeta::default(),
                knot_types::UnixSeconds::new(1),
                owner.into(),
            )
            .unwrap()
            .body()
            .unwrap();
            let address = knot_types::RecordAddress::new(
                knot_record::manifest::manifest_collection(),
                knot_types::RecordRkey::new(knot_record::manifest::MANIFEST_RKEY).unwrap(),
            );
            writer.write_records(repo, [(address, body)]).unwrap();
        };
        let first = RepoDid::new("did:plc:first").unwrap();
        let second = RepoDid::new("did:plc:second").unwrap();
        for repo in [&first, &second] {
            std::fs::create_dir_all(layout.repo_path(repo).unwrap()).unwrap();
            index.refresh_collaborators(repo).unwrap_err();
            assert_eq!(index.effective_collaborators(repo), Resolved::Warming);
        }

        let retry = retry_unreadable(Arc::clone(&index));
        tokio::pin!(retry);
        let mut run_for = async |seconds| {
            tokio::time::timeout(Duration::from_secs(seconds), retry.as_mut())
                .await
                .expect_err("the reopen loop must keep running");
        };

        host(&first);
        run_for(1).await;
        assert_eq!(
            index.effective_collaborators(&first),
            Resolved::Ready(vec![]),
            "the first pass should reopen a repo as soon as the loop starts"
        );

        host(&second);
        run_for(58).await;
        assert_eq!(
            index.effective_collaborators(&second),
            Resolved::Warming,
            "the retry must wait a minute"
        );
        run_for(2).await;
        assert_eq!(
            index.effective_collaborators(&second),
            Resolved::Ready(vec![]),
            "the next pass should reopen a repo that the first pass couldn't read"
        );
    }
}

#[cfg(test)]
mod crawl_tests {
    use super::*;
    use std::net::IpAddr;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::extract::State;
    use axum::http::StatusCode;
    use axum::routing::post;

    #[derive(Clone)]
    struct CrawlerPlan {
        statuses: Vec<u16>,
        hits: Arc<AtomicUsize>,
        bodies: Arc<std::sync::Mutex<Vec<String>>>,
    }

    async fn request_crawl(State(plan): State<CrawlerPlan>, body: String) -> StatusCode {
        let hit = plan.hits.fetch_add(1, Ordering::SeqCst);
        plan.bodies.lock().unwrap().push(body);
        StatusCode::from_u16(plan.statuses[hit.min(plan.statuses.len() - 1)]).unwrap()
    }

    async fn spawn_crawler(
        statuses: Vec<u16>,
    ) -> (
        KnotServiceUrl,
        Arc<AtomicUsize>,
        Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        let plan = CrawlerPlan {
            statuses,
            hits: Arc::new(AtomicUsize::new(0)),
            bodies: Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let app = axum::Router::new()
            .route("/xrpc/com.atproto.sync.requestCrawl", post(request_crawl))
            .with_state(plan.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (
            KnotServiceUrl::new(format!("http://{addr}")).unwrap(),
            plan.hits,
            plan.bodies,
        )
    }

    async fn await_calls(counter: &Arc<AtomicUsize>, target: usize) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while counter.load(Ordering::SeqCst) < target && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn reqcrawl_waits_until_server_live_then_retries_all_crawlers_until_accept_or_reject() {
        let shutdown = CancellationToken::new();
        let (scripted, scripted_hits, scripted_bodies) = spawn_crawler(vec![429, 503, 200]).await;
        let (down, down_hits, _) = spawn_crawler(vec![503]).await;
        let (rejecting, rejecting_hits, _) = spawn_crawler(vec![404]).await;
        let edge_port = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let edge_addr = edge_port.local_addr().unwrap();
        drop(edge_port);

        tokio::spawn(request_crawls(
            knot_edge::PublicBind::new(edge_addr),
            vec![scripted, down, rejecting],
            KnotHostname::new("knot-repro.test").unwrap(),
            shutdown.clone(),
            Duration::from_millis(100),
        ));

        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(scripted_hits.load(Ordering::SeqCst), 0);
        assert_eq!(down_hits.load(Ordering::SeqCst), 0);
        assert_eq!(rejecting_hits.load(Ordering::SeqCst), 0);

        let edge_listener = tokio::net::TcpListener::bind(edge_addr).await.unwrap();

        await_calls(&scripted_hits, 3).await;
        assert_eq!(scripted_hits.load(Ordering::SeqCst), 3);
        await_calls(&rejecting_hits, 1).await;
        await_calls(&down_hits, 2).await;
        assert!(down_hits.load(Ordering::SeqCst) >= 2);

        let bodies = scripted_bodies.lock().unwrap().clone();
        assert!(
            bodies
                .iter()
                .all(|body| body.contains(r#"{"hostname":"knot-repro.test"}"#))
        );
        tokio::time::sleep(Duration::from_millis(350)).await;
        assert_eq!(scripted_hits.load(Ordering::SeqCst), 3);
        assert_eq!(rejecting_hits.load(Ordering::SeqCst), 1);

        shutdown.cancel();
        tokio::time::sleep(Duration::from_millis(150)).await;
        let frozen = down_hits.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(350)).await;
        assert_eq!(down_hits.load(Ordering::SeqCst), frozen);
        drop(edge_listener);
    }

    #[tokio::test(start_paused = true)]
    async fn loopback_reqcrawl_still_works() {
        let shutdown = CancellationToken::new();
        for (loopback_bind, wildcard) in [
            ("127.0.0.1:0", IpAddr::V4(Ipv4Addr::UNSPECIFIED)),
            ("[::1]:0", IpAddr::V6(Ipv6Addr::UNSPECIFIED)),
        ] {
            let (crawler, hits, _) = spawn_crawler(vec![200]).await;

            let edge_listener = tokio::net::TcpListener::bind(loopback_bind).await.unwrap();
            let edge_bind = knot_edge::PublicBind::new(SocketAddr::new(
                wildcard,
                edge_listener.local_addr().unwrap().port(),
            ));

            tokio::spawn(request_crawls(
                edge_bind,
                vec![crawler],
                KnotHostname::new("knot-repro.test").unwrap(),
                shutdown.clone(),
                Duration::from_millis(100),
            ));

            await_calls(&hits, 1).await;
            assert_eq!(hits.load(Ordering::SeqCst), 1);
        }
        shutdown.cancel();
    }
}
