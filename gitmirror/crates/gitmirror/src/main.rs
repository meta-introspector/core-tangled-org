use std::{net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc, time::Duration};

use anyhow::{Context as _, anyhow};
use bobbin_runtime::{ReqwestHttp, SystemClock};
use clap::{Parser, Subcommand};
use jacquard_axum::service_auth::ServiceAuthConfig;
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_identity::{JacquardResolver, resolver::PlcSource};
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::EnvFilter;

mod config;

use config::MirrorConfig;
use gitmirror_xrpc::{AppState, KnotPolicy, router};

#[derive(Parser)]
#[command(name = "gitmirror", about = "Git mirror service")]
struct Cli {
    /// Path to a TOML config file. Environment variables override file values
    /// for any `GITMIRROR_*` setting; `/etc/gitmirror/config.toml` is consulted as a
    /// final fallback so distro packaging can drop a default in place.
    #[arg(short, long, value_name = "FILE", env = "GITMIRROR_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print a fully-commented TOML template to stdout. Use this to seed
    /// `config.toml` for a fresh deploy.
    ConfigTemplate,
    /// Load and validate the configuration without starting the server.
    Validate,
    /// Run the XRPC server.
    Serve,
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let cli = Cli::parse();

    if let Command::ConfigTemplate = cli.command {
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

    if let Err(e) = init_tracing(&cfg) {
        eprintln!("failed to install tracing subscriber: {e}");
        return ExitCode::FAILURE;
    }

    match cli.command {
        Command::Validate => {
            println!("configuration is valid");
            ExitCode::SUCCESS
        }
        Command::Serve => match serve(cfg).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                tracing::error!(error = ?e, "fatal");
                ExitCode::FAILURE
            }
        },
        // Handled before the config is loaded.
        Command::ConfigTemplate => ExitCode::SUCCESS,
    }
}

fn init_tracing(cfg: &MirrorConfig) -> Result<(), String> {
    let combined = format!("{},{}", LevelFilter::INFO, cfg.log.filter);
    let filter = EnvFilter::try_new(&combined)
        .map_err(|e| format!("invalid log filter `{}`: {e}", cfg.log.filter))?;
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .try_init()
        .map_err(|e| e.to_string())
}

async fn serve(cfg: MirrorConfig) -> anyhow::Result<()> {
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_mins(5))
        .build()?;
    let directory = Arc::new(
        JacquardResolver::new(ReqwestHttp::new(http.clone()), Default::default())
            .with_plc_source(plc_source(&cfg.identity.plc_url)?),
    );
    let service_auth =
        ServiceAuthConfig::new(cfg.service_auth.did.clone(), directory).disable_replay_protection();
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

    let state = AppState::new(
        Arc::new(cfg.repo.scan_path),
        http,
        service_auth,
        KnotPolicy {
            allow_private: cfg.knot.allow_private,
            require_https: cfg.knot.require_https,
        },
        Arc::new(SystemClock::new()),
        redis,
    );
    let app = router(state);

    // TODO: add debug routes

    let binds = cfg.server.binds.clone();
    tracing::info!(binds = %bind_display(&binds), "gitmirror listening");
    let metrics_binds = cfg.server.metrics_binds.clone();
    if metrics_binds.is_empty() {
        tracing::info!("metrics endpoint disabled");
    } else {
        gitmirror_xrpc::metrics::init_metrics();
        tracing::info!(binds = %bind_display(&metrics_binds), "gitmirror metrics listening");
    }

    let mut targets: Vec<(SocketAddr, axum::Router)> =
        binds.into_iter().map(|addr| (addr, app.clone())).collect();
    targets.extend(
        metrics_binds
            .into_iter()
            .map(|addr| (addr, gitmirror_xrpc::metrics::router())),
    );

    serve_all(targets).await
}

fn bind_display(binds: &[SocketAddr]) -> String {
    binds
        .iter()
        .map(|bind| bind.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

async fn serve_all(targets: Vec<(SocketAddr, axum::Router)>) -> anyhow::Result<()> {
    let listeners = targets
        .into_iter()
        .map(|(addr, app)| {
            let listener = bind_listener(addr).with_context(|| format!("bind {addr}"))?;
            tracing::info!(%addr, "gitmirror listener bound");
            anyhow::Ok((listener, app))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    let cancel = CancellationToken::new();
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
}
