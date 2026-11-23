use std::error::Error;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use knot_git::{Haves, Repo, Wants};
use knot_maintenance::{
    FullRepackInterval, GeometricFactor, Options, PruneGrace, ReflogRetention, run_repo,
};
use knot_types::{ObjectCount, Oid, UnixSeconds};

const USAGE: &str = "usage:
  maint-bench maintain <repo> [--no-bitmap] [--no-commit-graph] [--no-midx]
  maint-bench clone <repo> [--walk] [--threads N]
  maint-bench fetch <repo> --behind N [--bitmap] [--threads N]
  maint-bench ingest <repo> <pack>";

#[allow(
    clippy::print_stdout,
    reason = "bench stuff is allowed to print stdout"
)]
fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(case), Some(path)) = (args.first(), args.get(1)) else {
        return Err(USAGE.into());
    };
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let value = |name: &str| -> Result<Option<usize>, Box<dyn Error>> {
        match args.iter().position(|arg| arg == name) {
            Some(at) => Ok(Some(args.get(at + 1).ok_or(USAGE)?.parse()?)),
            None => Ok(None),
        }
    };
    let threads = value("--threads")?.unwrap_or(1);

    let started = Instant::now();
    let detail = match case.as_str() {
        "maintain" => maintain(
            path,
            !flag("--no-bitmap"),
            !flag("--no-commit-graph"),
            !flag("--no-midx"),
        )?,
        "clone" => select_concurrently(path, threads, |repo| {
            let wants: Vec<Oid> = repo
                .references()?
                .into_iter()
                .map(|record| record.target)
                .collect();
            select(repo, &wants, &[], !flag("--walk"))
        })?,
        "fetch" => {
            let behind = value("--behind")?.ok_or(USAGE)?;
            select_concurrently(path, threads, |repo| {
                let head = Oid::from(repo.git().head_id()?.detach());
                let have = first_parent_ancestor(repo, head, behind)?;
                select(repo, &[head], &[have], flag("--bitmap"))
            })?
        }
        "ingest" => {
            let repo = Repo::open(path)?;
            let pack = std::fs::read(args.get(2).ok_or(USAGE)?)?;
            knot_pack::ingest_pack(
                &repo.objects_dir(),
                &pack,
                &knot_pack::PackLimits::default(),
                repo.object_format().kind(),
            )?;
            String::new()
        }
        _ => return Err(USAGE.into()),
    };
    println!(
        "case={case} threads={threads} elapsed_ms={} {detail}",
        started.elapsed().as_millis()
    );
    Ok(())
}

fn maintain(
    path: &str,
    bitmap: bool,
    commit_graph: bool,
    multi_pack_index: bool,
) -> Result<String, Box<dyn Error>> {
    let options = Options {
        repack_max_objects: ObjectCount::new(16_000_000),
        geometric_factor: GeometricFactor::new(2),
        loose_threshold: ObjectCount::new(6700),
        prune_grace: PruneGrace::from_secs(1_209_600),
        full_repack_interval: FullRepackInterval::from_secs(432_000),
        reflog_floor: ReflogRetention::from_secs(7_776_000),
        commit_graph,
        multi_pack_index,
        bitmap,
    };
    let now = UnixSeconds::new(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64);
    let report = run_repo(&Repo::open(path)?, now, &options)?;
    Ok(format!("report={report:?}"))
}

fn select_concurrently(
    path: &str,
    threads: usize,
    run: impl Fn(&Repo) -> Result<String, Box<dyn Error>> + Sync,
) -> Result<String, Box<dyn Error>> {
    let results: Vec<Result<String, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    Repo::open(path)
                        .map_err(Into::into)
                        .and_then(|repo| run(&repo))
                        .map_err(|error| error.to_string())
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("selection thread panicked"))
            .collect()
    });
    results
        .into_iter()
        .next()
        .expect("at least one thread")
        .map_err(Into::into)
}

fn select(
    repo: &Repo,
    wants: &[Oid],
    haves: &[Oid],
    bitmap: bool,
) -> Result<String, Box<dyn Error>> {
    if bitmap
        && let Some(objects) =
            knot_git::reachable_via_bitmap(repo, Wants::new(wants), Haves::new(haves))?
    {
        return Ok(format!("path=bitmap objects={}", objects.len()));
    }
    let objects = repo.select_pack_objects(Wants::new(wants), Haves::new(haves))?;
    Ok(format!("path=walk objects={}", objects.len()))
}

fn first_parent_ancestor(
    repo: &Repo,
    mut commit: Oid,
    steps: usize,
) -> Result<Oid, Box<dyn Error>> {
    for _ in 0..steps {
        let parent = repo
            .git()
            .find_commit(commit.object_id())?
            .parent_ids()
            .next();
        commit = Oid::from(parent.ok_or("history is shorter than --behind")?.detach());
    }
    Ok(commit)
}
