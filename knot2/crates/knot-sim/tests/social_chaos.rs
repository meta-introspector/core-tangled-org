mod common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use knot_cob::{CobHome, CobStore};
use knot_cobs::{Registration, RegistryChange};
use knot_git::{Layout, Repo};
use knot_index::{Coverage, Index, Resolved, SocialIndex};
use knot_record::chain;
use knot_runtime::OsEntropy;
use knot_secrets::{MasterKey, SealedStore};
use knot_sim::write_pull;
use knot_types::{
    KnotId, ObjectFormat, OwnerDid, RepoDid, RepoName, RepoRkey, TypeName, UnixSeconds,
};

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
    let meta_path = layout.meta_path(&knot()).unwrap();

    let secrets =
        SealedStore::open(root.join("sealed-keys"), &master(), Box::new(OsEntropy)).unwrap();
    secrets.ensure(&knot()).unwrap();
    let signer = secrets.signer(&knot()).unwrap();

    let repo = layout.create(&did()).unwrap();
    write_pull(&repo, &did());
    let mut ticker = jacquard_common::types::tid::Ticker::new();
    futures::executor::block_on(chain::initialize(
        &repo,
        &did(),
        &signer,
        &mut ticker,
        UnixSeconds::new(1),
    ))
    .unwrap();

    let meta = Repo::open(&meta_path).unwrap();
    let store = CobStore::new(&meta);
    store
        .create(
            &CobHome::from(&knot()),
            &RegistryChange::Register(Registration {
                owner: OwnerDid::new(OWNER_DID).unwrap(),
                rkey: RepoRkey::new(REPO_NAME).unwrap(),
                name: RepoName::new(REPO_NAME).unwrap(),
                repo: did(),
                created_at: UnixSeconds::new(1),
                policy: knot_types::ContributionPolicy::default(),
                fostered: false,
                retired_at: None,
                visibility: knot_types::Visibility::default(),
                spindle: None,
            }),
            &signer,
            UnixSeconds::new(1),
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

fn serving_records(social: &SocialIndex, layout: &Layout, repo: &RepoDid, when: &str) -> usize {
    social.for_repo(repo).refresh().unwrap();
    let entries = match social.for_repo(repo).entries() {
        Resolved::Ready(entries) => entries,
        Resolved::Warming => panic!("social projection must be ready after rebuild"),
    };
    let git = layout.open(repo).unwrap();
    let store = CobStore::new(&git);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .build()
        .unwrap();
    let leaves = runtime.block_on(chain::leaves(&git)).unwrap();
    entries
        .iter()
        .map(|entry| {
            let projection = entry.state.serving().map(|version| version.cid());
            let chain_leaf = leaves.get(&entry.address.mst_key()).copied();
            let type_name = TypeName::new(entry.address.collection().as_str()).unwrap();
            let replayed = knot_cobs::social_state(&store, &type_name, entry.object)
                .unwrap()
                .and_then(|(state, _)| {
                    state
                        .object()
                        .and_then(|object| object.version())
                        .map(|version| version.cid())
                });
            assert_eq!(
                projection,
                chain_leaf,
                "{when}: projection and chain leaves differ for {}",
                entry.address.at_uri(repo)
            );
            assert_eq!(
                projection,
                replayed,
                "{when}: projection and a fresh replay differ for {}",
                entry.address.at_uri(repo)
            );
            projection.is_some() as usize
        })
        .sum()
}

#[test]
fn social_chaos() {
    let scratch = tempfile::tempdir().unwrap();

    let warm = scratch.path().join("warm");
    build_target(&warm);
    let started = Instant::now();
    spawn_worker(&warm).wait().unwrap();
    let full = started.elapsed();

    let warm_layout = Layout::new(warm.join("repos"));
    let warm_meta = warm_layout.meta_path(&knot()).unwrap();
    let (warm_index, warm_social) = Index::new(warm_meta, warm_layout.clone()).split_social();
    warm_index.rebuild().unwrap();
    let full_records: usize = warm_index
        .hosted_repos()
        .iter()
        .map(|repo| serving_records(&warm_social, &warm_layout, repo, "warm"))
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
            let meta = layout.meta_path(&knot()).unwrap();
            let (index, social) = Index::new(meta, layout.clone()).split_social();
            index
                .rebuild()
                .unwrap_or_else(|error| panic!("trial {trial}: index must rebuild: {error}"));
            assert_eq!(
                index.coverage().registry,
                Coverage::Ready,
                "trial {trial}: a rebuilt projection is ready"
            );
            let trial_tag = format!("trial {trial}");
            index
                .hosted_repos()
                .iter()
                .map(|repo| serving_records(&social, &layout, repo, &trial_tag))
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
