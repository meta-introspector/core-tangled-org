mod common;

use common::{
    World, commit_file, empty_repo, enable_chain, fixture_collection, http_push, knot_host, nsid,
    owner, seeded_feature_branch, serve_pushes, sh_git, staged_source,
};
use http::StatusCode;
use knot_types::{AccountDid, AtUri, Did, DidRkey, RecordRkey, RepoName, UnixSeconds};

const KNOT_DID: &str = "did:web:knot.nel.pet";
const RKEY: &str = "did:plc:limpet";
const BOB_DID: &str = "did:plc:bobfixture";
const ATTESTATION_RKEY: &str = "self";
const FOSTER_SECRET: &str = "foster-pearl";
const FOSTER_OWNER: &str = "did:plc:boltfulboy";
const FOSTER_REPO_DID: &str = "did:plc:feralpearl";

async fn go_test(run: &str, env: &[(&str, String)]) {
    let mut command = tokio::process::Command::new("go");
    command
        .arg("test")
        .arg("-tags=interop")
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

fn fostering_env(
    addr: std::net::SocketAddr,
    source: &tempfile::TempDir,
    sha: &str,
) -> Vec<(&'static str, String)> {
    vec![
        ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
        ("KNOT_TEST_ADDR", format!("127.0.0.1:{}", addr.port())),
        ("KNOT_TEST_FOSTER_SECRET", FOSTER_SECRET.to_owned()),
        (
            "KNOT_TEST_FOSTER_SOURCE",
            source.path().to_string_lossy().into_owned(),
        ),
        ("KNOT_TEST_SHA", sha.to_owned()),
        ("KNOT_TEST_FOSTER_REPO_DID", FOSTER_REPO_DID.to_owned()),
        (
            "KNOT_TEST_PUSH_TOKEN",
            common::service_jwt(
                &nsid("org.tangled.git.receivePack"),
                &AccountDid::new(FOSTER_OWNER).unwrap(),
            ),
        ),
    ]
}

#[tokio::test]
async fn indigo_client_reads_and_verifies_whole_knot() {
    let world = World::new();
    world.publish_meta(&[DidRkey::new(RKEY).unwrap()], UnixSeconds::new(1_000));
    world.publish_meta(
        &[
            DidRkey::new(RKEY).unwrap(),
            DidRkey::new("did:plc:whelk").unwrap(),
        ],
        UnixSeconds::new(1_100),
    );

    let addr = common::serve(&world).await;

    go_test(
        "TestKnotServesComAtprotoReads",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            ("KNOT_TEST_DID", KNOT_DID.to_owned()),
            ("KNOT_TEST_HANDLE", knot_host().to_string()),
            ("KNOT_TEST_COLLECTION", fixture_collection().to_string()),
            ("KNOT_TEST_RKEY", RKEY.to_owned()),
        ],
    )
    .await;
}

#[tokio::test]
async fn an_indigo_client_consumes_the_firehose() {
    let world = World::administered();
    world.add_member(&owner(), &owner(), knot_types::UnixSeconds::new(1));
    let addr = common::serve(&world).await;

    go_test(
        "TestKnotServesSubscribeRepos",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            (
                "KNOT_TEST_CREATE_TOKEN",
                common::service_jwt(&nsid("org.tangled.repo.createRepo"), &owner()),
            ),
            (
                "KNOT_TEST_DELETE_TOKEN",
                common::service_jwt(&nsid("org.tangled.repo.deleteRepo"), &owner()),
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn an_indigo_client_never_sees_a_private_repo_on_the_firehose() {
    let world = World::administered();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let addr = common::serve(&world).await;
    let create = || common::service_jwt(&nsid("org.tangled.repo.createRepo"), &owner());

    go_test(
        "TestKnotFirehoseNeverShowsAPrivateRepoToAClient",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            (
                "KNOT_TEST_CREATE_TOKENS",
                [create(), create(), create()].join(","),
            ),
            (
                "KNOT_TEST_DELETE_TOKEN",
                common::service_jwt(&nsid("org.tangled.repo.deleteRepo"), &owner()),
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_knotfeed_consumer_reads_the_ref_records() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("conch").unwrap());
    commit_file(
        work.path(),
        "README.md",
        b"hello\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["main"]).await;
    let sha = sh_git(work.path(), &["rev-parse", "HEAD"]);

    go_test(
        "TestKnotfeedConsumerReadsRefRecords",
        &[
            ("KNOT_TEST_ADDR", format!("127.0.0.1:{}", addr.port())),
            ("KNOT_TEST_REPO_DID", did.as_str().to_owned()),
            ("KNOT_TEST_SHA", sha.trim().to_owned()),
        ],
    )
    .await;
}

#[tokio::test]
async fn indigo_client_reads_tickets_and_patches_in_the_org_tangled_shapes() {
    let world = World::new();
    let (did, base, head) = seeded_feature_branch(&world, &RepoName::new("conch").unwrap());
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
            ("KNOT_TEST_TICKET_CID", ticket_cid.cid().to_string()),
            ("KNOT_TEST_TICKET_TITLE", "kelp".to_owned()),
            ("KNOT_TEST_EDITOR", owner().to_string()),
            ("KNOT_TEST_PATCH_RKEY", patch_rkey.to_string()),
            ("KNOT_TEST_PATCH_CID", patch_cid.cid().to_string()),
        ],
    )
    .await;
}

#[tokio::test]
async fn indigo_client_resolves_bobs_issue_and_matches_his_attestation_from_the_local_plc() {
    let world = World::new();
    let (did, _bare, _work) = empty_repo(&world, &RepoName::new("conch").unwrap());
    enable_chain(&world, &did);
    let (ticket_rkey, ticket_cid) = common::create_ticket(&world, &did, "kelp", "a forest").await;

    let ticket_uri = format!("at://{did}/{}/{}", common::ticket_collection(), ticket_rkey);

    let addr = common::serve(&world).await;
    let plc_addr = common::serve_local_plc(&world).await;
    let pds_addr = common::serve_bob_pds(
        &Did::new_owned(BOB_DID).unwrap(),
        &RecordRkey::new(ATTESTATION_RKEY).unwrap(),
        &AtUri::new_owned(ticket_uri).unwrap(),
        &ticket_cid,
    )
    .await;

    go_test(
        "TestIndigoClientResolvesBobsIssueAndMatchesHisAttestation",
        &[
            ("KNOT_TEST_BASE_URL", format!("http://{addr}")),
            ("KNOT_TEST_PLC_URL", format!("http://{plc_addr}")),
            ("KNOT_TEST_PDS_URL", format!("http://{pds_addr}")),
            ("KNOT_TEST_REPO_DID", did.as_str().to_owned()),
            ("KNOT_TEST_TICKET_RKEY", ticket_rkey.to_string()),
            ("KNOT_TEST_TICKET_CID", ticket_cid.cid().to_string()),
            ("KNOT_TEST_EDITOR", owner().to_string()),
            ("KNOT_TEST_BOB_DID", BOB_DID.to_owned()),
        ],
    )
    .await;
}

#[tokio::test]
async fn foster_functionality_doesnt_activate_if_no_secret() {
    let world = World::new();
    let credentials = common::basic_auth("admin", "denied-anyway");
    let seed = serde_json::json!({
        "repoDid": FOSTER_REPO_DID,
        "manifest": {
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": FOSTER_OWNER, "name": "boltfulboy" },
        },
        "records": [],
    });
    let (status, body) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        credentials.clone(),
        seed,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, unknown) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.noSuchRoute",
        credentials,
        serde_json::json!({}),
    )
    .await;
    assert_eq!(
        body, unknown,
        "unmounted seed route looks same as any arbitrary unknown xrpc"
    );

    let described = common::get_json(&world, "/xrpc/org.tangled.knot.describeKnot").await;
    assert_eq!(
        described["capabilities"],
        serde_json::json!([
            "tangled1.0",
            "knot-acl",
            "repo-did-input",
            "atproto-firehose",
            "knot-repo-token-mint",
            "knot-link",
            "knot-social-writes",
            "tfm",
        ]),
        "no foster secret means same capabilities as default knot"
    );
}

async fn go_foster_leg(run: &str) {
    let world = World::fostering(FOSTER_SECRET);
    let (source, sha) = staged_source();
    let addr = serve_pushes(&world).await;
    go_test(run, &fostering_env(addr, &source, &sha)).await;
}

#[tokio::test]
async fn seeded_knot_fosters_foreign_repo_verbatim() {
    go_foster_leg("TestSeededKnotFostersForeignRepoVerbatim").await;
}

#[tokio::test]
async fn fostered_repos_announce_to_firehose() {
    go_foster_leg("TestFosteredReposAnnounceToFirehose").await;
}

#[tokio::test]
async fn a_fostering_knot_says_so_in_its_capabilities() {
    let world = World::fostering(FOSTER_SECRET);
    let described = common::get_json(&world, "/xrpc/org.tangled.knot.describeKnot").await;
    assert_eq!(
        described["capabilities"],
        serde_json::json!([
            "tangled1.0",
            "knot-acl",
            "repo-did-input",
            "atproto-firehose",
            "knot-repo-token-mint",
            "knot-link",
            "knot-social-writes",
            "tfm",
            "knot-foster",
        ]),
        "foster secret set means knot-foster in capabilities"
    );
}
