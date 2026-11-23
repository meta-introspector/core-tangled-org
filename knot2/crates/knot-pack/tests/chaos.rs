use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use knot_git::Layout;
use knot_types::{Oid, RefName, RepoDid};

mod common;
use common::{must, pack_objects, receive_request};

const DID: &str = "did:plc:squid";
const BLOB_BYTES: usize = 32 * 1024 * 1024;
const ACK_LIMIT: Duration = Duration::from_secs(120);
const LINGER: Duration = Duration::from_secs(10);
const POLL_EVERY: Duration = Duration::from_millis(5);

fn incompressible(len: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state & 0xff) as u8
        })
        .collect()
}

struct Seed {
    c1: String,
    c2: String,
    request: std::path::PathBuf,
}

fn build_seed(scratch: &Path) -> Seed {
    let work = scratch.join("work");
    std::fs::create_dir_all(&work).unwrap();
    must(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("base.txt"), "baseline\n").unwrap();
    must(&work, &["add", "-A"]);
    must(&work, &["commit", "-q", "-m", "c1"]);
    let c1 = must(&work, &["rev-parse", "HEAD"]);
    std::fs::write(work.join("big.bin"), incompressible(BLOB_BYTES)).unwrap();
    must(&work, &["add", "-A"]);
    must(&work, &["commit", "-q", "-m", "c2"]);
    let c2 = must(&work, &["rev-parse", "HEAD"]);

    let oids: Vec<String> = must(&work, &["rev-list", "--objects", &c2, "--not", &c1])
        .lines()
        .map(|line| line.split_whitespace().next().unwrap().to_string())
        .collect();
    let pack = pack_objects(&work, &oids);
    let request = scratch.join("c2.request");
    std::fs::write(
        &request,
        receive_request("refs/heads/main", &c1, &c2, &pack),
    )
    .unwrap();
    Seed { c1, c2, request }
}

fn fresh_repo(scratch: &Path, trial: usize, seed: &Seed) -> std::path::PathBuf {
    let scan = scratch.join(format!("scan-{trial}"));
    let layout = Layout::new(&scan);
    let did = RepoDid::new(DID).unwrap();
    layout.create(&did).unwrap();
    let bare = layout.repo_path(&did).unwrap();
    must(
        scratch.join("work").as_path(),
        &[
            "push",
            "-q",
            bare.to_str().unwrap(),
            &format!("{}:refs/heads/main", seed.c1),
        ],
    );
    scan
}

fn spawn_worker(scan: &Path, request: &Path, ack: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "chaos_receive_worker", "--nocapture"])
        .env("KNOT_CHAOS_ROLE", "worker")
        .env("KNOT_CHAOS_SCAN", scan)
        .env("KNOT_CHAOS_REQUEST", request)
        .env("KNOT_CHAOS_ACK", ack)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn chaos worker")
}

fn main_tip(scan: &Path) -> Option<Oid> {
    let layout = Layout::new(scan);
    let repo = layout
        .open(&RepoDid::new(DID).unwrap())
        .expect("repo must reopen cleanly after a kill");
    repo.find_ref(&RefName::new("refs/heads/main").unwrap())
        .expect("references must be readable after a kill")
}

struct Worker {
    child: Child,
    scan: PathBuf,
    ack: PathBuf,
    started: Instant,
}

fn launch(scratch: &Path, trial: usize, seed: &Seed) -> Worker {
    let scan = fresh_repo(scratch, trial, seed);
    let ack = scratch.join(format!("acked-{trial}"));
    let started = Instant::now();
    let child = spawn_worker(&scan, &seed.request, &ack);
    Worker {
        child,
        scan,
        ack,
        started,
    }
}

fn wait_for_ack(worker: &mut Worker) {
    let deadline = worker.started + ACK_LIMIT;
    std::iter::repeat(())
        .map(|_| std::thread::sleep(POLL_EVERY))
        .take_while(|_| {
            Instant::now() < deadline
                && !worker.ack.exists()
                && worker.child.try_wait().unwrap().is_none()
        })
        .count();
    assert!(
        worker.ack.exists(),
        "worker died for {ACK_LIMIT:?} before acking receival"
    );
}

fn kill(worker: &mut Worker) {
    let _ = worker.child.kill();
    worker.child.wait().unwrap();
}

fn checked_tip(trial: usize, scan: &Path, c1: Oid, c2: Oid) -> Oid {
    let bare = Layout::new(scan)
        .repo_path(&RepoDid::new(DID).unwrap())
        .unwrap();
    knot_fixtures::fsck(&bare).unwrap_or_else(|errors| {
        panic!("trial {trial}: killed a receival which gives us a corrupt git repo:\n{errors}")
    });
    let tip = main_tip(scan).unwrap_or_else(|| {
        panic!("trial {trial}: main exploded/disappeared after kill, acked ref was lost")
    });
    assert!(
        tip == c1 || tip == c2,
        "trial {trial}: main must have either acked baseline or complete tip, not some shit value; we got {tip}"
    );
    tip
}

#[test]
fn chaos_receive_worker() {
    if std::env::var("KNOT_CHAOS_ROLE").as_deref() != Ok("worker") {
        return;
    }
    let scan = std::env::var("KNOT_CHAOS_SCAN").unwrap();
    let request = std::env::var("KNOT_CHAOS_REQUEST").unwrap();
    let layout = Layout::new(&scan);
    let repo = layout.open(&RepoDid::new(DID).unwrap()).unwrap();
    let body = std::fs::read(&request).unwrap();
    let _ = knot_pack::receive_pack(&repo, &body);
    std::fs::write(std::env::var("KNOT_CHAOS_ACK").unwrap(), "").unwrap();
    std::thread::sleep(LINGER);
}

#[test]
fn kill9_during_receive_pack_leaves_a_consistent_repo() {
    let scratch = tempfile::tempdir().unwrap();
    let seed = build_seed(scratch.path());
    let c1 = Oid::from_hex(&seed.c1).unwrap();
    let c2 = Oid::from_hex(&seed.c2).unwrap();
    let mut warm = launch(scratch.path(), 9000, &seed);
    wait_for_ack(&mut warm);
    let full = warm.started.elapsed();
    kill(&mut warm);
    assert_eq!(
        checked_tip(9000, &warm.scan, c1, c2),
        c2,
        "completed tip must survive being killed after receive"
    );

    let fractions = [0.30, 0.45, 0.55, 0.62, 0.70, 0.78, 0.85, 0.92, 1.05, 1.25];
    let delays: Vec<Duration> = std::iter::once(Duration::from_millis(2))
        .chain(std::iter::once(Duration::from_millis(5)))
        .chain(fractions.iter().map(|fraction| full.mul_f64(*fraction)))
        .collect();

    let outcomes: Vec<Oid> = delays
        .iter()
        .enumerate()
        .map(|(trial, delay)| {
            let mut worker = launch(scratch.path(), trial, &seed);
            std::thread::sleep(*delay);
            kill(&mut worker);
            checked_tip(trial, &worker.scan, c1, c2)
        })
        .collect();
    assert!(
        outcomes.contains(&c1),
        "trials weren't actually interrupted before ref update; chaos window never opened, so tests weren't properly tested"
    );
}
