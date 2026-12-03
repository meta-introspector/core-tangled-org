use std::{net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc, time::Duration};

use anyhow::{Context as _, anyhow};
use bobbin_runtime::{Clock, OsEntropy, ReqwestHttp, SystemClock, TungsteniteWs, WsTls};
use clap::{Parser, Subcommand};
use jacquard_axum::service_auth::ServiceAuthConfig;
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_identity::{JacquardResolver, resolver::PlcSource};
use opentelemetry_appender_tracing::layer::{OpenTelemetryTracingBridge, TracingSpanAttributes};
use opentelemetry_otlp::{LogExporter, Protocol, WithExportConfig as _};
use opentelemetry_sdk::{Resource, logs::SdkLoggerProvider};
use tokio::{
    signal::unix::{SignalKind, signal},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::{
    EnvFilter, Layer as _, layer::SubscriberExt as _, util::SubscriberInitExt as _,
};

mod config;

use config::MirrorConfig;
use knotmirror_git::layout::{Layout, PrivateLayout};
use knotmirror_ingest::{IngestRuntime, run as run_ingest};
use knotmirror_sync::{BackfillWorker, Directory, PrivateRuntime, PrivateWorker, SyncRuntime};
use knotmirror_xrpc::{AppState, Deliberi, KnotPolicy, ServiceSigner, Slots, router};

/// past this many notices the notify call gets a 502 and the knot sends it again
const PRIVATE_NOTICE_QUEUE: usize = 1024;

#[derive(Parser)]
#[command(name = "knotmirror", about = "KnotMirror service")]
struct Cli {
    /// Path to a TOML config file. Environment variables override file values
    /// for any `KNOTMIRROR_*` setting; `/etc/knotmirror/config.toml` is consulted as a
    /// final fallback so distro packaging can drop a default in place.
    #[arg(short, long, value_name = "FILE", env = "KNOTMIRROR_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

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
    Validate,
    /// Run the XRPC server.
    Serve,
}

#[tokio::main]
#[allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "the cli prints its results and any error from before tracing starts"
)]
async fn main() -> ExitCode {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let cli = Cli::parse();

    let command = match cli.command {
        Command::ConfigTemplate => {
            print!("{}", config::template());
            return ExitCode::SUCCESS;
        }
        Command::Configured(command) => command,
    };

    let cfg = match config::load(cli.config.as_ref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("failed to load configuration: {e:#}");
            return ExitCode::FAILURE;
        }
    };

    // TODO: embed inside serve().
    let logs = match init_tracing(&cfg) {
        Ok(logs) => logs,
        Err(e) => {
            eprintln!("failed to install tracing subscriber: {e}");
            return ExitCode::FAILURE;
        }
    };

    let code = match command {
        ConfiguredCommand::Validate => {
            println!("configuration is valid");
            ExitCode::SUCCESS
        }
        ConfiguredCommand::Serve => match serve(cfg).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                tracing::error!(error = ?e, "fatal");
                ExitCode::FAILURE
            }
        },
    };

    if let Some(provider) = logs
        && let Err(e) = provider.shutdown()
    {
        eprintln!("failed to flush exported logs: {e}");
    }

    code
}

fn init_tracing(cfg: &MirrorConfig) -> Result<Option<SdkLoggerProvider>, String> {
    let combined = format!("{},{}", LevelFilter::INFO, cfg.log.filter);
    let filter = || {
        EnvFilter::try_new(&combined)
            .map_err(|e| format!("invalid log filter `{}`: {e}", cfg.log.filter))
    };

    let provider = if cfg.log.endpoint.is_empty() {
        None
    } else {
        let exporter = LogExporter::builder()
            .with_http()
            .with_protocol(Protocol::HttpBinary)
            .with_endpoint(&cfg.log.endpoint)
            .build()
            .map_err(|e| format!("OTLP log exporter for `{}`: {e}", cfg.log.endpoint))?;
        Some(
            SdkLoggerProvider::builder()
                .with_log_processor(bobbin_runtime::visibility::UnknownLogVisibility)
                .with_batch_exporter(exporter)
                .with_resource(
                    Resource::builder()
                        .with_service_name(cfg.log.service_name.clone())
                        .build(),
                )
                .build(),
        )
    };

    let export_layer = provider
        .as_ref()
        .map(|provider| {
            let filter = filter()?
                .add_directive("hyper=off".parse().expect("static directive"))
                .add_directive("h2=off".parse().expect("static directive"))
                .add_directive("reqwest=off".parse().expect("static directive"));
            Ok::<_, String>(
                OpenTelemetryTracingBridge::builder(provider)
                    .with_tracing_span_attributes(TracingSpanAttributes::all())
                    .build()
                    .with_filter(filter),
            )
        })
        .transpose()?;

    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(filter()?))
        .with(export_layer)
        .try_init()
        .map_err(|e| e.to_string())?;

    Ok(provider)
}

fn http_client(allow_private: bool) -> reqwest::Result<reqwest::Client> {
    http_builder(allow_private).build()
}

fn http_builder(allow_private: bool) -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_mins(5))
        .redirect(reqwest::redirect::Policy::none());
    if allow_private {
        builder
    } else {
        builder
            .no_proxy()
            .dns_resolver(std::sync::Arc::new(knot_runtime::GuardedResolver))
    }
}

fn read_signing_key(path: &std::path::Path) -> anyhow::Result<ssh_key::PrivateKey> {
    let key = ssh_key::PrivateKey::read_openssh_file(path)
        .with_context(|| format!("read commit signing key {}", path.display()))?;
    anyhow::ensure!(
        !key.is_encrypted(),
        "commit signing key {} is encrypted",
        path.display()
    );
    Ok(key)
}

fn ops_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_mins(5))
        .build()
}

fn http_base(hydrant: &url::Url) -> anyhow::Result<url::Url> {
    let mut base = hydrant.clone();
    let scheme = match base.scheme() {
        "ws" => "http",
        "wss" => "https",
        other => other,
    }
    .to_owned();
    base.set_scheme(&scheme)
        .map_err(|()| anyhow!("{hydrant} can't be reached over http"))?;
    Ok(base)
}

/// local setups put did:web hosts on private addresses, which `allow_private` lets through
fn directory(
    http: &reqwest::Client,
    plc_url: &str,
    allow_private: bool,
) -> anyhow::Result<Arc<Directory>> {
    let mut http = ReqwestHttp::new(http.clone());
    if !allow_private {
        let plc = url::Url::parse(plc_url).with_context(|| format!("plc url {plc_url:?}"))?;
        http = http.public_only(&[plc])?;
    }
    Ok(Arc::new(
        JacquardResolver::new(http, Default::default()).with_plc_source(plc_source(plc_url)?),
    ))
}

async fn serve(cfg: MirrorConfig) -> anyhow::Result<()> {
    let commit_signing_key = cfg
        .git
        .commit_signing_key_path
        .as_deref()
        .map(read_signing_key)
        .transpose()?;
    let db = knotmirror_db::Db::connect(&cfg.database.url, cfg.database.max_connections)
        .await
        .context("connect to postgres")?;
    db.migrate().await.context("run migrations")?;
    let services: Vec<_> = cfg
        .proxy
        .services
        .iter()
        .map(|service| service.did.as_str().to_owned())
        .collect();
    std::fs::create_dir_all(&cfg.repo.scan_path)
        .with_context(|| format!("create {}", cfg.repo.scan_path.display()))?;
    let swept = knot_pack::sweep_incoming(&cfg.repo.scan_path);
    tracing::info!(swept, "swept stale staging dirs");
    let private = cfg.repo.private_path.clone().map(PrivateLayout::new);
    if let Some(private) = &private {
        private
            .create_root()
            .with_context(|| format!("create {}", private.root().display()))?;
        knot_pack::sweep_incoming(private.root());
    }

    let http = http_client(cfg.knot.allow_private)?;
    let probe = knotmirror_sync::probe_client(http_builder(cfg.knot.allow_private))?;
    let ops_http = ops_client()?;
    let directory = directory(&http, &cfg.identity.plc_url, cfg.knot.allow_private)?;
    let service_auth = ServiceAuthConfig::new(cfg.service_auth.did.clone(), directory.clone())
        .disable_replay_protection();
    let signer = cfg
        .service_auth
        .private_key
        .as_deref()
        .map(|key| ServiceSigner::new(cfg.service_auth.did.clone(), key, &OsEntropy))
        .transpose()
        .map_err(|e| anyhow!(e))?
        .map(Arc::new);
    let deliberi = match (cfg.deliberi.url, cfg.deliberi.did) {
        (Some(url), Some(did)) => Some(Deliberi { url, did }),
        (None, None) => None,
        _ => return Err(anyhow!("deliberi url and did must be set together")),
    };
    if signer.is_none() && deliberi.is_some() {
        return Err(anyhow!("calling deliberi needs a service private key"));
    }
    if signer.is_none() && private.is_some() {
        return Err(anyhow!("syncing private repos needs a service private key"));
    }
    let redis = cfg
        .redis
        .url
        .as_deref()
        .map(|url| {
            deadpool_redis::Config::from_url(url)
                .create_pool(Some(deadpool_redis::Runtime::Tokio1))
                .with_context(|| format!("build redis pool for {url}"))
        })
        .transpose()?;

    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let cancel = CancellationToken::new();
    let index_notify = Arc::new(tokio::sync::Notify::new());
    let sync_notify = Arc::new(tokio::sync::Notify::new());
    let layout = Layout::new(cfg.repo.scan_path.clone());
    let (cleanup, cleanup_worker) =
        knotmirror_ingest::cleanup_worker(layout.clone(), cancel.clone());
    knotmirror_ingest::restore_visibility(&db, &layout, &cleanup).await?;

    let knot_policy = knotmirror_types::KnotPolicy {
        allow_private: cfg.knot.allow_private,
        require_https: cfg.knot.require_https,
    };
    let private_sync_runs = private.is_some();
    let proxies_private = private_sync_runs || !cfg.proxy.services.is_empty();
    let notify = match (proxies_private, &cfg.proxy.endpoint, signer.as_deref()) {
        (true, Some(endpoint), Some(signer)) => {
            let endpoint =
                knotmirror_types::OpsEndpoint::parse(endpoint.as_str()).map_err(|e| anyhow!(e))?;
            Some(Arc::new(knotmirror_types::NotifyClient::new(
                endpoint, signer,
            )))
        }
        _ => None,
    };
    let hydrant = http_base(&cfg.ingest.hydrant_url)?;
    let host_hints = Arc::new(knotmirror_types::HostHints::default());
    let upstream = notify.clone().zip(signer.clone()).map(|(notify, signer)| {
        Arc::new(knotmirror_sync::NotifyUpstream {
            http: http.clone(),
            probe: probe.clone(),
            host_hints: host_hints.clone(),
            ops: ops_http.clone(),
            hydrant: hydrant.clone(),
            clock: clock.clone(),
            policy: knot_policy,
            scheme: "https",
            signer,
            notify,
        })
    });
    let sync_config = knotmirror_sync::SyncConfig {
        concurrency: cfg.sync.concurrency,
        per_knot_concurrency: cfg.sync.per_knot_concurrency,
        poll_interval: Duration::from_secs(cfg.sync.poll_interval_secs),
    };
    let (private_notices, private_sync) = match (&private, &signer) {
        (Some(layout), Some(signer)) => {
            let (notices, inbox) = tokio::sync::mpsc::channel(PRIVATE_NOTICE_QUEUE);
            let worker = PrivateWorker::new(
                PrivateRuntime {
                    db: db.clone(),
                    clock: clock.clone(),
                    cancel: cancel.clone(),
                    http: http.clone(),
                    probe,
                    host_hints: host_hints.clone(),
                    ops: ops_http.clone(),
                    hydrant,
                    directory: directory.clone(),
                    layout: layout.clone(),
                    knot_policy,
                    knot_scheme: "https",
                    signer: signer.clone(),
                    notify: upstream.clone(),
                    notices: inbox,
                    index_notify: index_notify.clone(),
                },
                sync_config.clone(),
            );
            (Some(notices), Some(worker))
        }
        _ => (None, None),
    };

    let worker = BackfillWorker::new(
        SyncRuntime {
            db: db.clone(),
            clock: clock.clone(),
            cancel: cancel.clone(),
            directory,
            http: http.clone(),
            layout: layout.clone(),
            knot_policy,
            index_notify: index_notify.clone(),
            notify: sync_notify.clone(),
        },
        sync_config,
    );
    let ingest_cfg = knotmirror_ingest::IngestConfig {
        hydrant_url: cfg.ingest.hydrant_url.clone(),
        checkpoint_interval: Duration::from_secs(cfg.ingest.checkpoint_interval_secs),
    };
    let index_cfg = knotmirror_index::IndexConfig {
        concurrency: cfg.index.concurrency,
        poll_interval: Duration::from_secs(cfg.index.poll_interval_secs),
        langs_timeout: Duration::from_secs(cfg.index.langs_timeout_secs),
    };
    let index_runtime = knotmirror_index::IndexRuntime {
        db: db.clone(),
        clock: clock.clone(),
        cancel: cancel.clone(),
        layout: layout.clone(),
        private: private.clone(),
        notify: index_notify,
    };
    let activity_runtime = knotmirror_index::activity::ActivityRuntime {
        db: db.clone(),
        clock: clock.clone(),
        cancel: cancel.clone(),
        layout: layout.clone(),
    };
    let maintenance = cfg.maintenance.enabled.then(|| {
        knotmirror_maintenance::MaintenanceWorker::new(
            knotmirror_maintenance::MaintenanceRuntime {
                db: db.clone(),
                clock: clock.clone(),
                cancel: cancel.clone(),
                layout: layout.clone(),
            },
            knotmirror_maintenance::MaintenanceConfig {
                interval: Duration::from_secs(cfg.maintenance.interval_secs),
                options: knot_maintenance::Options {
                    repack_max_objects: knot_types::ObjectCount::new(
                        cfg.maintenance.repack_max_objects as usize,
                    ),
                    geometric_factor: knot_maintenance::GeometricFactor::new(
                        cfg.maintenance.repack_geometric_factor,
                    ),
                    loose_threshold: knot_types::ObjectCount::new(6700),
                    prune_grace: knot_maintenance::PruneGrace::from_secs(
                        cfg.maintenance.prune_grace_secs,
                    ),
                    full_repack_interval: knot_maintenance::FullRepackInterval::from_secs(432_000),
                    reflog_floor: knot_maintenance::ReflogRetention::from_secs(90 * 24 * 60 * 60),
                    commit_graph: cfg.maintenance.commit_graph,
                    multi_pack_index: cfg.maintenance.multi_pack_index,
                    bitmap: cfg.maintenance.bitmap,
                },
            },
        )
    });
    let ingest_runtime = IngestRuntime {
        db: db.clone(),
        layout: layout.clone(),
        clock: clock.clone(),
        ws: TungsteniteWs::shared(WsTls::from_native_roots()?),
        cancel: cancel.clone(),
        sync_notify,
        cleanup,
    };
    let mut tasks = JoinSet::new();
    tasks.spawn(async move {
        cleanup_worker.await;
        ("cleanup", Ok(()))
    });
    tasks.spawn(async move {
        let res = run_ingest(ingest_cfg, ingest_runtime).await;
        ("ingest", res.map_err(anyhow::Error::from))
    });
    tasks.spawn(async move {
        worker.run().await;
        ("sync", Ok(()))
    });
    let activity_poll = index_cfg.poll_interval;
    tasks.spawn(async move {
        knotmirror_index::run(index_cfg, index_runtime).await;
        ("index", Ok(()))
    });
    tasks.spawn(async move {
        knotmirror_index::activity::run(activity_poll, activity_runtime).await;
        ("activity", Ok(()))
    });
    if let Some(maintenance) = maintenance {
        tasks.spawn(async move {
            maintenance.run().await;
            ("maintenance", Ok(()))
        });
    }

    let max_blob_bytes = cfg.repo.max_blob_bytes;
    let max_archive_bytes = cfg.repo.max_archive_bytes;
    let mut state = AppState::new(
        db.clone(),
        Arc::new(cfg.repo.scan_path),
        http,
        service_auth,
        KnotPolicy {
            allow_private: cfg.knot.allow_private,
            require_https: cfg.knot.require_https,
        },
        clock.clone(),
        redis,
        max_blob_bytes,
        max_archive_bytes,
    )
    .with_layout(layout)
    .with_slots(Slots {
        requests_per_core: cfg.server.request_slots_per_core,
        git_workers_per_core: cfg.server.git_workers_per_core,
    });
    if let Some(signer) = signer {
        state = state.with_signer(signer, deliberi);
    }
    if let Some(key) = commit_signing_key {
        state = state.with_commit_signing_key(key);
    }
    if let Some(private) = private {
        state = state.with_private(private);
    }
    if let Some(notices) = private_notices {
        state = state.with_private_notices(notices);
    }
    if proxies_private {
        state = state
            .with_host_hints(host_hints)
            .with_proxy(cfg.proxy.services, cfg.proxy.endpoint, notify)
            .map_err(|e| anyhow!(e))?;
    }
    let app = router(state);

    // TODO: add debug routes

    let binds = cfg.server.binds.clone();
    tracing::info!(binds = %bind_display(&binds), "knotmirror listening");
    let metrics_binds = cfg.server.metrics_binds.clone();
    if metrics_binds.is_empty() {
        tracing::info!("metrics endpoint disabled");
    } else {
        knotmirror_xrpc::metrics::init_metrics();
        let (db, clock, cancel) = (db.clone(), clock.clone(), cancel.clone());
        tasks.spawn(async move {
            knotmirror_sync::report_repo_states(db, clock, cancel).await;
            ("sync-metrics", Ok(()))
        });
        tracing::info!(binds = %bind_display(&metrics_binds), "knotmirror metrics listening");
    }

    let mut targets: Vec<(SocketAddr, axum::Router)> =
        binds.into_iter().map(|addr| (addr, app.clone())).collect();
    targets.extend(
        metrics_binds
            .into_iter()
            .map(|addr| (addr, knotmirror_xrpc::metrics::router())),
    );

    let listeners = targets
        .into_iter()
        .map(|(addr, app)| {
            let listener = bind_listener(addr).with_context(|| format!("bind {addr}"))?;
            tracing::info!(%addr, "knotmirror listener bound");
            anyhow::Ok((listener, app))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    db.retain_notify_services(&services)
        .await
        .context("prune notify registrations")?;
    let server_cancel = cancel.clone();
    tasks.spawn(async move { ("server", serve_all(listeners, server_cancel).await) });
    if let Some(private_sync) = private_sync {
        tasks.spawn(async move {
            private_sync.run().await;
            ("private-sync", Ok(()))
        });
    } else if let Some(upstream) = upstream {
        let cancel = cancel.clone();
        tasks.spawn(async move {
            upstream.run(cancel).await;
            ("notify-registration", Ok(()))
        });
    }

    let first = tasks.join_next().await.expect("tasks is not empty");
    let was_cancelled = cancel.is_cancelled();
    cancel.cancel();

    let grace = Duration::from_secs(cfg.server.shutdown_grace_secs);
    tracing::info!(grace_secs = grace.as_secs(), "draining tasks");
    tokio::select! {
        () = async { while tasks.join_next().await.is_some() {} } => {}
        () = clock.sleep(grace) => {
            tracing::warn!(
                grace_secs = grace.as_secs(),
                remaining = tasks.len(),
                "tasks did not stop within grace, aborting"
            );
            tasks.abort_all();
        }
    }

    match first {
        Ok((_, Ok(()))) if was_cancelled => Ok(()),
        Ok((name, Ok(()))) => Err(anyhow!("{name} exited unexpectedly")),
        Ok((name, Err(e))) => Err(e.context(format!("{name} failed"))),
        Err(join) => Err(anyhow!("task panicked: {join}")),
    }
}

fn bind_display(binds: &[SocketAddr]) -> String {
    binds
        .iter()
        .map(|bind| bind.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

async fn serve_all(
    listeners: Vec<(tokio::net::TcpListener, axum::Router)>,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    let trigger = cancel.clone();
    let signal_task = tokio::spawn(async move {
        wait_for_shutdown().await;
        tracing::info!("shutdown signal received, draining server");
        trigger.cancel();
    });

    let result = futures::future::try_join_all(listeners.into_iter().map(|(listener, app)| {
        let cancel = cancel.clone();
        async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move { cancel.cancelled().await })
                .await
        }
    }))
    .await;
    signal_task.abort();
    result.map(|_| ()).context("axum server failed")
}

fn bind_listener(addr: SocketAddr) -> std::io::Result<tokio::net::TcpListener> {
    let domain = match addr {
        SocketAddr::V4(_) => socket2::Domain::IPV4,
        SocketAddr::V6(_) => socket2::Domain::IPV6,
    };
    let socket = socket2::Socket::new(domain, socket2::Type::STREAM, Some(socket2::Protocol::TCP))?;
    // Otherwise a dual-stack `[::]` bind swallows the port and the sibling `0.0.0.0` bind fails.
    if matches!(addr, SocketAddr::V6(_)) {
        socket.set_only_v6(true)?;
    }
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    socket.listen(1024)?;
    tokio::net::TcpListener::from_std(socket.into())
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

/// `jacquard-identity`'s `DidStep::PlcHttp` joins the base and the DID by concatenation, so a base
/// missing its trailing slash would ask for `https://plc.exampledid:plc:...`.
fn plc_source(url: &str) -> anyhow::Result<PlcSource> {
    let base = format!("{}/", url.trim_end_matches('/'));
    Ok(PlcSource::PlcDirectory {
        base: Uri::parse(base.as_str())
            .map_err(|e| anyhow!("{url:?} is not a usable PLC directory: {e}"))?
            .to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plc_base_carries_the_separator_the_resolver_leaves_out() {
        let base = |url| match plc_source(url).unwrap() {
            PlcSource::PlcDirectory { base } => base.to_string(),
            other => panic!("{other:?}"),
        };
        assert_eq!(base("https://plc.example"), "https://plc.example/");
        assert_eq!(base("https://plc.example/"), "https://plc.example/");
        assert!(plc_source("not a url").is_err());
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

    fn guarded_directory() -> Arc<Directory> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        directory(&http_client(false).unwrap(), "https://plc.invalid", false).unwrap()
    }

    // `GuardedResolver` only sees names: reqwest dials an IP literal without asking it
    #[tokio::test]
    async fn the_directory_never_dials_an_ip_literal_did_web_host() {
        use jacquard_common::http_client::HttpClient as _;

        let (port, dials) = counting_listener().await;
        let directory = guarded_directory();
        for host in ["127.0.0.1", "2130706433"] {
            let url = format!("https://{host}:{port}/.well-known/did.json");
            let request = axum::http::Request::get(url).body(Vec::new()).unwrap();
            let _ = directory.send_http(request).await;
        }
        let dials = dials.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(dials, 0, "127.0.0.1:{port} was dialed");
    }

    #[tokio::test]
    async fn the_directory_refuses_private_ip_literals_without_dialing() {
        use jacquard_common::http_client::HttpClient as _;

        let directory = guarded_directory();
        for host in [
            "10.0.0.5",
            "10.255.255.254",
            "172.16.0.1",
            "192.168.1.1",
            "100.64.0.1",
            "169.254.169.254",
            "[fd00::1]",
            "[::ffff:10.0.0.5]",
        ] {
            let url = format!("https://{host}/.well-known/did.json");
            let request = axum::http::Request::get(url).body(Vec::new()).unwrap();
            let fetched =
                tokio::time::timeout(Duration::from_secs(2), directory.send_http(request)).await;
            let Ok(Err(error)) = fetched else {
                panic!("the directory dialed {host}: {fetched:?}");
            };
            let reasons: Vec<String> =
                std::iter::successors(Some(&error as &dyn std::error::Error), |e| e.source())
                    .map(ToString::to_string)
                    .collect();
            assert!(
                reasons.iter().any(|reason| reason.contains("non-public")),
                "{host} failed for another reason: {reasons:?}"
            );
        }
    }
}
