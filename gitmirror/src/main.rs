use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

mod auth;
mod diff;
mod git;
mod git_repo_ext;
mod git_transport;
mod layout;
mod merge;
mod repo_did;
mod xrpc;
mod xrpc_git;

#[derive(Parser)]
#[command(name = "gitmirror", about = "Git mirror service")]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the XRPC server.
    Serve(ServeArgs),
}

#[derive(clap::Args)]
struct ServeArgs {
    /// Address to bind the HTTP XRPC server to.
    #[arg(long, env = "GITMIRROR_ADDR", default_value = "127.0.0.1:9001")]
    xrpc_addr: SocketAddr,

    /// Base directory holding bare mirror repos, one per DID (<base>/<did>).
    #[arg(long, env = "GITMIRROR_REPO_BASE", default_value = "repos")]
    repo_base: PathBuf,

    /// This service's own DID, e.g. `did:web:mirror.tangled.network`.
    #[arg(long, env = "GITMIRROR_SERVICE_DID")]
    service_did: String,

    /// Allow knot endpoints on private or loopback addresses. Off in production; on for local
    /// testing against a knot on localhost.
    #[arg(
        long,
        env = "GITMIRROR_KNOT_ALLOW_PRIVATE",
        default_value_t = false,
        default_missing_value = "true"
    )]
    knot_allow_private: bool,

    /// PLC directory to read `did:plc:` documents from.
    #[arg(long, env = "GITMIRROR_PLC_URL", default_value = "https://plc.directory")]
    plc_url: String,

    /// Require https on knot endpoints. Disable only when pushing to a local knot.
    #[arg(
        long,
        env = "GITMIRROR_KNOT_REQUIRE_HTTPS",
        default_value_t = true,
        default_missing_value = "true"
    )]
    knot_require_https: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    match Cli::parse().cmd {
        Command::Serve(args) => {
            // Parsed here so a malformed DID is a startup failure rather than a surprise on the
            // first request that reaches for it.
            let service_did = jacquard_common::types::did::Did::new_owned(&args.service_did)
                .map_err(|e| anyhow::anyhow!("--service-did {:?}: {e}", args.service_did))?;
            xrpc::serve(
                args.xrpc_addr,
                args.repo_base,
                service_did,
                xrpc_git::KnotPolicy {
                    allow_private: args.knot_allow_private,
                    require_https: args.knot_require_https,
                },
                args.plc_url,
            )
            .await
        }
    }
}
