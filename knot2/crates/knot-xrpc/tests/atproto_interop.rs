mod common;

use common::{OWNER, World, commit_file, empty_repo, http_push, serve_pushes, sh_git};

const KNOT_DID: &str = "did:web:knot.nel.pet";
const COLLECTION: &str = "sh.tangled.knot.memberInvite";
const RKEY: &str = "did:plc:limpet";

async fn go_test(run: &str, env: &[(&str, String)]) {
    let mut command = tokio::process::Command::new("go");
    command
        .arg("test")
        .arg("./knot2/interop/")
        .arg("-run")
        .arg(run)
        .arg("-count=1")
        .arg("-v")
        .current_dir(env!("CARGO_MANIFEST_DIR").to_owned() + "/../../..")
        .envs(env.iter().map(|(key, value)| (*key, value)));
    let go = command.output().await.expect("go test launches");
    assert!(
        go.status.success(),
        "go test -run {run} failed:\n{}{}",
        String::from_utf8_lossy(&go.stdout),
        String::from_utf8_lossy(&go.stderr),
    );
}

#[tokio::test]
async fn indigo_client_reads_and_verifies_whole_knot() {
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

    go_test(
        "TestKnotServesComAtprotoReads",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            ("KNOT_TEST_DID", KNOT_DID.to_owned()),
            ("KNOT_TEST_HANDLE", common::KNOT_HOST.to_owned()),
            ("KNOT_TEST_DID_DOC", doc.to_string()),
            ("KNOT_TEST_COLLECTION", COLLECTION.to_owned()),
            ("KNOT_TEST_RKEY", RKEY.to_owned()),
        ],
    )
    .await;
}

#[tokio::test]
async fn indigo_client_reads_and_verifies_knot_owned_issue() {
    let world = World::new();
    let (did, _bare, _work) = empty_repo(&world, "conch");
    common::enable_chain(&world, &did);
    let (status, written) = common::post_as(
        &world,
        "/xrpc/com.atproto.repo.createRecord",
        OWNER,
        did.as_str(),
        serde_json::json!({
            "repo": did.as_str(),
            "collection": "sh.tangled.repo.issue",
            "record": {
                "$type": "sh.tangled.repo.issue",
                "repo": did.as_str(),
                "title": "kelp",
                "body": "a forest",
                "createdAt": "2026-09-11T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, 200, "{written}");
    let uri = written["uri"].as_str().unwrap();
    let rkey = uri.rsplit('/').next().unwrap();
    let addr = common::serve(&world).await;

    go_test(
        "TestKnotServesIssueUnderRepositoryDid",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            ("KNOT_TEST_REPO_DID", did.as_str().to_owned()),
            (
                "KNOT_TEST_REPO_DID_DOC",
                common::repo_did_document(&world, &did).to_string(),
            ),
            ("KNOT_TEST_ISSUE_RKEY", rkey.to_owned()),
            (
                "KNOT_TEST_ISSUE_CID",
                written["cid"].as_str().unwrap().to_owned(),
            ),
            ("KNOT_TEST_EDITOR", OWNER.to_owned()),
        ],
    )
    .await;
}

#[tokio::test]
async fn an_indigo_client_consumes_the_firehose() {
    let world = World::administered();
    world.add_member(common::OWNER, common::OWNER, 1_000);
    let addr = common::serve(&world).await;

    go_test(
        "TestKnotServesSubscribeRepos",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            (
                "KNOT_TEST_CREATE_TOKEN",
                common::service_jwt("sh.tangled.repo.create", common::OWNER),
            ),
            (
                "KNOT_TEST_DELETE_TOKEN",
                common::service_jwt("sh.tangled.repo.delete", common::OWNER),
            ),
        ],
    )
    .await;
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

    go_test(
        "TestKnotfeedConsumerReadsRefRecords",
        &[
            ("KNOT_TEST_ADDR", format!("127.0.0.1:{}", addr.port())),
            ("KNOT_TEST_REPO_DID", did.as_str().to_owned()),
            ("KNOT_TEST_EDITOR", OWNER.to_owned()),
            ("KNOT_TEST_SHA", sha.trim().to_owned()),
        ],
    )
    .await;
}
