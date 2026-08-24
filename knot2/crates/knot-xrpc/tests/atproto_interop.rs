mod common;

use common::{OWNER, World, commit_file, empty_repo, http_push, serve_pushes, sh_git};

const KNOT_DID: &str = "did:web:knot.nel.pet";
const COLLECTION: &str = "sh.tangled.knot.memberInvite";
const RKEY: &str = "did:plc:limpet";

#[tokio::test]
async fn an_indigo_client_reads_and_verifies_the_knot() {
    let world = World::new();
    world.invite_member(RKEY, 1_000);
    world.invite_member("did:plc:whelk", 1_100);

    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let doc = knot_atproto::knot_did_document(
        &world.state.knot_did,
        &knot_runtime::Signer::public_key(&signer),
        &world.state.knot_service_url,
    );
    let addr = common::serve(&world).await;

    let repo_root = env!("CARGO_MANIFEST_DIR").to_owned() + "/../../..";
    let go = tokio::process::Command::new("go")
        .arg("test")
        .arg("./knot2/interop/")
        .arg("-run")
        .arg("TestKnotServesComAtprotoReads")
        .arg("-count=1")
        .arg("-v")
        .current_dir(&repo_root)
        .env("KNOT_TEST_BASE_URL", format!("http://{addr}"))
        .env("KNOT_TEST_DID", KNOT_DID)
        .env("KNOT_TEST_HANDLE", common::KNOT_HOST)
        .env("KNOT_TEST_DID_DOC", doc.to_string())
        .env("KNOT_TEST_COLLECTION", COLLECTION)
        .env("KNOT_TEST_RKEY", RKEY)
        .output()
        .await
        .expect("go test launches");
    assert!(
        go.status.success(),
        "the unmodified indigo client failed:\n{}{}",
        String::from_utf8_lossy(&go.stdout),
        String::from_utf8_lossy(&go.stderr),
    );
}

#[tokio::test]
async fn an_indigo_client_consumes_the_firehose() {
    let world = World::administered();
    world.add_member(common::OWNER, common::OWNER, 1_000);
    let addr = common::serve(&world).await;

    let repo_root = env!("CARGO_MANIFEST_DIR").to_owned() + "/../../..";
    let go = tokio::process::Command::new("go")
        .arg("test")
        .arg("./knot2/interop/")
        .arg("-run")
        .arg("TestKnotServesSubscribeRepos")
        .arg("-count=1")
        .arg("-v")
        .current_dir(&repo_root)
        .env("KNOT_TEST_BASE_URL", format!("http://{addr}"))
        .env(
            "KNOT_TEST_CREATE_TOKEN",
            common::service_jwt("sh.tangled.repo.create", common::OWNER),
        )
        .env(
            "KNOT_TEST_DELETE_TOKEN",
            common::service_jwt("sh.tangled.repo.delete", common::OWNER),
        )
        .output()
        .await
        .expect("go test launches");
    assert!(
        go.status.success(),
        "the unmodified indigo firehose client failed:\n{}{}",
        String::from_utf8_lossy(&go.stdout),
        String::from_utf8_lossy(&go.stderr),
    );
}

#[tokio::test]
async fn a_knotfeed_consumer_reads_the_ref_records() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, "conch");
    commit_file(
        work.path(),
        "README.md",
        b"hello\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, OWNER, &["-o", "skip-ci", "main"]).await;
    let sha = sh_git(work.path(), &["rev-parse", "HEAD"]);
    let sha = sha.trim().to_string();

    let repo_root = env!("CARGO_MANIFEST_DIR").to_owned() + "/../../..";
    let go = tokio::process::Command::new("go")
        .arg("test")
        .arg("./knot2/interop/")
        .arg("-run")
        .arg("TestKnotfeedConsumerReadsRefRecords")
        .arg("-count=1")
        .arg("-v")
        .current_dir(&repo_root)
        .env("KNOT_TEST_ADDR", format!("127.0.0.1:{}", addr.port()))
        .env("KNOT_TEST_REPO_DID", did.as_str())
        .env("KNOT_TEST_EDITOR", OWNER)
        .env("KNOT_TEST_SHA", &sha)
        .output()
        .await
        .expect("go test launches");
    assert!(
        go.status.success(),
        "the knotfeed consumer failed:\n{}{}",
        String::from_utf8_lossy(&go.stdout),
        String::from_utf8_lossy(&go.stderr),
    );
}
