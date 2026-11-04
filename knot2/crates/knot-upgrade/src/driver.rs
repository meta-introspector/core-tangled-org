use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use tokio_util::sync::CancellationToken;

use crate::{Migration, Outcome, Sidecar, Target};

const PASS_PAUSE: Duration = Duration::from_secs(60);
const PROGRESS_EVERY: usize = 100;

#[derive(Debug, Default, Clone, Copy)]
pub struct Summary {
    pub seen: usize,
    pub warm: usize,
    pub failed: usize,
}

pub async fn warm_up<M: Migration>(
    migration: Arc<M>,
    targets: Vec<Target>,
    width: usize,
    cancel: &CancellationToken,
    once: bool,
) -> Summary {
    let targets: Vec<Arc<Target>> = targets.into_iter().map(Arc::new).collect();
    loop {
        let summary = pass(&migration, &targets, width, cancel).await;
        tracing::info!(
            migration = M::NAME,
            ?summary,
            total = targets.len(),
            "a warm-up pass finished"
        );
        if once || cancel.is_cancelled() {
            return summary;
        }
        tokio::select! {
            () = tokio::time::sleep(PASS_PAUSE) => {}
            () = cancel.cancelled() => return summary,
        }
    }
}

async fn pass<M: Migration>(
    migration: &Arc<M>,
    targets: &[Arc<Target>],
    width: usize,
    cancel: &CancellationToken,
) -> Summary {
    let mut summary = Summary::default();
    let mut outcomes = futures::stream::iter(targets.iter().cloned())
        .take_while(|_| std::future::ready(!cancel.is_cancelled()))
        .map(|target| {
            let migration = Arc::clone(migration);
            tokio::task::spawn_blocking(move || warm_one(&*migration, &target))
        })
        .buffer_unordered(width);
    while let Some(outcome) = outcomes.next().await {
        summary.seen += 1;
        match outcome {
            Ok(Some(Outcome::Warm)) => summary.warm += 1,
            Ok(Some(Outcome::Unchanged | Outcome::Retry)) => {}
            Ok(Some(Outcome::Mismatch(_)) | None) => summary.failed += 1,
            Err(error) => {
                summary.failed += 1;
                tracing::error!(%error, "a migration task died");
            }
        }
        if summary.seen % PROGRESS_EVERY == 0 {
            tracing::info!(
                migration = M::NAME,
                ?summary,
                total = targets.len(),
                "warming up"
            );
        }
    }
    summary
}

fn warm_one<M: Migration>(migration: &M, target: &Target) -> Option<Outcome> {
    let path = Sidecar::<M::State>::path::<M>(&target.git_dir);
    let mut sidecar = match Sidecar::<M::State>::read(&path) {
        Some(Ok(sidecar)) => sidecar,
        Some(Err(error)) => {
            tracing::warn!(repo = %target.did, %error, "the migration sidecar didn't decode, so the repo starts over");
            Sidecar::default()
        }
        None => Sidecar::default(),
    };
    let before = serde_json::to_vec(&sidecar).ok();
    let outcome = match migration.warm(target, &mut sidecar.state) {
        Ok(outcome) => {
            match &outcome {
                Outcome::Warm => sidecar.error = None,
                Outcome::Mismatch(error) => sidecar.error = Some(error.clone()),
                Outcome::Unchanged | Outcome::Retry => {}
            }
            Some(outcome)
        }
        Err(error) => {
            tracing::warn!(repo = %target.did, %error, "the repo wouldn't warm this pass");
            sidecar.error = Some(error.to_string());
            None
        }
    };
    if serde_json::to_vec(&sidecar).ok() != before
        && let Err(error) = sidecar.write(&path)
    {
        tracing::error!(repo = %target.did, %error, "couldn't write the migration sidecar");
    }
    outcome
}
