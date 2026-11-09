use futures::future::join_all;
use knot_sim::{PrivateRun, Trace};

const SEEDS: [u64; 6] = [1, 7, 13, 42, 99, 2026];
const ROUNDS: u32 = 32;

async fn runs() -> Vec<PrivateRun> {
    join_all(SEEDS.map(|seed| knot_sim::run_private(seed, ROUNDS))).await
}

fn total(runs: &[PrivateRun], count: impl Fn(&PrivateRun) -> usize) -> usize {
    runs.iter().map(count).sum()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_private_surface_never_leaks_across_seeds() {
    let runs = runs().await;

    SEEDS.iter().zip(&runs).for_each(|(seed, run)| {
        let shown: Vec<&String> = run.audit.violations.iter().take(8).collect();
        assert!(
            run.audit.violations.is_empty(),
            "seed {seed}: {} violations, first ones: {shown:#?}",
            run.audit.violations.len()
        );
    });

    assert!(
        total(&runs, |run| run.audit.private_repos) > 0,
        "no seed made a private repo"
    );
    assert!(
        total(&runs, |run| run.audit.stranger_observations) > 0,
        "no stranger observation was scanned"
    );
    assert!(
        total(&runs, |run| run.audit.indexer_allowed) > 0,
        "no indexer read of a private repo was allowed"
    );
    assert!(
        total(&runs, |run| run.audit.indexer_denied) > 0,
        "no indexer read of a private repo was denied"
    );
    assert!(
        total(&runs, |run| run.audit.member_reads) > 0,
        "no member read a private repo"
    );
    assert!(
        total(&runs, |run| run.audit.drained_frames) > 0,
        "the firehose replay never carried a frame"
    );
    assert!(
        total(&runs, |run| run.audit.listed_repos) > 0,
        "listRepos never listed a repo"
    );
    assert!(
        total(&runs, |run| run.audit.private_cids) > 0,
        "no private chain cid was ever searched for"
    );
    assert!(
        total(&runs, |run| run.audit.lapses) > 0,
        "no covered repo ever lapsed, so the ttl never ran out"
    );
    assert!(
        runs.iter()
            .any(|run| run.trace.steps.iter().any(|step| step.actor == "operator")),
        "the non-owner knot admin never probed the private surface"
    );
    for op in [
        "readDescribeRepo",
        "readListRefs",
        "readGetRepo",
        "readGetTree",
        "readGetBlob",
        "readListBranches",
        "readListCommits",
        "readListLanguages",
        "readListRecords",
        "readGetLatestCommit",
        "readGetRepoStatus",
        "readListRepoOps",
        "readInfoRefs",
    ] {
        assert!(
            runs.iter()
                .any(|run| run.trace.steps.iter().any(|step| step.op == op)),
            "private read surface {op} was never exercised across the seed runs"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_executed_private_state_matches_the_model_every_round() {
    let runs = runs().await;

    SEEDS.iter().zip(&runs).for_each(|(seed, run)| {
        let model = knot_sim::predict_private(*seed, ROUNDS);
        let last = run.trace.snapshots.last().expect("at least one round");
        let mut private: Vec<_> = last
            .collaborators
            .iter()
            .zip(&model.private)
            .filter(|(_, private)| **private)
            .map(|(roster, _)| roster.repo.clone())
            .collect();
        private.sort();
        assert_eq!(
            last.private, private,
            "seed {seed}: the registry's private repos must be the ones the model made private"
        );
        assert_eq!(
            last.collaborators
                .iter()
                .map(|roster| &roster.subjects)
                .collect::<Vec<_>>(),
            model.collaborators.iter().collect::<Vec<_>>(),
            "seed {seed}: collaborators, with removals, must match the model"
        );
    });

    assert!(
        runs.iter().any(|run| run
            .trace
            .snapshots
            .iter()
            .any(|snap| !snap.covered.is_empty())),
        "no round ever had a covered private repo, so the lease check compared nothing"
    );
    assert!(
        runs.iter().any(|run| run
            .trace
            .steps
            .iter()
            .any(|step| step.op == "removeCollaborator")),
        "no collaborator was ever removed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_seed_replays_a_private_run_to_an_identical_trace() {
    let first: Vec<Trace> = join_all(
        SEEDS[..3]
            .iter()
            .map(|seed| knot_sim::run_private(*seed, ROUNDS)),
    )
    .await
    .into_iter()
    .map(|run| run.trace)
    .collect();
    let second: Vec<Trace> = join_all(
        SEEDS[..3]
            .iter()
            .map(|seed| knot_sim::run_private(*seed, ROUNDS)),
    )
    .await
    .into_iter()
    .map(|run| run.trace)
    .collect();

    SEEDS
        .iter()
        .zip(first.iter().zip(&second))
        .for_each(|(seed, (one, two))| {
            assert_eq!(one, two, "seed {seed} must replay its private run exactly");
        });
    assert!(
        first
            .iter()
            .any(|trace| trace.steps.iter().any(|step| step.op == "listSpaces")),
        "the private ops never ran, so the replay compared nothing new"
    );
}
