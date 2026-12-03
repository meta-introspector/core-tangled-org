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
const FOSTER_RKEY: &str = "1";
const FOSTER_REPO_DID: &str = "did:plc:feralpearl";
const FOSTER_CREATED_AT: &str = "1970-01-01T00:18:20Z";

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
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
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
            "knot-private-repos",
            "knot-repo-write-tokens",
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
            "knot-private-repos",
            "knot-repo-write-tokens",
            "knot-foster",
        ]),
        "foster secret set means knot-foster in capabilities"
    );
}

fn foster_seed_body(repo_did: &str) -> serde_json::Value {
    serde_json::json!({
        "repoDid": repo_did,
        "manifest": {
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": FOSTER_OWNER, "name": "boltfulboy" },
        },
        "records": [{
            "collection": "org.tangled.track.ticket",
            "rkey": FOSTER_RKEY,
            "author": FOSTER_OWNER,
            "createdAt": 1100,
            "record": {
                "$type": "org.tangled.track.ticket",
                "title": {"$type": "org.tangled.markup.markdown#inline", "text": "a feral pearl"},
                "state": "open",
                "createdAt": FOSTER_CREATED_AT,
                "x-tngl-editor": FOSTER_OWNER,
            },
        }],
    })
}

#[tokio::test]
async fn reseeding_under_a_different_repo_did_is_refused() {
    let world = World::fostering(FOSTER_SECRET);
    let credentials = common::basic_auth("admin", FOSTER_SECRET);
    let seed = foster_seed_body(FOSTER_REPO_DID);
    let (status, _) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        credentials.clone(),
        seed,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let impostor = foster_seed_body("did:plc:somebodyelses");
    let (status, body) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        credentials,
        impostor,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "fostered owner+name has unshakable *real* repo DID: {}",
        String::from_utf8_lossy(&body)
    );
}

#[tokio::test]
async fn fostered_manifests_are_stored_open_whatever_they_declared() {
    let world = World::fostering(FOSTER_SECRET);
    let credentials = common::basic_auth("admin", FOSTER_SECRET);
    let mut seed = foster_seed_body(FOSTER_REPO_DID);
    seed["manifest"]["contributionPolicy"] = serde_json::json!("collaborators");
    let (status, body) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        credentials,
        seed,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let manifest = common::get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={FOSTER_REPO_DID}&collection=org.tangled.repo.manifest&rkey=self"
        ),
    )
    .await;
    assert_eq!(
        manifest["value"]["contributionPolicy"], "anyone",
        "fostered shadows open their doors no matter what seeds declared"
    );
}

#[derive(serde::Deserialize)]
struct FirehoseOp {
    action: String,
    path: String,
}

#[derive(serde::Deserialize)]
struct FirehoseCommit {
    repo: String,
    ops: Vec<FirehoseOp>,
}

fn firehose_commit(frame: &[u8]) -> Option<FirehoseCommit> {
    let mut read = frame;
    let header: serde_json::Value = serde_ipld_dagcbor::de::from_reader_once(&mut read).ok()?;
    match header["t"].as_str() == Some("#commit") {
        true => serde_ipld_dagcbor::de::from_reader_once(&mut read).ok(),
        false => None,
    }
}

#[tokio::test]
async fn a_fostered_record_survives_a_restart() {
    let world = World::fostering(FOSTER_SECRET);
    let credentials = common::basic_auth("admin", FOSTER_SECRET);
    let seed = serde_json::json!({
        "repoDid": FOSTER_REPO_DID,
        "manifest": {
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": FOSTER_OWNER, "name": "boltfulboy" },
        },
        "records": [{
            "collection": "org.tangled.track.ticket",
            "rkey": FOSTER_RKEY,
            "author": FOSTER_OWNER,
            "createdAt": 1100,
            "record": {
                "$type": "org.tangled.track.ticket",
                "title": {"$type": "org.tangled.markup.markdown#inline", "text": "a feral pearl"},
                "state": "open",
                "createdAt": FOSTER_CREATED_AT,
                "x-tngl-editor": FOSTER_OWNER,
            },
        }],
    });
    let expected = seed["records"][0]["record"].clone();
    let (status, raw) = common::post_raw(
        &world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        credentials,
        seed,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "seed req must succeed: {}",
        String::from_utf8_lossy(&raw)
    );
    let seeded: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert!(
        seeded["results"][0]["error"].is_null(),
        "verbatim record seed cleand"
    );
    let did = seeded["did"].as_str().unwrap().to_owned();
    assert_eq!(
        did, FOSTER_REPO_DID,
        "seed resp gives the supplied repo DID instead of creating a new one mistakenly"
    );

    let state = std::sync::Arc::clone(&world.state);
    let failed =
        tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
            .await
            .unwrap();
    assert_eq!(
        failed, 0,
        "boot materializion-pass reconciles all hosted repos"
    );

    let fetched = common::get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={did}&collection=org.tangled.track.ticket&rkey={FOSTER_RKEY}"
        ),
    )
    .await;
    assert_eq!(
        fetched["value"], expected,
        "fostered record stays verbatim after restart"
    );

    let listed = common::get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.listRecords?repo={did}&collection=org.tangled.track.ticket&limit=50"
        ),
    )
    .await;
    let records = listed["records"].as_array().unwrap();
    assert_eq!(
        records.len(),
        1,
        "restart shouldn't wipe out fostered records from listing"
    );
    assert_eq!(
        records[0]["uri"],
        format!("at://{did}/org.tangled.track.ticket/{FOSTER_RKEY}")
    );

    let bounds = knot_events::ReplayBounds::new(
        knot_events::ReplayEvents::new(1024).unwrap(),
        knot_events::ReplayBytes::new(16 << 20).unwrap(),
    );
    let replayed = world
        .state
        .firehose
        .replay(knot_events::EventCursor::START, bounds);
    for event in &replayed.events {
        let mut read: &[u8] = &event.frame;
        let Ok(header) =
            serde_ipld_dagcbor::de::from_reader_once::<serde_json::Value, _>(&mut read)
        else {
            continue;
        };
        match header["t"].as_str() {
            Some("#identity") | Some("#account") => {
                let Ok(payload) =
                    serde_ipld_dagcbor::de::from_reader_once::<serde_json::Value, _>(&mut read)
                else {
                    continue;
                };
                assert_ne!(
                    payload["did"].as_str(),
                    Some(did.as_str()),
                    "foster knots should never ever ever announce ownership of an identity of a repo it fosters"
                );
            }
            _ => {}
        }
    }
    let path = format!("org.tangled.track.ticket/{FOSTER_RKEY}");
    let mut announced = false;
    for event in &replayed.events {
        let Some(commit) = firehose_commit(&event.frame) else {
            continue;
        };
        if commit.repo != did {
            continue;
        }
        for op in &commit.ops {
            assert_ne!(
                op.action, "delete",
                "knot restart shouldn't emit firehose delete for {}",
                op.path
            );
            announced |= op.action == "create" && op.path == path;
        }
    }
    assert!(announced, "a seeded record announced itself before restart");
}
