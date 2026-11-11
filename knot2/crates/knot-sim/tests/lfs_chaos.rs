mod common;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use knot_git::Layout;
use knot_lfs::{ClaimedSize, DiskStore, LfsOid, LfsStore, LfsStorePath, Pool};
use knot_types::{KnotId, RepoDid};

const REPO_DID: &str = "did:plc:squid";
const KNOT_DID: &str = "did:web:nel.pet";
const MEDIA: &[u8] = b"\xff\x00media that mustn't outlive its repo";
const GRACE: Duration = Duration::from_secs(86_400);
const BACKDATE: Duration = Duration::from_secs(60 * 86_400);

fn did() -> RepoDid {
    RepoDid::new(REPO_DID).unwrap()
}

fn knot() -> KnotId {
    KnotId::new(KNOT_DID).unwrap()
}

fn media_oid() -> LfsOid {
    LfsOid::from_digest(knot_types::Sha256Digest::hash(MEDIA))
}

struct Paths {
    scan: PathBuf,
    store: PathBuf,
}

impl Paths {
    fn under(root: &Path) -> Self {
        Self {
            scan: root.join("repos"),
            store: root.join("lfs"),
        }
    }
}

fn build_fixture(root: &Path) -> Paths {
    let paths = Paths::under(root);
    Layout::new(&paths.scan).create(&did()).unwrap();

    std::fs::create_dir_all(&paths.store).unwrap();
    let store = DiskStore::open(LfsStorePath::new(&paths.store)).unwrap();
    store
        .put(
            Pool::Lfs,
            &did(),
            &media_oid(),
            ClaimedSize::new(MEDIA.len() as u64),
            &mut &MEDIA[..],
        )
        .unwrap();
    let object_path = store
        .object_file(Pool::Lfs, &did(), &media_oid())
        .unwrap()
        .unwrap()
        .1;
    std::fs::OpenOptions::new()
        .write(true)
        .open(object_path)
        .unwrap()
        .set_modified(SystemTime::now() - BACKDATE)
        .unwrap();
    paths
}

fn spawn_worker(paths: &Paths) -> std::process::Child {
    common::spawn_worker(
        "chaos_delete_worker",
        &[
            ("KNOT_CHAOS_ROLE", "delete"),
            ("KNOT_CHAOS_SCAN", paths.scan.to_str().unwrap()),
            ("KNOT_CHAOS_STORE", paths.store.to_str().unwrap()),
        ],
    )
}

#[test]
fn chaos_delete_worker() {
    if std::env::var("KNOT_CHAOS_ROLE").as_deref() != Ok("delete") {
        return;
    }
    Layout::new(std::env::var("KNOT_CHAOS_SCAN").unwrap())
        .remove(&did())
        .unwrap();
    DiskStore::open(LfsStorePath::new(
        std::env::var("KNOT_CHAOS_STORE").unwrap(),
    ))
    .unwrap()
    .remove_repo(&did())
    .unwrap();
}

#[test]
fn kill9_between_delete_steps_never_strands_the_store_prefix() {
    let scratch = tempfile::tempdir().unwrap();

    let warm = build_fixture(&scratch.path().join("warm"));
    let started = Instant::now();
    spawn_worker(&warm).wait().unwrap();
    let full = started.elapsed();
    let warm_store = DiskStore::open(LfsStorePath::new(&warm.store)).unwrap();
    assert_eq!(
        warm_store.probe(Pool::Lfs, &did(), &media_oid()).unwrap(),
        None,
        "an uninterrupted delete removes the store prefix itself"
    );

    let delays = common::kill_delays(full);

    let outcomes: Vec<bool> = delays
        .iter()
        .enumerate()
        .map(|(trial, delay)| {
            let paths = build_fixture(&scratch.path().join(format!("trial-{trial}")));
            let mut child = spawn_worker(&paths);
            std::thread::sleep(*delay);
            let _ = child.kill();
            child.wait().unwrap();

            let index = knot_index::Index::new(&knot(), Layout::new(&paths.scan));
            let hosted: HashSet<RepoDid> = index.hosted_repos().unwrap().into_iter().collect();
            let registered = hosted.contains(&did());

            let store = DiskStore::open(LfsStorePath::new(&paths.store)).unwrap();
            store
                .sweep_orphans(&hosted, GRACE, SystemTime::now())
                .unwrap_or_else(|error| {
                    panic!("trial {trial}: orphan sweep must run after a killed delete: {error}")
                });
            let present = store.probe(Pool::Lfs, &did(), &media_oid()).unwrap().is_some();
            match registered {
                true => assert!(
                    present,
                    "trial {trial}: a still-registered repo's store prefix is never condemned"
                ),
                false => assert!(
                    !present,
                    "trial {trial}: the orphan sweep reclaims the prefix the killed delete left behind"
                ),
            }
            registered
        })
        .collect();

    assert!(
        outcomes.iter().any(|registered| *registered),
        "some trial must die before the repo directory is removed, or the chaos window never opened"
    );
    assert!(
        outcomes.iter().any(|registered| !registered),
        "some trial must remove the repo directory, or the kill delays are all too short"
    );
}
