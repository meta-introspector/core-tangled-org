mod harness;
mod private;
mod realdata;
pub mod trace;
mod workload;

pub use harness::{OpenError, write_pull};
pub use realdata::run as run_realdata;
pub use trace::{
    OperationIndex, Outcome, PrivateAudit, PrivateRun, Projection, RepoCollaborators, RoundNumber,
    Snapshot, Step, Trace,
};

use std::sync::Arc;

use harness::Harness;

pub async fn run(seed: u64, rounds: u32) -> Trace {
    drive(seed, rounds, false).await.0
}

pub async fn run_private(seed: u64, rounds: u32) -> PrivateRun {
    let (trace, audit) = drive(seed, rounds, true).await;
    PrivateRun { trace, audit }
}

async fn drive(seed: u64, rounds: u32, private: bool) -> (Trace, PrivateAudit) {
    let stranger_pool = (rounds as usize) * 2 + 16;
    let harness = Arc::new(Harness::build(seed, stranger_pool, private));
    harness.boot_surfaces().await;
    let plan = workload::plan(seed, rounds, harness.subjects.len(), private);
    workload::execute(harness, seed, plan, private).await
}

pub fn predict(seed: u64, rounds: u32) -> Projection {
    workload::predict(seed, rounds, false)
}

pub fn predict_private(seed: u64, rounds: u32) -> Projection {
    workload::predict(seed, rounds, true)
}
