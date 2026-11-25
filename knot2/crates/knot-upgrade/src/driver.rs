use std::sync::Arc;

use futures::StreamExt as _;

use knot_types::UnixMicros;

use crate::cob2::Cob2;
use crate::{Failure, Target};

const MARKER: &str = "tangled.migrate.cob2.done";
const PROGRESS_EVERY: usize = 100;

pub async fn startup(
    cob2: Arc<Cob2>,
    repos: Vec<Target>,
    meta: Target,
    width: usize,
) -> Result<Option<UnixMicros>, Failure> {
    let marker = meta.git_dir.join(MARKER);
    if marker.exists() {
        return Ok(None);
    }
    let total = repos.len() + 1;
    tracing::info!(total, "migrating every repo to knot-cob2 before serving");
    let mut floor = UnixMicros::new(0);
    let mut failed = Vec::new();
    let mut seen = 0;
    let mut outcomes = futures::stream::iter(repos)
        .map(|target| {
            let cob2 = Arc::clone(&cob2);
            tokio::task::spawn_blocking(move || {
                let result = cob2.migrate(&target);
                (target, result)
            })
        })
        .buffer_unordered(width);
    while let Some(joined) = outcomes.next().await {
        let (target, result) = joined?;
        seen += 1;
        match result {
            Ok(raised) => floor = floor.max(raised),
            Err(error) => {
                tracing::error!(repo = %target.did, %error, "a repo wouldn't migrate");
                failed.push(target.did);
            }
        }
        if seen % PROGRESS_EVERY == 0 {
            tracing::info!(seen, total, failed = failed.len(), "migrating");
        }
    }
    drop(outcomes);
    if let Some(first) = failed.first() {
        return Err(format!(
            "{} repos wouldn't migrate ({first} among them), so the knot won't start; see the errors above",
            failed.len()
        )
        .into());
    }
    let (meta, result) = tokio::task::spawn_blocking(move || {
        let result = cob2.migrate(&meta);
        (meta, result)
    })
    .await?;
    let raised =
        result.map_err(|error| format!("the meta repo {} wouldn't migrate: {error}", meta.did))?;
    std::fs::write(&marker, b"")?;
    tracing::info!(total, "every repo migrated");
    Ok(Some(floor.max(raised)))
}
