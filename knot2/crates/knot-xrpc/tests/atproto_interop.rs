mod common;

use common::{
    FIXTURE_COLLECTION as COLLECTION, OWNER, World, commit_file, empty_repo, enable_chain,
    http_push, seeded_feature_branch, serve_pushes, sh_git,
};

const KNOT_DID: &str = "did:web:knot.nel.pet";
const RKEY: &str = "did:plc:limpet";
const BOB_DID: &str = "did:plc:bobfixture";
const ATTESTATION_RKEY: &str = "self";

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
    world.publish_meta(&[RKEY], 1_000);
    world.publish_meta(&[RKEY, "did:plc:whelk"], 1_100);

    let addr = common::serve(&world).await;

    go_test(
        "TestKnotServesComAtprotoReads",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            ("KNOT_TEST_DID", KNOT_DID.to_owned()),
            ("KNOT_TEST_HANDLE", common::KNOT_HOST.to_owned()),
            ("KNOT_TEST_COLLECTION", COLLECTION.to_owned()),
            ("KNOT_TEST_RKEY", RKEY.to_owned()),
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
                common::service_jwt("org.tangled.repo.createRepo", common::OWNER),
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

#[tokio::test]
async fn indigo_client_reads_tickets_and_patches_in_the_org_tangled_shapes() {
    let world = World::new();
    let (did, base, head) = seeded_feature_branch(&world, "conch");
    enable_chain(&world, &did);
    let (ticket_rkey, ticket_cid) = common::create_ticket(&world, &did, "kelp", "a forest").await;

    let (patch_rkey, patch_cid) =
        common::create_patch(&world, &did, &ticket_rkey, &base, &head).await;

    let addr = common::serve(&world).await;
    go_test(
        "TestKnotServesTicketsAndPatchesInTheOrgTangledShapes",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            ("KNOT_TEST_REPO_DID", did.as_str().to_owned()),
            ("KNOT_TEST_TICKET_RKEY", ticket_rkey.to_string()),
            ("KNOT_TEST_TICKET_CID", ticket_cid),
            ("KNOT_TEST_TICKET_TITLE", "kelp".to_owned()),
            ("KNOT_TEST_EDITOR", OWNER.to_owned()),
            ("KNOT_TEST_PATCH_RKEY", patch_rkey.to_string()),
            ("KNOT_TEST_PATCH_CID", patch_cid),
        ],
    )
    .await;
}

#[tokio::test]
async fn indigo_client_resolves_bobs_issue_and_matches_his_attestation_from_the_local_plc() {
    let world = World::new();
    let (did, _bare, _work) = empty_repo(&world, "conch");
    enable_chain(&world, &did);
    let (ticket_rkey, ticket_cid) = common::create_ticket(&world, &did, "kelp", "a forest").await;

    let ticket_uri = format!("at://{did}/{}/{}", common::TICKET_COLLECTION, ticket_rkey);

    let addr = common::serve(&world).await;
    let plc_addr = common::serve_local_plc(&world).await;
    let pds_addr = common::serve_bob_pds(BOB_DID, ATTESTATION_RKEY, &ticket_uri, &ticket_cid).await;

    go_test(
        "TestIndigoClientResolvesBobsIssueAndMatchesHisAttestation",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            ("KNOT_TEST_PLC_URL", format!("http://{plc_addr}")),
            ("KNOT_TEST_PDS_URL", format!("http://{pds_addr}")),
            ("KNOT_TEST_REPO_DID", did.as_str().to_owned()),
            ("KNOT_TEST_TICKET_RKEY", ticket_rkey.to_string()),
            ("KNOT_TEST_TICKET_CID", ticket_cid),
            ("KNOT_TEST_EDITOR", OWNER.to_owned()),
            ("KNOT_TEST_BOB_DID", BOB_DID.to_owned()),
        ],
    )
    .await;
}
