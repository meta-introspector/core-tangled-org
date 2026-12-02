use std::net::SocketAddr;
use std::num::{NonZeroU64, NonZeroUsize};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow};
use bobbin_edge_index::{
    AvatarIndex, ClaimIndex, CoverageWatch, EdgeStore, HydrantCursor, InviteIndex, LabelIndex,
    Settlements, StreamHealth,
};
use bobbin_ingest::{
    IDENTITY_MAX_WAIT, IdentityWait, IngestConfig, IngestRuntime, RepoIdResolver, TicketAuthorship,
    Validation, WarmingBuffer, run as run_ingest,
};
use bobbin_knot_proxy::{
    FillConfig, KnotHttpConfig, KnotProxy, KnotProxyConfig, MirrorProxy, TicketAuthors,
};
use bobbin_languages::{LanguageIndex, MirrorSource, RepoHeads};
use bobbin_record_lru::{CacheCapacity, LruRecordStore, RecordStore};
use bobbin_resolver::{HydrantClient, IdentityResolver};
use bobbin_runtime::{
    Clock, MemoryBudget, OsEntropy, ReqwestHttp, RuntimeHasher, SystemClock, TungsteniteWs, WsTls,
};

use bobbin_search::{ActorIndex, SearchIndex, SearchReader};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_slingshot_client::{default_http_client, http_client};
use bobbin_space_sync::{NotifyRegistration, PrivateIndex, ServiceSigner, SyncWorker};
use bobbin_xrpc::{
    AppState, CodeSearch, Directory, HeavyLimiter, MaxInFlight, PerRequestAnonBytes, PocketProxy,
    ReservedFloor, router,
};
use clap::{Parser, Subcommand};
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_common::types::did::Did;
use jacquard_identity::JacquardResolver;
use jacquard_identity::resolver::{DidStep, PlcSource, ResolverOptions};
use replicas::PubSub;
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt as _, util::SubscriberInitExt as _};

mod config;
mod mem;
mod metrics;
mod otlp;

use config::{BobbinConfig, LogFormat};

const BASE_RESIDENT_BYTES: u64 = 48 * 1024 * 1024;

#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[used]
#[unsafe(no_mangle)]
pub static malloc_conf: Option<&'static core::ffi::c_char> = Some(unsafe {
    &*c"narenas:8,dirty_decay_ms:3000,muzzy_decay_ms:3000,background_thread:true".as_ptr()
});

#[derive(Parser)]
#[command(name = "bobbin", about = "Read-only AppView for Tangled records")]
struct Cli {
    /// Path to a TOML config file. Environment variables override file values
    /// for any `BOBBIN_*` setting; `/etc/bobbin/config.toml` is consulted as a
    /// final fallback so distro packaging can drop a default in place.
    #[arg(short, long, value_name = "FILE", env = "BOBBIN_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Print a fully-commented TOML template to stdout. Use this to seed
    /// `config.toml` for a fresh deploy.
    ConfigTemplate,
    /// Load and validate the configuration without starting the server.
    Validate,
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let cli = Cli::parse();

    if let Some(Command::ConfigTemplate) = cli.command {
        print!("{}", config::template());
        return ExitCode::SUCCESS;
    }

    let cfg = match config::load(cli.config.as_ref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("failed to load configuration: {e:#}");
            return ExitCode::FAILURE;
        }
    };

    let export = match init_telemetry(&cfg, Arc::new(SystemClock::new())) {
        Ok(export) => export,
        Err(e) => {
            eprintln!("failed to install tracing subscriber: {e}");
            return ExitCode::FAILURE;
        }
    };

    let code = match cli.command {
        Some(Command::Validate) => {
            println!("configuration is valid");
            ExitCode::SUCCESS
        }
        _ => match run(cfg).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                tracing::error!(error = ?e, "fatal");
                ExitCode::FAILURE
            }
        },
    };

    // flush queued telemetry before process exit so trailing events aren't dropped
    if let Some(export) = export {
        export.flush();
    }

    code
}

struct ClockTimer(Arc<dyn Clock>);

impl tracing_subscriber::fmt::time::FormatTime for ClockTimer {
    fn format_time(&self, w: &mut tracing_subscriber::fmt::format::Writer<'_>) -> std::fmt::Result {
        write!(w, "{}", self.0.now_unix_micros().raw())
    }
}

fn init_telemetry(
    cfg: &BobbinConfig,
    clock: Arc<dyn Clock>,
) -> Result<Option<otlp::Export>, String> {
    let combined = format!("{},{}", LevelFilter::INFO, cfg.log.filter);
    let filter = EnvFilter::try_new(&combined)
        .map_err(|e| format!("invalid log filter `{}`: {e}", cfg.log.filter))?;
    let format: LogFormat = cfg.log.format.parse()?;
    let timer = ClockTimer(clock);
    let (text, json) = match format {
        LogFormat::Text => (
            Some(tracing_subscriber::fmt::layer().with_timer(timer)),
            None,
        ),
        LogFormat::Json => (
            None,
            Some(tracing_subscriber::fmt::layer().json().with_timer(timer)),
        ),
    };
    let export = otlp::Export::from_config(&cfg.otlp)?;

    tracing_subscriber::registry()
        .with(filter)
        .with(text)
        .with(json)
        .with(export.as_ref().map(otlp::Export::layer))
        .try_init()
        .map_err(|e| e.to_string())?;
    if let Some(export) = &export {
        export.install_meters();
    }
    Ok(export)
}

struct PrivateSyncIdentity<'a> {
    signer: Arc<ServiceSigner>,
    notify: Option<(&'a Did, Arc<NotifyRegistration>)>,
}

fn private_sync_identity(cfg: &BobbinConfig) -> anyhow::Result<Option<PrivateSyncIdentity<'_>>> {
    let Some(key) = cfg.private_sync.private_key.as_deref() else {
        return Ok(None);
    };
    cfg.private_sync.validate().map_err(anyhow::Error::msg)?;
    let service_endpoint = cfg.private_sync.service_endpoint.as_ref().ok_or_else(|| {
        anyhow!("private_sync.service_endpoint is required when private_sync.private_key is set")
    })?;
    let signer = Arc::new(
        ServiceSigner::new(
            cfg.service_auth.did.clone(),
            key,
            Some(service_endpoint.clone()),
            &OsEntropy,
        )
        .map_err(anyhow::Error::msg)?,
    );
    let notify = if let (Some(_), Some(did)) = (&cfg.mirror.url, &cfg.mirror.did) {
        let endpoint = cfg
            .private_sync
            .notify_endpoint
            .as_ref()
            .unwrap_or(service_endpoint);
        if endpoint.scheme() != "https" {
            anyhow::bail!(
                "private_sync.notify_endpoint (or private_sync.service_endpoint when unset) must use https with a mirror"
            );
        }
        let registration = Arc::new(NotifyRegistration::new(endpoint.clone(), &signer));
        Some((did, registration))
    } else {
        None
    };
    Ok(Some(PrivateSyncIdentity { signer, notify }))
}

async fn run(cfg: BobbinConfig) -> anyhow::Result<()> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());

    let (budget, budget_source) = mem::detect_budget();
    tracing::info!(
        source = ?budget_source,
        budget_bytes = budget.map(MemoryBudget::bytes),
        "memory budget detected"
    );
    if let Some(b) = budget {
        mem::try_set_high(b);
    }
    let lru_cap = mem::lru_bytes(budget, cfg.record_cache.lru_bytes);
    let search_heap_cap = mem::search_heap_bytes(budget, cfg.search.heap_bytes);
    if budget.is_some() {
        tracing::info!(
            lru_bytes = lru_cap,
            search_heap_bytes = search_heap_cap,
            "constrained cache sizing"
        );
    }
    let limiter = budget.map(|b| {
        let reserved = ReservedFloor::new(
            BASE_RESIDENT_BYTES
                .saturating_add(cfg.backpressure.reserved_index_bytes)
                .saturating_add(search_heap_cap)
                .saturating_add(lru_cap),
        );
        let per_request = PerRequestAnonBytes::new(cfg.backpressure.per_request_anon_bytes);
        let max = MaxInFlight::from_budget(b, reserved, per_request);
        tracing::info!(max_in_flight = max.get(), "heavy-request concurrency cap");
        Arc::new(HeavyLimiter::new(max))
    });

    let entropy = Arc::new(OsEntropy);
    let hasher = RuntimeHasher::from_entropy(&*entropy);
    let ws_tls = WsTls::from_native_roots()?;
    let ws = TungsteniteWs::shared(ws_tls.clone());

    let records: Arc<dyn RecordStore> =
        Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(lru_cap)));
    let slingshot = SlingshotClient::with_http(cfg.slingshot.url.clone(), cfg.slingshot.http2)?;
    let actors = Arc::new(ActorIndex::new());
    let hydrant = HydrantClient::new(
        cfg.hydrant.url.clone(),
        ReqwestHttp::shared(http_client(cfg.hydrant.http2)?),
    )?;
    let identity = Arc::new(
        IdentityResolver::with_slingshot(slingshot.clone(), clock.clone(), hasher.clone())
            .with_hydrant(hydrant.clone())
            .with_sink(actors.clone()),
    );
    let directory = Arc::new(identity_directory(
        &cfg.slingshot.url,
        cfg.private_sync.allow_private_hosts,
    )?);
    let resolver = Arc::new(RepoIdResolver::with_slingshot(
        slingshot.clone(),
        clock.clone(),
        hasher.clone(),
    ));
    let edges = Arc::new(EdgeStore::new(hasher.clone()));
    let invites = Arc::new(InviteIndex::new());
    let avatars = Arc::new(AvatarIndex::new(&edges));
    let claims = Arc::new(ClaimIndex::new());
    let coverage = Arc::new(CoverageWatch::new());
    let stream_health = Arc::new(StreamHealth::new());
    let settlements = Arc::new(Settlements::new());
    let warming_buffer = Arc::new(WarmingBuffer::new(hasher.clone()));
    metrics::observe(metrics::Observed {
        resolver: resolver.clone(),
        identity: identity.clone(),
        records: records.clone(),
        coverage: coverage.clone(),
        warming: warming_buffer.clone(),
        stream: stream_health.clone(),
        limiter: limiter.clone(),
        budget,
    });
    let mirror = cfg
        .mirror
        .url
        .as_ref()
        .map(|url| {
            let proxy = MirrorProxy::new(url, clock.clone(), hasher.clone())?;
            match cfg.mirror.public_url.as_ref() {
                Some(public) => proxy.with_public_hsot_url(public),
                None => Ok(proxy),
            }
            .map(Arc::new)
        })
        .transpose()
        .context("mirror.url")?;
    match mirror.as_ref() {
        Some(m) => tracing::info!(
            mirror = %m.host().url(),
            public = %m.public_host().url(),
            "we will forward few sh.tangled.git.* to the mirror",
        ),
        None => {
            tracing::info!("some sh.tangled.git.* methods will fail, since mirror.url is unset",)
        }
    }

    let private = Arc::new(PrivateIndex::with_clock(clock.clone()));
    let cancel = CancellationToken::new();
    let mut mirror_notices = None;
    let mut private_worker = None;
    let mut notice_follow = None;
    let signer = match private_sync_identity(&cfg)? {
        Some(PrivateSyncIdentity { signer, notify }) => {
            if !cfg.service_auth.did.as_str().starts_with("did:web:") {
                tracing::warn!(
                    did = cfg.service_auth.did.as_str(),
                    "service_auth.did isn't did:web so `/.well-known/did.json` isn't what knots'll be querying for indexer key"
                );
            }
            let proxy = Arc::new(KnotProxy::new(
                KnotProxyConfig {
                    allow_private_hosts: cfg.private_sync.allow_private_hosts,
                    require_https: cfg.private_sync.require_https,
                    ..Default::default()
                },
                KnotHttpConfig::default(),
                clock.clone(),
                hasher.clone(),
            )?);
            let worker = SyncWorker::new(
                hydrant.clone(),
                &cfg.private_sync.plc_url,
                proxy,
                Arc::clone(&signer),
                Arc::clone(&private),
                claims.clone(),
                clock.clone(),
                Duration::from_secs(cfg.private_sync.poll_secs),
                cfg.private_sync.scheme,
            )?;
            let worker = match cfg.pocket.url.as_ref() {
                Some(url) => worker.with_pocket(
                    ReqwestHttp::shared(default_http_client()?),
                    url.clone(),
                    cfg.pocket.service_did.clone(),
                ),
                None => {
                    tracing::warn!(
                        "no private repo will be readable, since pocket.url is unset and owners can't be proven"
                    );
                    worker
                }
            };
            let worker = match (notify, mirror.as_ref()) {
                (Some((did, registration)), Some(mirror)) => {
                    let worker = worker
                        .with_mirror(Arc::clone(mirror), did.clone(), registration.clone())
                        .context("mirror notify http client")?;
                    let notices = match cfg.private_sync.notice_topic.as_deref() {
                        Some(topic) => {
                            let topic = PubSub::new(topic, entropy.clone())
                                .map_err(anyhow::Error::msg)
                                .context("private_sync.notice_topic")?;
                            let topic =
                                signer.seal(Arc::new(topic), clock.clone(), entropy.clone());
                            let notices = worker.notices().with_topic(topic.clone());
                            let listener = Arc::new(notices.clone());
                            notice_follow = Some(replicas::follow(topic, listener, cancel.clone()));
                            notices
                        }
                        None => worker.notices(),
                    };
                    mirror_notices = Some((did.clone(), registration, notices));
                    worker
                }
                _ => worker,
            };
            private_worker = Some(worker);
            Some(signer)
        }
        None => {
            tracing::info!(
                "private space functionality not enabled, since private_sync.private_key isn't set"
            );
            None
        }
    };
    if cfg.private_sync.notice_topic.is_some() && notice_follow.is_none() {
        anyhow::bail!(
            "private_sync.notice_topic needs private_sync.private_key, mirror.url and mirror.did"
        );
    }
    let codesearch = cfg
        .codesearch
        .zoekt_url
        .as_ref()
        .map(|url| -> anyhow::Result<_> {
            let search = CodeSearch::new(url)?;
            Ok(Arc::new(match cfg.codesearch.zoekt_auth.as_ref() {
                Some(auth) => search.with_authorization(auth.authorization())?,
                None => search,
            }))
        })
        .transpose()
        .context("codesearch.zoekt_url")?;
    match cfg.codesearch.zoekt_url.as_ref() {
        Some(url) => tracing::info!(zoekt = %url, "code search enabled"),
        None => tracing::info!(
            "org.tangled.temp.search.searchCode will fail, since codesearch.zoekt_url is unset",
        ),
    }
    let pocket = cfg
        .pocket
        .url
        .as_ref()
        .map(|url| Arc::new(PocketProxy::new(url)));
    match cfg.pocket.url.as_ref() {
        Some(url) => tracing::info!(pocket = %url, "preferences proxied to pocket"),
        None => tracing::info!(
            "the com.bad-example.pocket preference methods will fail, since pocket.url is unset",
        ),
    }
    let search_heap = usize::try_from(search_heap_cap)
        .with_context(|| format!("search heap {search_heap_cap} exceeds usize"))?;
    let search = Arc::new(SearchIndex::new(search_heap, clock.clone())?);

    let configured_parallelism = NonZeroUsize::new(cfg.ingest.parallelism)
        .ok_or_else(|| anyhow!("ingest.parallelism must be at least 1"))?;
    let parallelism = mem::ingest_parallelism(budget, configured_parallelism);
    tracing::info!(
        configured = configured_parallelism.get(),
        effective = parallelism.get(),
        "ingest parallelism"
    );
    let idle_promote_min_events = NonZeroU64::new(cfg.ingest.idle_promote_min_events)
        .ok_or_else(|| anyhow!("ingest.idle_promote_min_events must be at least 1"))?;
    let ingest_cfg = IngestConfig {
        hydrant_base: cfg.hydrant.url.clone(),
        start_cursor: HydrantCursor::new(cfg.hydrant.start_cursor),
        parallelism,
        idle_promote_min_events,
        chunks: cfg.hydrant.chunks,
    };
    let analytics = if cfg.posthog.api_key.is_empty() {
        None
    } else {
        let analytics = bobbin_ingest::Analytics::start(
            bobbin_ingest::PosthogConfig {
                api_key: cfg.posthog.api_key.clone(),
                host: cfg.posthog.host.clone(),
                environment: cfg.posthog.environment.clone(),
            },
            cancel.clone(),
        );
        tracing::info!(
            host = %cfg.posthog.host,
            environment = %cfg.posthog.environment,
            "posthog analytics enabled",
        );
        Some(analytics)
    };
    let actor_rebuilder = actors.clone();
    let actor_rebuilder_cancel = cancel.clone();
    let _actor_rebuilder = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = actor_rebuilder_cancel.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_secs(30)) => {}
            }
            let actors = actor_rebuilder.clone();
            match tokio::task::spawn_blocking(move || actors.rebuild()).await {
                Ok(Ok(stats)) => tracing::debug!(
                    actors = stats.num_actors,
                    bytes = stats.total_bytes,
                    "rebuilt actor handle list",
                ),
                Ok(Err(error)) => tracing::warn!(%error, "could not rebuild actor handle list"),
                Err(error) => tracing::warn!(%error, "actor handle rebuild stopped unexpectedly"),
            }
        }
    });
    let ingest_coverage = coverage.clone();

    let languages = Arc::new(LanguageIndex::new());
    let heads = mirror.as_ref().map(|mirror| {
        let heads = Arc::new(RepoHeads::new());
        let source = MirrorSource::new(Arc::clone(mirror));
        let (index, queue, cancel) = (Arc::clone(&languages), Arc::clone(&heads), cancel.clone());
        tokio::spawn(async move { bobbin_languages::run(&source, &index, &queue, &cancel).await });
        heads
    });

    let labels = Arc::new(LabelIndex::new(edges.clone(), hasher.clone()));
    let moderation = match cfg.moderation.labeler()? {
        config::Moderation::Labeler {
            did: labeler,
            url: service,
        } => {
            tracing::info!(
                labeler = labeler.as_str(),
                %service,
                "tailing labeler for moderation decisions",
            );
            tokio::spawn(bobbin_ingest::moderation::run(
                bobbin_ingest::moderation::ModerationConfig {
                    labeler: labeler.clone(),
                    service,
                },
                bobbin_ingest::moderation::ModerationRuntime {
                    labels: labels.clone(),
                    ws: ws.clone(),
                    clock: clock.clone(),
                    entropy: entropy.clone(),
                    cancel: cancel.clone(),
                },
            ));
            Some(bobbin_xrpc::Moderation::new(
                labels.clone(),
                labeler,
                clock.clone(),
            ))
        }
        config::Moderation::Off => None,
    };

    let ticket_authors = TicketAuthors::new(
        mirror.clone(),
        clock.clone(),
        hasher.clone(),
        FillConfig {
            concurrency: cfg.ingest.author_fill_concurrency,
            max_wait: Duration::from_secs(cfg.ingest.author_fill_max_wait_secs),
            ..FillConfig::default()
        },
    );
    let validation: Validation = cfg
        .ingest
        .validate
        .parse()
        .map_err(|e: String| anyhow!(e))?;
    let ingest_runtime = IngestRuntime {
        store: edges.clone(),
        claims: claims.clone(),
        coverage: coverage.clone(),
        search: search.clone(),
        records: records.clone(),
        resolver: resolver.clone(),
        identity: identity.clone(),
        clock: clock.clone(),
        entropy,
        stream_health: stream_health.clone(),
        ws: ws.clone(),
        hydrant: Some(hydrant.clone()),
        cancel: cancel.clone(),
        disconnects: None,
        warming_shadow: None,
        warming_buffer: Some(warming_buffer),
        settlements: Some(settlements.clone()),
        on_repo_claimed: mirror_notices.as_ref().map(|(_, _, notices)| {
            let notices = notices.clone();
            let wake: Arc<bobbin_ingest::RepoClaimedHook> =
                Arc::new(move |repo| notices.public_claimed(repo));
            wake
        }),
        on_account_deleted: {
            let private = Arc::clone(&private);
            let purge: Arc<bobbin_ingest::AccountDeletedHook> =
                Arc::new(move |did| private.account_deleted(did));
            Some(purge)
        },
        analytics,
        ticket_authorship: Some(TicketAuthorship::new(
            ticket_authors.clone(),
            edges.clone(),
            clock.clone(),
            cfg.ingest.author_held_docs_max,
        )),
        identity_wait: Some(IdentityWait::new(
            identity.clone(),
            clock.clone(),
            IDENTITY_MAX_WAIT,
        )),
        heads,
        avatars: Some(avatars.clone()),
        validation,
    };
    let mut ingest_handle = tokio::spawn(run_ingest(ingest_cfg, ingest_runtime));
    let _identity_warmer = tokio::spawn(identity.clone().run_warming(cancel.clone()));

    let _adaptive_watcher = budget.zip(limiter.as_ref()).map(|(b, l)| {
        mem::spawn_adaptive_watcher(
            l.clone(),
            clock.clone(),
            b,
            mem::AdaptiveThresholds {
                interval: Duration::from_millis(cfg.backpressure.adjust_interval_ms),
                relieve_below_ratio: cfg.backpressure.relieve_below_ratio,
                tighten_above_ratio: cfg.backpressure.tighten_above_ratio,
            },
            cancel.clone(),
        )
    });

    let debug_bind: Option<SocketAddr> =
        if cfg.server.debug_bind.is_empty() {
            None
        } else {
            Some(cfg.server.debug_bind.parse().with_context(|| {
                format!("invalid server.debug_bind `{}`", cfg.server.debug_bind)
            })?)
        };
    let trusted_proxies = cfg
        .server
        .trusted_proxies()
        .context("server.trusted_proxies takes a bare IP address or a CIDR block")?;
    let mem_probe = debug_bind.is_some().then(|| mem::MemProbe {
        edges: edges.clone(),
        search: search.clone(),
        records: records.clone(),
        identity: identity.clone(),
    });
    let state = AppState::new(
        records,
        slingshot,
        edges,
        coverage,
        search as Arc<dyn SearchReader>,
        resolver,
        directory,
    )
    .with_codesearch(codesearch)
    .with_pocket(pocket)
    .with_identity(identity)
    .with_actors(actors)
    .with_limiter(limiter)
    .with_mirror(mirror)
    .with_proxies(trusted_proxies)
    .with_cors(cfg.server.cors_origins.clone())
    .with_viewer_origins(cfg.server.viewer_origins.clone())
    .with_service_did(cfg.service_auth.did.clone())
    .with_settlements(settlements)
    .with_invites(invites)
    .with_claims(claims)
    .with_ticket_authors(ticket_authors)
    .with_hydrant(Some(hydrant))
    .with_languages(languages)
    .with_avatars(avatars)
    .with_stream_health(stream_health)
    .with_moderation(moderation)
    .with_private(private.reader())
    .with_signer(signer)
    .with_viewer_ttl(Duration::from_secs(cfg.service_auth.viewer_ttl_secs));
    let state = match mirror_notices {
        Some((mirror, registration, notices)) => {
            state.with_mirror_notices(mirror, registration, notices)
        }
        None => state,
    };
    let app = router(state).layer(axum::middleware::from_fn(metrics::xrpc));

    let _debug_server = match (debug_bind, mem_probe) {
        (Some(addr), Some(probe)) => {
            let debug_app = mem::debug_router(probe);
            let debug_cancel = cancel.clone();
            Some(tokio::spawn(async move {
                match bind_listener(addr) {
                    Ok(listener) => {
                        tracing::info!(%addr, "debug endpoints bound, keep this loopback-only");
                        let shutdown = async move { debug_cancel.cancelled().await };
                        if let Err(e) = axum::serve(listener, debug_app)
                            .with_graceful_shutdown(shutdown)
                            .await
                        {
                            tracing::warn!(error = %e, "debug endpoint server exited with error");
                        }
                    }
                    Err(e) => {
                        tracing::warn!(%addr, error = %e, "could not bind debug endpoints");
                    }
                }
            }))
        }
        _ => None,
    };

    let binds = cfg.server.binds.clone();
    let hydrant_url = cfg.hydrant.url.as_str().to_owned();
    let slingshot_url = cfg.slingshot.url.as_str().to_owned();
    let grace = Duration::from_secs(cfg.server.shutdown_grace_secs);
    let bind_display = binds
        .iter()
        .map(SocketAddr::to_string)
        .collect::<Vec<_>>()
        .join(",");
    tracing::info!(binds = %bind_display, %hydrant_url, %slingshot_url, "bobbin listening");

    let signal_cancel = cancel.clone();
    let mut server_handle = tokio::spawn(serve_all(binds, app, private_worker, signal_cancel));

    let result = tokio::select! {
        res = &mut server_handle => {
            cancel.cancel();
            let cursor = ingest_coverage.snapshot().last_cursor().raw();
            tracing::info!(grace_secs = grace.as_secs(), cursor, "draining ingest");
            drain_with_grace("ingest", grace, &mut ingest_handle, clock.as_ref()).await;
            match res {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => Err(anyhow::Error::from(e)).context("axum server failed"),
                Err(join) => Err(anyhow!("server task panicked: {join}")),
            }
        }
        res = &mut ingest_handle => {
            cancel.cancel();
            let cursor = ingest_coverage.snapshot().last_cursor().raw();
            tracing::info!(grace_secs = grace.as_secs(), cursor, "draining server");
            drain_with_grace("server", grace, &mut server_handle, clock.as_ref()).await;
            match res {
                Ok(Ok(())) => Err(anyhow!("ingest run loop exited; loop is supposed to be infinite")),
                Ok(Err(e)) => Err(anyhow::Error::from(e)).context("ingest exited"),
                Err(join) => Err(anyhow!("ingest task panicked: {join}")),
            }
        }
    };
    if let Some(mut follow) = notice_follow {
        drain_with_grace("notice subscription", grace, &mut follow, clock.as_ref()).await;
    }
    result
}

async fn drain_with_grace<T>(
    label: &'static str,
    grace: Duration,
    handle: &mut JoinHandle<T>,
    clock: &dyn Clock,
) {
    tokio::select! {
        _ = &mut *handle => {}
        _ = clock.sleep(grace) => {
            tracing::warn!(
                grace_secs = grace.as_secs(),
                label,
                "task did not stop within grace, aborting"
            );
            handle.abort();
        }
    }
}

async fn serve_all(
    binds: Vec<SocketAddr>,
    app: axum::Router,
    private_worker: Option<SyncWorker>,
    cancel: CancellationToken,
) -> std::io::Result<()> {
    let listeners = futures::future::try_join_all(binds.into_iter().map(|addr| async move {
        let listener = bind_listener(addr)?;
        tracing::info!(%addr, "bobbin listener bound");
        Ok::<_, std::io::Error>(listener)
    }))
    .await?;

    // spawn after binding listeners because registering makes the mirror call back
    let _private_sync = private_worker.map(|worker| worker.spawn(cancel.clone()));
    let trigger = cancel.clone();
    let signal_task = tokio::spawn(async move {
        wait_for_shutdown().await;
        tracing::info!("shutdown signal received, draining server");
        trigger.cancel();
    });

    let services = listeners.into_iter().map(|listener| {
        let app = app.clone();
        let cancel = cancel.clone();
        async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move { cancel.cancelled().await })
            .await
        }
    });

    let result = futures::future::try_join_all(services).await.map(|_| ());
    signal_task.abort();
    result
}

fn bind_listener(addr: SocketAddr) -> std::io::Result<tokio::net::TcpListener> {
    let domain = match addr {
        SocketAddr::V4(_) => socket2::Domain::IPV4,
        SocketAddr::V6(_) => socket2::Domain::IPV6,
    };
    let socket = socket2::Socket::new(domain, socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    if matches!(addr, SocketAddr::V6(_)) {
        socket.set_only_v6(true)?;
    }
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    socket.listen(1024)?;
    let std_listener: std::net::TcpListener = socket.into();
    tokio::net::TcpListener::from_std(std_listener)
}

async fn wait_for_shutdown() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut sigterm = match signal(SignalKind::terminate()) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(
                ?e,
                "could not install SIGTERM handler, shutdown will only honor ctrl-c"
            );
            ctrl_c.await.ok();
            return;
        }
    };
    tokio::select! {
        _ = ctrl_c => {}
        _ = sigterm.recv() => {}
    }
}

/// local setups use private addresses for did:web, so `allow_private` skips the public check
fn identity_directory(slingshot: &url::Url, allow_private: bool) -> anyhow::Result<Directory> {
    let resolver_opts = ResolverOptions {
        // NOTE: see https://tangled.org/nonbinary.computer/jacquard/issues/39.
        did_order: vec![
            DidStep::DidWebHttps,
            // DidStep::PlcHttp,
            DidStep::PdsResolveDid,
        ],
        ..Default::default()
    };
    let mut http = ReqwestHttp::new(default_http_client()?);
    if !allow_private {
        http = http.public_only(std::slice::from_ref(slingshot))?;
    }
    Ok(JacquardResolver::new(http, resolver_opts)
        .with_plc_source(PlcSource::Slingshot {
            base: Uri::parse(slingshot.as_str())
                .context("slingshot url is not a valid URI")?
                .to_owned(),
        })
        .with_cache())
}

#[cfg(test)]
mod tests {
    use super::*;

    use confique::Config as _;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const SERVICE_ENDPOINT: &str = "https://bobbin.example/";
    const NOTIFY_ENDPOINT: &str = "https://bobbin-eu.example/";
    const REGISTER_NOTIFY: &str = "/xrpc/org.tangled.space.registerNotify";

    async fn registered_endpoint(service_endpoint: &str, notify_config: &str) -> String {
        let mirror = MockServer::start().await;
        let config = format!(
            r#"
[service_auth]
did = "did:web:bobbin.example"
[mirror]
url = "{}"
did = "did:web:mirror.example"
[private_sync]
private_key = "z3vLg4BjdqqMP9QJpGLBCavGPt46ejPPQnA16DfqmE5AmAMV"
service_endpoint = "{service_endpoint}"
{notify_config}
"#,
            mirror.uri(),
        );
        let cfg = BobbinConfig::builder()
            .preloaded(toml::from_str(&config).unwrap())
            .load()
            .unwrap();
        let PrivateSyncIdentity { signer, notify } = private_sync_identity(&cfg).unwrap().unwrap();
        assert_eq!(
            signer.did_document()["service"][0]["serviceEndpoint"],
            service_endpoint
        );

        Mock::given(method("POST"))
            .and(path(REGISTER_NOTIFY))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"created": false})))
            .mount(&mirror)
            .await;
        let url = cfg.mirror.url.as_ref().unwrap();
        let (did, registration) = notify.unwrap();
        let clock = Arc::new(SystemClock::new());
        let hasher = RuntimeHasher::default();
        let http = ReqwestHttp::shared(default_http_client().unwrap());
        let proxy = MirrorProxy::new(url, clock.clone(), hasher.clone()).unwrap();
        let knot =
            KnotProxy::with_transport(http.clone(), Default::default(), clock.clone(), hasher);
        let hydrant = HydrantClient::new(url.clone(), http).unwrap();
        let worker = SyncWorker::new(
            hydrant,
            &cfg.private_sync.plc_url,
            Arc::new(knot),
            signer,
            Arc::new(PrivateIndex::new()),
            Arc::new(ClaimIndex::new()),
            clock,
            Duration::from_secs(cfg.private_sync.poll_secs),
            cfg.private_sync.scheme,
        )
        .unwrap()
        .with_mirror(Arc::new(proxy), did.clone(), registration)
        .unwrap();
        worker.tick().await;
        let request = mirror
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .find(|req| req.url.path() == REGISTER_NOTIFY)
            .expect("registerNotify POST");
        let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
        body["endpoint"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn notify_endpoint_overrides_registration_but_not_the_did_document() {
        let notify_config = format!(r#"notify_endpoint = "{NOTIFY_ENDPOINT}""#);
        let endpoint = registered_endpoint(SERVICE_ENDPOINT, &notify_config).await;
        assert_eq!(endpoint, NOTIFY_ENDPOINT, "mirror registration endpoint");
        assert_eq!(
            registered_endpoint("http://bobbin.example/", &notify_config).await,
            NOTIFY_ENDPOINT,
            "https is required for the notify endpoint, not the did document"
        );
    }

    #[test]
    fn instances_with_one_key_register_one_token() {
        let config = format!(
            r#"
[service_auth]
did = "did:web:bobbin.example"
[mirror]
url = "https://mirror.example"
did = "did:web:mirror.example"
[private_sync]
private_key = "z3vLg4BjdqqMP9QJpGLBCavGPt46ejPPQnA16DfqmE5AmAMV"
service_endpoint = "{SERVICE_ENDPOINT}"
"#
        );
        let cfg = BobbinConfig::builder()
            .preloaded(toml::from_str(&config).unwrap())
            .load()
            .unwrap();
        let token = || {
            let identity = private_sync_identity(&cfg).unwrap().unwrap();
            identity.notify.unwrap().1.token().to_owned()
        };
        assert_eq!(token(), token());
    }

    #[tokio::test]
    async fn notify_endpoint_defaults_to_service_endpoint() {
        assert_eq!(
            registered_endpoint(SERVICE_ENDPOINT, "").await,
            SERVICE_ENDPOINT
        );
    }

    #[tokio::test(start_paused = true)]
    async fn drain_returns_immediately_when_task_already_done() {
        let mut handle = tokio::spawn(async { 7u32 });
        tokio::time::advance(Duration::from_millis(1)).await;
        let start = tokio::time::Instant::now();
        drain_with_grace(
            "test",
            Duration::from_secs(60),
            &mut handle,
            &SystemClock::new(),
        )
        .await;
        assert!(start.elapsed() < Duration::from_millis(10));
    }

    #[tokio::test(start_paused = true)]
    async fn drain_aborts_runaway_task_after_grace() {
        let mut handle = tokio::spawn(async {
            std::future::pending::<()>().await;
        });
        let grace = Duration::from_secs(5);
        let start = tokio::time::Instant::now();
        drain_with_grace("test", grace, &mut handle, &SystemClock::new()).await;
        assert!(start.elapsed() >= grace);
        let outcome = handle.await;
        assert!(outcome.is_err() && outcome.unwrap_err().is_cancelled());
    }

    #[test]
    fn typo_filter_keeps_info_default_for_other_targets() {
        let filter = format!("{},{}", LevelFilter::INFO, "blah_invalid");
        let parsed = EnvFilter::try_new(&filter).expect("filter parses");
        let rendered = parsed.to_string();
        assert!(
            rendered.contains("info"),
            "expected info default, got {rendered}"
        );
        assert!(
            rendered.contains("blah_invalid"),
            "expected user override, got {rendered}",
        );
    }

    #[test]
    fn explicit_user_level_overrides_info_default() {
        let filter = format!("{},{}", LevelFilter::INFO, "warn");
        let parsed = EnvFilter::try_new(&filter).expect("filter parses");
        assert_eq!(parsed.to_string(), "warn");
    }

    /// a dial counts even when tls never starts
    async fn counting_listener() -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let dials = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = dials.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                drop(socket);
            }
        });
        (port, dials)
    }

    /// the error comes back as its chain of messages
    async fn fetch(
        directory: &Directory,
        url: &str,
    ) -> Result<axum::http::Response<Vec<u8>>, Vec<String>> {
        use jacquard_common::http_client::HttpClient as _;
        let request = axum::http::Request::get(url).body(Vec::new()).unwrap();
        directory.send_http(request).await.map_err(|error| {
            std::iter::successors(Some(&error as &dyn std::error::Error), |e| e.source())
                .map(ToString::to_string)
                .collect()
        })
    }

    fn directory_for(slingshot: &str, allow_private: bool) -> Directory {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        identity_directory(&url::Url::parse(slingshot).unwrap(), allow_private).unwrap()
    }

    // any bearer token makes bobbin resolve its issuer, and a did:web issuer picks its own host
    #[tokio::test]
    async fn the_identity_directory_never_dials_a_loopback_host() {
        let (port, dials) = counting_listener().await;
        let directory = directory_for("http://slingshot.invalid/", false);
        for host in ["127.0.0.1", "localhost", "2130706433"] {
            let _ = fetch(
                &directory,
                &format!("https://{host}:{port}/.well-known/did.json"),
            )
            .await;
        }
        let dials = dials.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(dials, 0, "the directory dialed 127.0.0.1:{port}");
    }

    #[tokio::test]
    async fn the_identity_directory_refuses_private_addresses_without_dialing() {
        let directory = directory_for("http://slingshot.invalid/", false);
        for host in [
            "10.0.0.5",
            "172.16.0.1",
            "192.168.1.1",
            "100.64.0.1",
            "169.254.169.254",
            "[fd00::1]",
        ] {
            let url = format!("https://{host}/.well-known/did.json");
            let fetched =
                tokio::time::timeout(Duration::from_secs(2), fetch(&directory, &url)).await;
            let Ok(Err(reasons)) = fetched else {
                panic!("the directory dialed {host}: {fetched:?}");
            };
            assert!(
                reasons.iter().any(|reason| reason.contains("non-public")),
                "{host} failed for another reason: {reasons:?}"
            );
        }
    }

    #[tokio::test]
    async fn the_identity_directory_still_reaches_slingshot_on_loopback() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0; 4096]).await;
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}")
                .await;
        });
        let directory = directory_for(&format!("http://{addr}/"), false);
        let url = format!("http://{addr}/xrpc/blue.microcosm.identity.resolveMiniDoc");
        let response = fetch(&directory, &url).await.unwrap();
        assert_eq!(response.status(), 200);
    }

    #[tokio::test]
    async fn the_identity_directory_dials_a_loopback_host_when_private_hosts_are_allowed() {
        let (port, dials) = counting_listener().await;
        let directory = directory_for("http://slingshot.invalid/", true);
        let url = format!("https://127.0.0.1:{port}/.well-known/did.json");
        let _ = fetch(&directory, &url).await;
        let dials = dials.load(std::sync::atomic::Ordering::SeqCst);
        assert!(dials > 0, "the directory never dialed 127.0.0.1:{port}");
    }
}
