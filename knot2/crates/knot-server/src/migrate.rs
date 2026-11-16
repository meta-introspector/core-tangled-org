use std::sync::Arc;

use anyhow::Context;
use clap::Subcommand;
use knot_index::Index;
use knot_runtime::OsEntropy;
use knot_secrets::SealedStore;
use knot_upgrade::Target;
use knot_upgrade::cob2::Cob2;
use tokio_util::sync::CancellationToken;

#[derive(Subcommand)]
pub enum MigrateCommand {
    /// Pre-build every repo's knot-cob2 chain beside the running knot, until interrupted.
    WarmUp {
        /// Stop after one pass.
        #[arg(long)]
        once: bool,
    },
}

pub async fn run(config: &knot_config::Validated, command: MigrateCommand) -> anyhow::Result<()> {
    let MigrateCommand::WarmUp { once } = command;
    crate::init_tracing();
    let knot_did = config.knot_hostname().knot_did();
    let layout = knot_git::Layout::new(&config.repo.scan_path)
        .with_default_branch(config.repo.default_branch.clone())
        .with_object_format(config.git.object_format)
        .reserving_meta(&knot_did)
        .context("reserve meta-repo path")?;
    let meta_path = layout
        .meta_path(&knot_did)
        .context("resolve meta-repo path")?;
    let index = Index::new(meta_path.clone(), layout.clone());
    index.rebuild().context("rebuild index from meta-repo")?;
    let mut targets: Vec<Target> = index
        .hosted_repos()
        .context("list hosted repos")?
        .into_iter()
        .filter_map(|did| {
            let git_dir = layout.repo_path(&did).ok()?;
            Some(Target { did, git_dir })
        })
        .collect();
    targets.push(Target {
        did: crate::knot_repo(&knot_did)?,
        git_dir: meta_path,
    });

    let secrets = SealedStore::open(
        &config.secrets.sealed_key_file,
        &crate::master_key(config)?,
        Box::new(OsEntropy),
    )
    .context("open sealed key store")?;
    let signer = secrets
        .signer(&knot_did)
        .context("the knot's signing key")?;

    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        crate::shutdown_signal().await;
        trigger.cancel();
    });
    let summary = knot_upgrade::warm_up(
        Arc::new(Cob2::new(signer)),
        targets,
        config.migrate.width as usize,
        &cancel,
        once,
    )
    .await;
    anyhow::ensure!(
        !once || summary.failed == 0,
        "{} repos failed to warm up",
        summary.failed
    );
    Ok(())
}
