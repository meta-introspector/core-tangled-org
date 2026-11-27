use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use knot_cob::{CobHome, CobStore};
use knot_cobs::{
    BlocklistChange, CollaboratorsChange, Grant, MembersChange, Registration, RegistryChange,
    Removal,
};
use knot_git::{Layout, Repo};
use knot_index::Index;
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{AccountDid, KnotId, OwnerDid, RepoDid, RepoName, RepoRkey, UnixSeconds};
use tempfile::TempDir;

mod common;

use common::{
    Accounts, OWNER_DID, OWNER_HANDLE, PRIVATE_DID, claim_ready, exec_offering_only, forever, git,
    git_ssh, held_receive, held_session, keygen, launch_naming_indexers, push, seed_work,
    ssh_exec_as, url,
};

const PUBLIC_DID: &str = "did:plc:squid";
const PRIVATE_NAME: &str = "barnacle";
const MEMBER: &str = "did:plc:olaren";
const BLOCKED: &str = "did:plc:teq";
const BYSTANDER: &str = "did:plc:bailey";
// both indexers collaborate on both repos
const INDEXER: &str = "did:plc:bobbin";
const NAMED_INDEXER: &str = "did:plc:cormorant";

fn account(did: &str) -> AccountDid {
    AccountDid::new(did).unwrap()
}

fn offered(line: &str) -> knot_types::OfferedKey {
    knot_types::OfferedKey::from_bytes(
        russh::keys::ssh_key::PublicKey::from_openssh(line)
            .unwrap()
            .to_bytes()
            .unwrap(),
    )
}

struct Cove {
    scratch: TempDir,
    port: u16,
    layout: Layout,
    index: Arc<Index>,
    signer: K256Signer,
    roster_cob: knot_types::CobId,
    blocklist_cob: knot_types::CobId,
    owner_key: String,
    member_key: String,
    blocked_key: String,
    stranger_key: String,
    ghost_key: String,
    indexer_key: String,
    named_indexer_key: String,
    in_process: bool,
}

async fn cove() -> Cove {
    let scratch = tempfile::tempdir().unwrap();
    let (owner_key, owner_line) = keygen(scratch.path(), "owner");
    let (member_key, member_line) = keygen(scratch.path(), "member");
    let (blocked_key, blocked_line) = keygen(scratch.path(), "blocked");
    let (stranger_key, stranger_line) = keygen(scratch.path(), "stranger");
    let (ghost_key, _) = keygen(scratch.path(), "ghost");
    let (indexer_key, indexer_line) = keygen(scratch.path(), "indexer");
    let (named_indexer_key, named_indexer_line) = keygen(scratch.path(), "named");

    let meta_path = scratch.path().join("meta");
    Repo::create(&meta_path).unwrap();
    let layout = Layout::new(scratch.path().join("repos"));
    let public = RepoDid::new(PUBLIC_DID).unwrap();
    let private = RepoDid::new(PRIVATE_DID).unwrap();
    layout.create(&public).unwrap();
    let git_private = layout.create(&private).unwrap();
    let git_public = layout.open(&public).unwrap();

    let signer = K256Signer::generate(&SeededEntropy::new(2));
    let meta = Repo::open(&meta_path).unwrap();
    let store = CobStore::new(&meta);
    let knot_home = CobHome::from(&KnotId::new("did:web:nel.pet").unwrap());
    let at = UnixSeconds::new;
    let registration = |name: &str, repo: &RepoDid, visibility| {
        Registration::new(
            OwnerDid::new(OWNER_DID).unwrap(),
            RepoRkey::new(name).unwrap(),
            RepoName::new(name).unwrap(),
            repo.clone(),
            at(1),
            knot_types::ContributionPolicy::default(),
            visibility,
            None,
        )
    };
    let registry = store
        .create(
            &knot_home,
            &RegistryChange::Register(registration(
                "anemone",
                &public,
                knot_types::Visibility::Public,
            )),
            &signer,
            at(1),
        )
        .unwrap();
    store
        .update(
            &knot_home,
            registry.object,
            &RegistryChange::Register(registration(
                PRIVATE_NAME,
                &private,
                knot_types::Visibility::Private,
            )),
            &signer,
            at(2),
        )
        .unwrap();
    let grant = |subject: &str| Grant {
        subject: account(subject),
        added_by: account(OWNER_DID),
        created_at: at(1),
    };
    store
        .create(
            &knot_home,
            &MembersChange::Add(grant(MEMBER)),
            &signer,
            at(1),
        )
        .unwrap();
    let blocklist = store
        .create(
            &knot_home,
            &BlocklistChange::Add(grant(BLOCKED)),
            &signer,
            at(1),
        )
        .unwrap();
    let roster = CobStore::new(&git_private);
    let created = roster
        .create(
            &CobHome::from(&private),
            &CollaboratorsChange::Add(grant(MEMBER)),
            &signer,
            at(1),
        )
        .unwrap();
    roster
        .update(
            &CobHome::from(&private),
            created.object,
            &CollaboratorsChange::Add(grant(BLOCKED)),
            &signer,
            at(1),
        )
        .unwrap();
    roster
        .update(
            &CobHome::from(&private),
            created.object,
            &CollaboratorsChange::Add(grant(INDEXER)),
            &signer,
            at(1),
        )
        .unwrap();
    roster
        .update(
            &CobHome::from(&private),
            created.object,
            &CollaboratorsChange::Add(grant(NAMED_INDEXER)),
            &signer,
            at(1),
        )
        .unwrap();
    let public_roster = CobStore::new(&git_public);
    let listed = public_roster
        .create(
            &CobHome::from(&public),
            &CollaboratorsChange::Add(grant(INDEXER)),
            &signer,
            at(1),
        )
        .unwrap();
    public_roster
        .update(
            &CobHome::from(&public),
            listed.object,
            &CollaboratorsChange::Add(grant(NAMED_INDEXER)),
            &signer,
            at(1),
        )
        .unwrap();
    // what the knot's ban leaves behind: banned, and no longer a collaborator
    roster
        .update(
            &CobHome::from(&private),
            created.object,
            &CollaboratorsChange::Remove(Removal {
                subject: account(BLOCKED),
            }),
            &signer,
            at(2),
        )
        .unwrap();

    let index = Arc::new(Index::new(meta_path, layout.clone()));
    index.rebuild().unwrap();
    index.warm_collaborators();
    let keys = index.keys();
    keys.record(&account(OWNER_DID), vec![offered(&owner_line)], forever());
    keys.record(&account(MEMBER), vec![offered(&member_line)], forever());
    keys.record(&account(BLOCKED), vec![offered(&blocked_line)], forever());
    keys.record(&account(INDEXER), vec![offered(&indexer_line)], forever());
    keys.record(
        &account(NAMED_INDEXER),
        vec![offered(&named_indexer_line)],
        forever(),
    );
    keys.record(
        &account(BYSTANDER),
        vec![offered(&stranger_line), offered(&owner_line)],
        forever(),
    );
    claim_ready(&index);

    let published = Accounts::publishing(HashMap::from([
        (account(OWNER_DID), vec![owner_line.clone()]),
        (account(MEMBER), vec![member_line.clone()]),
        (account(BLOCKED), vec![blocked_line]),
        (account(BYSTANDER), vec![stranger_line, owner_line]),
        (account(INDEXER), vec![indexer_line]),
        (account(NAMED_INDEXER), vec![named_indexer_line]),
    ]))
    .listening_as_indexers(HashSet::from([account(INDEXER)]));
    let named = knot_types::Indexer::new(
        knot_types::ServiceDid::new(NAMED_INDEXER).unwrap(),
        vec![knot_types::Nsid::new_owned("com.atproto.sync.getRepo").unwrap()],
    )
    .unwrap();
    let port = launch_naming_indexers(
        &scratch.path().join("hostkey"),
        layout.clone(),
        Arc::clone(&index),
        published,
        knot_types::Indexers::new(vec![named]).unwrap(),
    )
    .await;
    Cove {
        scratch,
        port,
        layout,
        index,
        signer,
        roster_cob: created.object,
        blocklist_cob: blocklist.object,
        owner_key,
        member_key,
        blocked_key,
        stranger_key,
        ghost_key,
        indexer_key,
        named_indexer_key,
        in_process: false,
    }
}

impl Cove {
    fn url(&self, repo: &str) -> String {
        url(self.port, repo)
    }

    async fn seed(&self) -> String {
        let work = self.scratch.path().join("work");
        let head = seed_work(&work);
        let (ok, out) = push(&work, &self.url(PRIVATE_DID), &self.owner_key, &["main"]).await;
        assert!(ok, "the owner seeds the private repo:\n{out}");
        head
    }

    fn refused_keys(&self) -> [(&'static str, &str); 3] {
        [
            ("stranger", &self.stranger_key),
            ("unpublished key", &self.ghost_key),
            ("blocked collaborator", &self.blocked_key),
        ]
    }

    async fn ask(&self, key: &str, service: &str, path: &str) -> (Option<i32>, String, String) {
        self.ask_as("git", key, service, path).await
    }

    async fn ask_as(
        &self,
        user: &str,
        key: &str,
        service: &str,
        path: &str,
    ) -> (Option<i32>, String, String) {
        let suffix = match service {
            "git-lfs-transfer-download" => " download",
            "git-lfs-transfer-upload" => " upload",
            _ => "",
        };
        let program = service
            .trim_end_matches("-download")
            .trim_end_matches("-upload");
        let command = format!("{program} '/{path}'{suffix}");
        let (code, stdout, stderr) = match self.in_process {
            true => exec_offering_only(user, key, self.port, command).await,
            false => ssh_exec_as(user, key, self.port, command).await,
        };
        (
            code,
            stdout.replace(path, "<repo>"),
            without_host_warning(&stderr).replace(path, "<repo>"),
        )
    }
}

async fn clone_over_ssh(key: String, url: String, to: std::path::PathBuf) -> (bool, String) {
    let (ok, out) = git_ssh(
        Path::new("/tmp"),
        &key,
        &["clone", "-q", &url, to.to_str().unwrap()],
    )
    .await;
    (ok, without_host_warning(&out).replace(&url, "<url>"))
}

// ssh prints a known-hosts line with the random port on every first connect
fn without_host_warning(stderr: &str) -> String {
    stderr
        .split_inclusive('\n')
        .filter(|line| !line.contains("Permanently added"))
        .collect()
}

const NOT_FOUND: &str = "knot: repository not found\n";
const NO_KEY: &str = "git@127.0.0.1: Permission denied (publickey).\r\n";
const PUSH_DENIED: &str = "knot: you aren't authorized to push to this repository.\n";

// what a missing repo answers each kind of key. an unpublished key never gets past the handshake
fn missing_for(who: &str) -> (Option<i32>, String, String) {
    match who {
        "unpublished key" => (Some(255), String::new(), NO_KEY.into()),
        _ => (Some(1), String::new(), NOT_FOUND.into()),
    }
}

fn address_forms() -> Vec<(String, String)> {
    let named = |owner: &str, name: &str| format!("{owner}/{name}");
    vec![
        (PRIVATE_DID.into(), "did:plc:nope".into()),
        (named(OWNER_DID, PRIVATE_NAME), named(OWNER_DID, "nope")),
        (
            named(OWNER_DID, &format!("{PRIVATE_NAME}.git")),
            named(OWNER_DID, "nope.git"),
        ),
        (
            named(OWNER_HANDLE, PRIVATE_NAME),
            named(OWNER_HANDLE, "nope"),
        ),
        (
            named(OWNER_HANDLE, &format!("{PRIVATE_NAME}.git")),
            named(OWNER_HANDLE, "nope.git"),
        ),
    ]
}

const SERVICES: [&str; 5] = [
    "git-upload-pack",
    "git-upload-archive",
    "git-receive-pack",
    "git-lfs-transfer-download",
    "git-lfs-transfer-upload",
];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_repo_over_ssh_answers_everyone_not_allowed_like_a_missing_repo_in_every_address_form()
 {
    let cove = cove().await;
    cove.seed().await;

    let mut compared = 0;
    for (hidden, ghost) in address_forms() {
        for service in SERVICES {
            for (who, key) in cove.refused_keys() {
                let missing = cove.ask(key, service, &ghost).await;
                assert_eq!(
                    missing,
                    missing_for(who),
                    "{who} on a missing repo {ghost} via {service}"
                );
                assert_eq!(
                    cove.ask(key, service, &hidden).await,
                    missing,
                    "{who} on {service} {hidden} vs a missing repo"
                );
                compared += 1;
            }
        }
    }
    assert_eq!(compared, address_forms().len() * SERVICES.len() * 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clone_of_a_private_repo_over_ssh_fails_like_a_clone_of_a_missing_one_for_everyone_not_allowed()
 {
    let cove = cove().await;
    let head = cove.seed().await;
    let scratch = cove.scratch.path();
    let clone = |key: &str, url: &str, label: &str| {
        clone_over_ssh(key.to_string(), url.to_string(), scratch.join(label))
    };

    let mut refused = 0;
    let mut cloned = 0;
    for (hidden, ghost) in address_forms() {
        let (url, ghost_url) = (cove.url(&hidden), cove.url(&ghost));
        for (who, key) in cove.refused_keys() {
            let (ok, missing) = clone(key, &ghost_url, "gone").await;
            assert!(!ok, "{who} can't clone a missing repo");
            let (ok, out) = clone(key, &url, "gone").await;
            assert!(!ok, "{who} must not clone {hidden}");
            assert_eq!(
                out.replace(&hidden, "<repo>"),
                missing.replace(&ghost, "<repo>"),
                "{who} cloning {hidden} vs a missing repo"
            );
            let wanted = match who {
                "unpublished key" => "Permission denied (publickey)",
                _ => "knot: repository not found",
            };
            assert!(out.contains(wanted), "{who}'s clone says:\n{out}");
            refused += 1;
        }
        for (who, key) in [("owner", &cove.owner_key), ("member", &cove.member_key)] {
            let (ok, out) = clone(key, &url, &format!("clone_{who}_{cloned}")).await;
            assert!(ok, "the {who} clones {hidden}:\n{out}");
            let cloned_to = scratch.join(format!("clone_{who}_{cloned}"));
            let (_, tip) = git(&cloned_to, &[], &["rev-parse", "HEAD"]);
            assert_eq!(tip.trim(), head);
            cloned += 1;
        }
    }
    assert_eq!(refused, address_forms().len() * 3);
    assert_eq!(cloned, address_forms().len() * 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_key_gets_a_real_answer_from_every_ssh_service_on_a_private_repo() {
    let cove = cove().await;
    let head = cove.seed().await;

    let mut answered = 0;
    for (hidden, _) in address_forms() {
        for service in SERVICES {
            let missing = missing_for("stranger");
            for (who, key) in [("owner", &cove.owner_key), ("member", &cove.member_key)] {
                let answer = cove.ask(key, service, &hidden).await;
                assert_ne!(
                    answer, missing,
                    "{who} on {service} {hidden} is not turned away"
                );
                if service == "git-upload-pack" || service == "git-receive-pack" {
                    assert!(
                        answer.1.contains(&head) && answer.1.contains("refs/heads/main"),
                        "{who} sees the refs of {hidden} on {service}:\n{answer:?}"
                    );
                }
                answered += 1;
            }
        }
    }
    assert!(answered > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_a_collaborator_immediately_turns_every_ssh_service_into_the_missing_answer() {
    let cove = cove().await;
    let head = cove.seed().await;
    let before = cove
        .ask(&cove.member_key, "git-upload-pack", PRIVATE_DID)
        .await;
    assert!(
        before.1.contains(&head),
        "collaborator reads before removal: {before:?}"
    );

    let private = RepoDid::new(PRIVATE_DID).unwrap();
    let git_private = cove.layout.open(&private).unwrap();
    CobStore::new(&git_private)
        .update(
            &CobHome::from(&private),
            cove.roster_cob,
            &CollaboratorsChange::Remove(knot_cobs::Removal {
                subject: account(MEMBER),
            }),
            &cove.signer,
            UnixSeconds::new(10),
        )
        .unwrap();
    cove.index.refresh_collaborators(&private).unwrap();

    for (hidden, ghost) in address_forms() {
        for service in SERVICES {
            let missing = cove.ask(&cove.member_key, service, &ghost).await;
            let after = cove.ask(&cove.member_key, service, &hidden).await;
            assert_eq!(missing, missing_for("stranger"));
            assert_eq!(
                after, missing,
                "removed collaborator on {service} {hidden} vs missing repo"
            );
        }
    }
}

const ZERO_OID: &str = "0000000000000000000000000000000000000000";

fn pkt(line: &str) -> Vec<u8> {
    format!("{:04x}{line}", line.len() + 4).into_bytes()
}

impl Cove {
    fn remove_member(&self) {
        let private = RepoDid::new(PRIVATE_DID).unwrap();
        CobStore::new(&self.layout.open(&private).unwrap())
            .update(
                &CobHome::from(&private),
                self.roster_cob,
                &CollaboratorsChange::Remove(Removal {
                    subject: account(MEMBER),
                }),
                &self.signer,
                UnixSeconds::new(10),
            )
            .unwrap();
        self.index.refresh_collaborators(&private).unwrap();
    }

    fn ban_member(&self) {
        let meta = Repo::open(self.scratch.path().join("meta")).unwrap();
        CobStore::new(&meta)
            .update(
                &CobHome::from(&KnotId::new("did:web:nel.pet").unwrap()),
                self.blocklist_cob,
                &BlocklistChange::Add(Grant {
                    subject: account(MEMBER),
                    added_by: account(OWNER_DID),
                    created_at: UnixSeconds::new(10),
                }),
                &self.signer,
                UnixSeconds::new(10),
            )
            .unwrap();
        self.index.refresh_blocklist().unwrap();
    }

    fn side(&self) -> Option<knot_types::Oid> {
        let private = RepoDid::new(PRIVATE_DID).unwrap();
        let side = knot_types::RefName::new("refs/heads/side").unwrap();
        self.layout.open(&private).unwrap().find_ref(&side).unwrap()
    }
}

async fn assert_a_held_push_is_refused(revoke: impl FnOnce(&Cove)) {
    let cove = cove().await;
    let work = cove.scratch.path().join("work");
    let head = cove.seed().await;
    let (ok, out) = push(
        &work,
        &cove.url(PRIVATE_DID),
        &cove.owner_key,
        &["main:side"],
    )
    .await;
    assert!(
        ok,
        "the owner makes a branch for the member to delete:\n{out}"
    );
    let command = format!("git-receive-pack '/{PRIVATE_DID}'");
    let body = [
        pkt(&format!(
            "{head} {ZERO_OID} refs/heads/side\0report-status delete-refs\n"
        )),
        b"0000".to_vec(),
    ]
    .concat();
    let held = held_receive(
        &cove.member_key,
        cove.port,
        command.clone(),
        || revoke(&cove),
        body,
    )
    .await;

    assert_eq!(
        cove.side().map(|oid| oid.to_string()),
        Some(head),
        "the branch survives a push whose pusher lost the right while holding it"
    );
    let (code, _, stderr) = exec_offering_only("git", &cove.member_key, cove.port, command).await;
    assert_eq!(
        held,
        (code, stderr),
        "a held push is refused like a fresh one"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_held_at_the_advertisement_lands_nothing_after_its_pusher_is_removed() {
    assert_a_held_push_is_refused(Cove::remove_member).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_held_at_the_advertisement_lands_nothing_after_its_pusher_is_banned() {
    assert_a_held_push_is_refused(Cove::ban_member).await;
}

fn lfs_upload(data: &[u8]) -> (String, Vec<u8>) {
    let oid = knot_lfs::LfsOid::from_digest(knot_types::Sha256Digest::hash(data)).to_string();
    let body = [
        pkt("version 1\n"),
        b"0000".to_vec(),
        pkt(&format!("put-object {oid}\n")),
        pkt(&format!("size={}\n", data.len())),
        b"0001".to_vec(),
        [
            format!("{:04x}", data.len() + 4).into_bytes(),
            data.to_vec(),
        ]
        .concat(),
        b"0000".to_vec(),
        pkt("quit\n"),
        b"0000".to_vec(),
    ]
    .concat();
    (oid, body)
}

impl Cove {
    fn stores_lfs(&self, oid: &str) -> bool {
        fn holds(dir: &Path, name: &str) -> bool {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| {
                    entry.file_name() == name
                        || (entry.path().is_dir() && holds(&entry.path(), name))
                })
        }
        holds(&self.scratch.path().join("hostkey").join("lfs"), oid)
    }
}

async fn assert_a_held_lfs_upload_is_refused(revoke: impl FnOnce(&Cove)) {
    let cove = cove().await;
    cove.seed().await;
    let command = format!("git-lfs-transfer '/{PRIVATE_DID}' upload");
    let (kept, body) = lfs_upload(b"uploaded while allowed");
    held_receive(&cove.member_key, cove.port, command.clone(), || {}, body).await;
    assert!(cove.stores_lfs(&kept), "a member's upload lands");

    let (oid, body) = lfs_upload(b"uploaded after losing the right");
    let held = held_receive(
        &cove.member_key,
        cove.port,
        command.clone(),
        || revoke(&cove),
        body,
    )
    .await;
    assert!(
        !cove.stores_lfs(&oid),
        "an upload whose uploader lost the right while holding it stores nothing"
    );
    let (code, _, stderr) = exec_offering_only("git", &cove.member_key, cove.port, command).await;
    assert_eq!(
        held,
        (code, stderr),
        "a held upload is refused like a fresh one"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_lfs_upload_held_at_the_advertisement_stores_nothing_after_its_uploader_is_removed() {
    assert_a_held_lfs_upload_is_refused(Cove::remove_member).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_lfs_upload_held_at_the_advertisement_stores_nothing_after_its_uploader_is_banned() {
    assert_a_held_lfs_upload_is_refused(Cove::ban_member).await;
}

fn lfs_download(oid: &str) -> Vec<u8> {
    [
        pkt("version 1\n"),
        b"0000".to_vec(),
        pkt(&format!("get-object {oid}\n")),
        b"0000".to_vec(),
        pkt("quit\n"),
        b"0000".to_vec(),
    ]
    .concat()
}

async fn assert_a_held_lfs_download_is_refused(revoke: impl FnOnce(&Cove)) {
    let cove = cove().await;
    cove.seed().await;
    let data: &[u8] = b"media only members may fetch";
    let (oid, body) = lfs_upload(data);
    let upload = format!("git-lfs-transfer '/{PRIVATE_DID}' upload");
    held_receive(&cove.member_key, cove.port, upload, || {}, body).await;
    let serves = |stdout: &[u8]| stdout.windows(data.len()).any(|window| window == data);

    let download = format!("git-lfs-transfer '/{PRIVATE_DID}' download");
    let (_, allowed, _) = held_session(
        &cove.member_key,
        cove.port,
        download.clone(),
        || {},
        lfs_download(&oid),
    )
    .await;
    assert!(serves(&allowed), "a member's download gets the object");

    let (status, held, stderr) = held_session(
        &cove.member_key,
        cove.port,
        download.clone(),
        || revoke(&cove),
        lfs_download(&oid),
    )
    .await;
    assert!(
        !serves(&held),
        "a download whose reader lost the right while holding it serves nothing"
    );
    let (code, _, fresh) = exec_offering_only("git", &cove.member_key, cove.port, download).await;
    assert_eq!(
        (status, stderr),
        (code, fresh),
        "a held download is refused like a fresh one"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_lfs_download_held_at_the_advertisement_serves_nothing_after_its_reader_is_removed() {
    assert_a_held_lfs_download_is_refused(Cove::remove_member).await;
}

impl Cove {
    fn indexers(&self) -> [(&'static str, &str); 2] {
        [
            (INDEXER, &self.indexer_key),
            (NAMED_INDEXER, &self.named_indexer_key),
        ]
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_indexer_logged_in_as_its_did_reads_a_private_repo_it_collaborates_on_like_a_missing_one()
 {
    let cove = cove().await;
    cove.seed().await;

    let mut compared = 0;
    for (hidden, ghost) in address_forms() {
        for service in SERVICES {
            let stranger = cove
                .ask_as(BYSTANDER, &cove.stranger_key, service, &hidden)
                .await;
            assert_eq!(stranger, missing_for("stranger"), "{service} {hidden}");
            for (indexer, key) in cove.indexers() {
                assert_eq!(
                    cove.ask_as(indexer, key, service, &ghost).await,
                    stranger,
                    "{indexer} on a missing repo {ghost} via {service}"
                );
                assert_eq!(
                    cove.ask_as(indexer, key, service, &hidden).await,
                    stranger,
                    "{indexer} on {service} {hidden} vs a stranger account"
                );
                compared += 1;
            }
        }
    }
    assert_eq!(compared, address_forms().len() * SERVICES.len() * 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_indexer_logged_in_as_its_did_gets_what_a_stranger_account_gets_on_a_public_repo_it_collaborates_on()
 {
    let cove = cove().await;
    let denied = (Some(1), String::new(), PUSH_DENIED.to_string());
    for service in SERVICES {
        let stranger = cove
            .ask_as(BYSTANDER, &cove.stranger_key, service, PUBLIC_DID)
            .await;
        if service == "git-receive-pack" || service == "git-lfs-transfer-upload" {
            assert_eq!(stranger, denied, "a stranger account on {service}");
        }
        for (indexer, key) in cove.indexers() {
            assert_eq!(
                cove.ask_as(indexer, key, service, PUBLIC_DID).await,
                stranger,
                "{indexer} on {service} vs a stranger account"
            );
        }
    }
    let (status, advert, _) = cove
        .ask(&cove.owner_key, "git-receive-pack", PUBLIC_DID)
        .await;
    assert_eq!(status, Some(0), "the owner still pushes: {advert}");
}

// a warming knot lets an unknown key through to the push check, which reads collaborators' keys itself
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_indexer_key_stands_for_no_account_once_the_push_check_reads_it() {
    let cove = Cove {
        in_process: true,
        ..cove().await
    };
    cove.seed().await;
    let expired = knot_index::KeyTtl::from_secs(1).lease_from(UnixSeconds::new(0));
    for (indexer, _) in cove.indexers() {
        cove.index
            .keys()
            .record(&account(indexer), Vec::new(), expired);
    }
    cove.index.keys().mark_warming();

    let stranger = cove
        .ask(&cove.stranger_key, "git-receive-pack", PUBLIC_DID)
        .await;
    assert!(
        stranger.2.starts_with("knot: this ssh key doesn't match"),
        "{stranger:?}"
    );
    for (indexer, key) in cove.indexers() {
        assert_eq!(
            cove.ask(key, "git-receive-pack", PUBLIC_DID).await,
            stranger,
            "{indexer}'s key pushing like a stranger's"
        );
        for service in SERVICES {
            assert_eq!(
                cove.ask(key, service, PRIVATE_DID).await,
                missing_for("stranger"),
                "{indexer}'s key on {service} once the knot has read it"
            );
        }
    }
}
