use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use knot_atproto::Atproto;
use knot_git::Layout;
use knot_runtime::{
    FakeHttp, HttpResponse, K256Signer, ManualClock, SeededEntropy, Signer, UnixMicros,
};
use knot_types::{Did, KnotId, OwnerDid, RepoDid, RepoName, UnixSeconds};
use tempfile::TempDir;
use tokio::net::TcpListener;
use url::Url;

const REPO_DID: &str = "did:plc:squid";
const REPO_NAME: &str = "anemone";
const OWNER_DID: &str = "did:plc:nel";
const PDS_HOST: &str = "pds.oyster.cafe";
const KNOT_DID: &str = "did:web:nel.pet";
const PINNED_DATE: &str = "2026-06-20T12:00:00+00:00";

fn repo_did() -> RepoDid {
    RepoDid::new(REPO_DID).unwrap()
}

fn owner_did() -> OwnerDid {
    OwnerDid::new(OWNER_DID).unwrap()
}

fn knot_id() -> KnotId {
    KnotId::new(KNOT_DID).unwrap()
}

fn git(cwd: &Path, env: &[(&str, &str)], args: &[&str]) -> (bool, String) {
    let mut command = knot_fixtures::command_at(cwd, PINNED_DATE);
    command.args(args);
    env.iter().for_each(|(key, value)| {
        command.env(key, value);
    });
    let out = command.output().expect("git runs");
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn keygen(dir: &Path) -> (String, String) {
    let path = dir.join("client");
    let out = Command::new("ssh-keygen")
        .args([
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "nel@oyster.cafe",
            "-f",
            path.to_str().unwrap(),
        ])
        .output()
        .expect("ssh-keygen runs");
    assert!(out.status.success());
    let public_line = std::fs::read_to_string(dir.join("client.pub"))
        .unwrap()
        .trim()
        .to_string();
    (path.to_str().unwrap().to_string(), public_line)
}

fn did_document(signer: &K256Signer, did: &Did) -> Vec<u8> {
    let multikey = knot_types::crypto::multikey(0xe7, signer.public_key().as_bytes());
    serde_json::to_vec(&serde_json::json!({
        "id": did.as_str(),
        "alsoKnownAs": ["at://nel.pet"],
        "verificationMethod": [{
            "id": format!("{}#atproto", did.as_str()),
            "type": "Multikey",
            "controller": did.as_str(),
            "publicKeyMultibase": multikey
        }],
        "service": [{
            "id": "#atproto_pds",
            "type": "AtprotoPersonalDataServer",
            "serviceEndpoint": format!("https://{PDS_HOST}")
        }]
    }))
    .unwrap()
}

fn list_records_body(public_line: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "records": [{
            "uri": format!("at://{}/org.tangled.key.sshKey/1", owner_did()),
            "value": {
                "$type": "org.tangled.key.sshKey",
                "publicKey": public_line,
                "name": "laptop",
                "createdAt": "2026-06-08T00:00:00Z"
            }
        }]
    }))
    .unwrap()
}

fn fake_http(published_line: String) -> impl knot_runtime::HttpTransport {
    let signer = K256Signer::generate(&SeededEntropy::new(1));
    let owner = Did::new_owned(OWNER_DID).unwrap();
    let repo = Did::new_owned(REPO_DID).unwrap();
    FakeHttp::new(move |request| {
        let host = request.url.host_str().unwrap_or_default().to_string();
        let path = request.url.path().to_string();
        let declared = request
            .url
            .query_pairs()
            .any(|(key, value)| key == "rkey" && value == REPO_NAME);
        let body = if host == PDS_HOST {
            list_records_body(&published_line)
        } else if host == "index.tangled.network" && declared {
            format!(r#"{{"value":{{"repo":"{REPO_DID}"}}}}"#).into_bytes()
        } else if path.ends_with(owner.as_str()) {
            did_document(&signer, &owner)
        } else if path.ends_with(repo.as_str()) {
            did_document(&signer, &repo)
        } else {
            return Ok(HttpResponse {
                status: http::StatusCode::NOT_FOUND,
                headers: http::HeaderMap::new(),
                body: bytes::Bytes::new(),
            });
        };
        Ok(HttpResponse {
            status: http::StatusCode::OK,
            headers: http::HeaderMap::new(),
            body: bytes::Bytes::from(body),
        })
    })
}

fn seed_manifest(index: &knot_index::Index, signer: &dyn Signer, repo: &RepoDid) {
    use knot_record::manifest::{MANIFEST_RKEY, ManifestMeta, ManifestRecord, manifest_collection};

    let body = ManifestRecord::new(
        owner_did(),
        RepoName::new(REPO_NAME).unwrap(),
        ManifestMeta::default(),
        UnixSeconds::new(1),
        owner_did().into(),
    )
    .unwrap()
    .body()
    .unwrap();
    let address = knot_types::RecordAddress::new(
        manifest_collection(),
        knot_types::RecordRkey::new(MANIFEST_RKEY).unwrap(),
    );
    index
        .seed_record(
            repo,
            &address,
            &body,
            &knot_record::CommitSigner::new(signer),
        )
        .unwrap();
}

struct Server {
    _scan: TempDir,
    layout: Layout,
    repo_did: RepoDid,
    port: u16,
}

async fn spawn(published_line: String) -> Server {
    let scan = tempfile::tempdir().unwrap();
    let layout = Layout::new(scan.path().join("repos"))
        .reserving_meta(&knot_id())
        .unwrap();
    layout.bootstrap_meta(&knot_id()).unwrap();
    let repo_did = repo_did();
    layout.create(&repo_did).unwrap();

    let signer = K256Signer::generate(&SeededEntropy::new(2));
    let index = Arc::new(knot_index::Index::new(&knot_id(), layout.clone()));
    seed_manifest(&index, &signer, &repo_did);
    index.rebuild().unwrap();

    let atproto = Arc::new(Atproto::new(
        fake_http(published_line),
        ManualClock::new(UnixMicros::new(1_000_000_000)),
        knot_id(),
        knot_atproto::PlcDirectory::new(Url::parse("https://plc.directory/").unwrap()).unwrap(),
        Some(
            knot_atproto::Slingshot::new("https://index.tangled.network".parse().unwrap()).unwrap(),
        ),
    ));
    let key_dir = scan.path().join("hostkey");
    std::fs::create_dir_all(&key_dir).unwrap();
    let host_key = knot_ssh::load_or_create_host_key(&key_dir.join("host")).unwrap();
    let lfs = {
        let lfs_dir = scan.path().join("lfs");
        std::fs::create_dir_all(&lfs_dir).unwrap();
        knot_lfs::LfsHandle::open(
            knot_lfs::LfsStorePath::new(&lfs_dir),
            knot_lfs::LfsSize::new(64 * 1024 * 1024),
            knot_lfs::FreeSpaceFloor::new(0),
        )
        .unwrap()
    };
    let state = Arc::new(knot_ssh::SshState::new(knot_ssh::SshConfig {
        layout: layout.clone(),
        index,
        atproto,
        hostname: knot_types::KnotHostname::new("knot.test").unwrap(),
        appview: knot_types::AppviewEndpoint::new("https://tangled.test").unwrap(),
        admins: std::collections::BTreeSet::new(),
        admission: knot_types::AdmissionPolicy::Closed,
        max_pack_bytes: knot_xrpc::MaxWireBytes::new(1 << 30),
        archive_limit: knot_git::ArchiveLimit::default(),
        lfs,
        lfs_max_transfers: 2,
        max_inflight_per_peer: 4,
    }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = knot_ssh::serve_on_socket(listener, host_key, state).await;
    });
    Server {
        _scan: scan,
        layout,
        repo_did,
        port,
    }
}

fn ssh_command(key_path: &str) -> String {
    format!("ssh -i {key_path} {}", knot_fixtures::UNSHARED_SSH)
}

fn seed_work(work: &Path) -> String {
    std::fs::create_dir_all(work).unwrap();
    git(work, &[], &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "hello over the simulated ssh\n").unwrap();
    git(work, &[], &["add", "-A"]);
    git(work, &[], &["commit", "-q", "-m", "initial"]);
    let (ok, head) = git(work, &[], &["rev-parse", "HEAD"]);
    assert!(ok);
    head.trim().to_string()
}

async fn push_once(scratch: &Path) -> (String, Option<knot_types::Oid>) {
    let (key_path, public_line) = keygen(scratch);
    let server = spawn(public_line).await;
    let url = format!(
        "ssh://git@127.0.0.1:{}/{}/{REPO_NAME}",
        server.port,
        owner_did()
    );
    let ssh = ssh_command(&key_path);
    let work = scratch.join("work");
    let head = seed_work(&work);

    let (ok, out) = tokio::task::spawn_blocking(move || {
        git(
            &work,
            &[("GIT_SSH_COMMAND", &ssh)],
            &["push", "-q", &url, "main"],
        )
    })
    .await
    .unwrap();
    assert!(ok, "simulated ssh server must accept push:\n{out}");

    let stored = server
        .layout
        .open(&server.repo_did)
        .unwrap()
        .find_ref(&knot_types::RefName::new("refs/heads/main").unwrap())
        .unwrap();
    drop(server);
    (head, stored)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_simulated_ssh_write_path_lands_a_seed_deterministic_tip() {
    let first_dir = tempfile::tempdir().unwrap();
    let (first_head, first_stored) = push_once(first_dir.path()).await;

    let second_dir = tempfile::tempdir().unwrap();
    let (second_head, second_stored) = push_once(second_dir.path()).await;

    let tip = knot_types::Oid::from_hex(&first_head).unwrap();
    assert_eq!(
        first_stored,
        Some(tip),
        "pushed commit must be the repository's main tip"
    );
    assert_eq!(
        first_head, second_head,
        "two independent runs of the simulated ssh push must produce same commit oid"
    );
    assert_eq!(
        first_stored, second_stored,
        "assembled-against-doubles ssh write path is logically reproducible"
    );
}
