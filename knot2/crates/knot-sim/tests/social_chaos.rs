mod common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use knot_git::Layout;
use knot_index::{Index, RepoIndex};
use knot_runtime::OsEntropy;
use knot_secrets::{MasterKey, SealedStore};
use knot_sim::write_pull;
use knot_types::{KnotId, ObjectFormat, OwnerDid, RecordBody, RepoDid, RepoName, UnixSeconds};

const KNOT_HOST: &str = "knot.nel.pet";
const ADMIN_DID: &str = "did:web:admin.nel.pet";
const OWNER_DID: &str = "did:plc:nel";
const REPO_DID: &str = "did:plc:squid";
const REPO_NAME: &str = "anemone";
const MASTER_KEY: [u8; 32] = [7u8; 32];
const SEED: u64 = 1;
const ROUNDS: u32 = 12;

fn knot() -> KnotId {
    KnotId::new(format!("did:web:{KNOT_HOST}")).unwrap()
}

fn did() -> RepoDid {
    RepoDid::new(REPO_DID).unwrap()
}

fn master() -> MasterKey {
    MasterKey::new(MASTER_KEY).unwrap()
}

fn build_target(root: &Path) {
    let repos = root.join("repos");
    std::fs::create_dir_all(&repos).unwrap();
    let layout = Layout::new(&repos)
        .with_object_format(ObjectFormat::SHA1)
        .reserving_meta(&knot())
        .unwrap();
    layout.bootstrap_meta(&knot()).unwrap();

    let secrets =
        SealedStore::open(root.join("sealed-keys"), &master(), Box::new(OsEntropy)).unwrap();
    secrets.ensure(&knot()).unwrap();
    let signer = secrets.signer(&knot()).unwrap();

    let repo = layout.create(&did()).unwrap();
    write_pull(&repo, &did());

    let body = knot_record::manifest::ManifestRecord::new(
        OwnerDid::new(OWNER_DID).unwrap(),
        RepoName::new(REPO_NAME).unwrap(),
        knot_record::manifest::ManifestMeta::default(),
        UnixSeconds::new(1),
        OwnerDid::new(OWNER_DID).unwrap().into(),
    )
    .unwrap()
    .body()
    .unwrap();
    let address = knot_types::RecordAddress::new(
        knot_record::manifest::manifest_collection(),
        knot_types::RecordRkey::new(knot_record::manifest::MANIFEST_RKEY).unwrap(),
    );
    Index::new(&knot(), layout.clone())
        .seed_record(
            &did(),
            &address,
            &body,
            &knot_record::CommitSigner::new(&signer),
        )
        .unwrap();

    let config = format!(
        "[server]\nhostname = \"{KNOT_HOST}\"\nadmins = [\"{ADMIN_DID}\"]\nssh_host_key_file = \"{keyfile}\"\n\n[repo]\nscan_path = \"{repos}\"\n\n[lfs]\nstore_path = \"{lfs}\"\n\n[secrets]\nsealed_key_file = \"{sealed}\"\nmaster_key_env = \"KNOT_MASTER_KEY\"\n\n[atproto]\nplc_directory = \"https://plc.directory\"\n\n[contact]\nemail = \"knot@{KNOT_HOST}\"\n\n[git]\nobject_format = \"sha1\"\n",
        keyfile = root.join("ssh_host_key").display(),
        repos = root.join("repos").display(),
        lfs = root.join("lfs").display(),
        sealed = root.join("sealed-keys").display(),
    );
    std::fs::create_dir_all(root.join("lfs")).unwrap();
    std::fs::write(root.join("config.toml"), config).unwrap();
}

fn spawn_worker(target: &Path) -> std::process::Child {
    let seed = SEED.to_string();
    let rounds = ROUNDS.to_string();
    let master_key = STANDARD.encode(MASTER_KEY);
    common::spawn_worker(
        "social_chaos_worker",
        &[
            ("KNOT_CHAOS_ROLE", "social"),
            ("KNOT_CHAOS_TARGET", target.to_str().unwrap()),
            ("KNOT_CHAOS_SEED", &seed),
            ("KNOT_CHAOS_ROUNDS", &rounds),
            ("KNOT_MASTER_KEY", &master_key),
        ],
    )
}

fn boot_target(target: &Path) {
    let master_key = STANDARD.encode(MASTER_KEY);
    let status = Command::new(env!("CARGO_BIN_EXE_knot-sim"))
        .args(["--target", target.to_str().unwrap(), "--in-place", "1", "0"])
        .env("KNOT_MASTER_KEY", master_key)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn boot")
        .wait()
        .expect("boot process reap");
    assert!(status.success(), "boot command must exit clean");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn social_chaos_worker() {
    if std::env::var("KNOT_CHAOS_ROLE").as_deref() != Ok("social") {
        return;
    }
    let target = std::env::var("KNOT_CHAOS_TARGET").unwrap();
    let seed: u64 = std::env::var("KNOT_CHAOS_SEED").unwrap().parse().unwrap();
    let rounds: u32 = std::env::var("KNOT_CHAOS_ROUNDS").unwrap().parse().unwrap();
    knot_sim::run_realdata(Path::new(&target), seed, rounds)
        .await
        .unwrap();
}

/// Standing records at the repo's tip, after checking its MST against the signed root.
fn serving_records(index: &Index, repo: &RepoDid, when: &str) -> usize {
    let handle = index.ensure_repo_index(repo).unwrap();
    let mut guard = handle.lock().unwrap();
    let RepoIndex { store, mst, .. } = &mut *guard;
    let Some(snapshot) = futures::executor::block_on(store.verified_tip_snapshot(mst))
        .unwrap_or_else(|error| panic!("{when}: {} tip must verify: {error}", repo.as_str()))
    else {
        return 0;
    };
    store
        .record_oids_changed_since(&snapshot, None)
        .unwrap()
        .into_iter()
        .filter(|(address, _)| {
            let bytes = store.record_bytes_at(&snapshot, address).unwrap().unwrap();
            !RecordBody::new(bytes).unwrap().is_tombstone()
        })
        .count()
}

#[test]
fn social_chaos() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _runtime = runtime.enter();
    let scratch = tempfile::tempdir().unwrap();

    let warm = scratch.path().join("warm");
    build_target(&warm);
    let started = Instant::now();
    spawn_worker(&warm).wait().unwrap();
    let full = started.elapsed();

    let warm_layout = Layout::new(warm.join("repos"));
    let warm_index = Index::new(&knot(), warm_layout.clone());
    warm_index.rebuild().unwrap();
    let full_records: usize = warm_index
        .hosted_repos()
        .unwrap()
        .iter()
        .map(|repo| serving_records(&warm_index, repo, "warm"))
        .sum();

    let delays = common::kill_delays(full);

    let outcomes: Vec<usize> = delays
        .iter()
        .enumerate()
        .map(|(trial, delay)| {
            let target = scratch.path().join(format!("trial-{trial}"));
            build_target(&target);
            let mut child = spawn_worker(&target);
            std::thread::sleep(*delay);
            let _ = child.kill();
            child.wait().unwrap();
            boot_target(&target);

            let layout = Layout::new(target.join("repos"));
            let index = Index::new(&knot(), layout.clone());
            index
                .rebuild()
                .unwrap_or_else(|error| panic!("trial {trial}: index must rebuild: {error}"));
            let trial_tag = format!("trial {trial}");
            index
                .hosted_repos()
                .unwrap()
                .iter()
                .map(|repo| serving_records(&index, repo, &trial_tag))
                .sum()
        })
        .collect();

    assert!(
        outcomes.iter().any(|records| *records < full_records),
        "some trial must be killed before every social write is stored, or the kill delays are all too long"
    );
    assert!(
        outcomes.contains(&full_records),
        "some trial must reach the full social write set, or the kill delays are all too short"
    );
}
