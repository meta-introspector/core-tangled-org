mod common;

use common::{
    World, commit_file, empty_repo, get_json, http_push, owner, percent_encode, serve_pushes,
    sh_git,
};
use knot_events::{EventCursor, ReplayBounds, ReplayBytes, ReplayEvents};
use knot_record::{chain, git_refs};
use knot_types::{
    Did, KnotServiceUrl, RecordAddress, RecordCollection, RecordRkey, RepoDid, RepoName,
    UnixSeconds,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

use base64::Engine as _;

fn seed(work: &std::path::Path, contents: &[u8]) {
    commit_file(
        work,
        "README.md",
        contents,
        "first",
        "2026-06-01T12:30:00+02:00",
    );
}

async fn snapshot(world: &World, did: &RepoDid) -> Value {
    get_json(
        world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={}&collection={}&rkey=self",
            percent_encode(did.as_str()),
            git_refs::GIT_REFS_COLLECTION,
        ),
    )
    .await
}

/// The snapshot's packed refs are dag-cbor bytes, so JSON serves them
/// base64-wrapped. The test unpacks them back into "<sha> <ref>" lines.
fn packed_lines(record: &Value) -> Vec<String> {
    let wrapped = record["value"]["refs"]["$bytes"]
        .as_str()
        .expect("the refs field is the wrapped bytes");
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(wrapped)
        .expect("the knot wrote standard base64");
    String::from_utf8(bytes)
        .expect("the packed refs are utf-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn sha_of(lines: &[String], refname: &str) -> String {
    lines
        .iter()
        .find_map(|line| line.strip_suffix(&format!(" {refname}")))
        .unwrap_or_else(|| panic!("no {refname} in {lines:?}"))
        .to_owned()
}

#[derive(Debug, Deserialize)]
struct OpProbe {
    action: String,
    path: String,
}

#[derive(Deserialize)]
struct CommitProbe {
    #[allow(dead_code)]
    seq: u64,
    ops: Vec<OpProbe>,
}

fn decoded(frame: &[u8]) -> (&'static str, Option<CommitProbe>) {
    let mut read = frame;
    let header: Value = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
    match header["t"].as_str().unwrap() {
        "#commit" => {
            let payload: CommitProbe = serde_ipld_dagcbor::de::from_reader_once(&mut read).unwrap();
            ("#commit", Some(payload))
        }
        "#sync" => ("#sync", None),
        _ => ("#ignored", None),
    }
}

fn frames(world: &World) -> Vec<(&'static str, Option<CommitProbe>)> {
    world
        .state
        .firehose
        .replay(
            EventCursor::START,
            ReplayBounds::new(
                ReplayEvents::new(4096).unwrap(),
                ReplayBytes::new(16 << 20).unwrap(),
            ),
        )
        .events
        .iter()
        .map(|event| decoded(&event.frame))
        .filter(|(kind, _)| *kind != "#ignored")
        .collect()
}

#[tokio::test]
async fn a_push_stores_the_refs_snapshot_the_knot_serves_over_com_atproto() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("squid").unwrap());
    seed(work.path(), b"hello\n");
    sh_git(work.path(), &["tag", "v1"]);
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["main", "v1"]).await;

    let record = snapshot(&world, &did).await;
    assert_eq!(
        record["value"]["$type"],
        git_refs::GIT_REFS_COLLECTION,
        "the stored bytes include their own type"
    );
    assert_eq!(
        record["value"]["defaultBranch"], "main",
        "the snapshot reports the default branch"
    );
    let lines = packed_lines(&record);
    assert_eq!(
        lines,
        vec![
            format!(
                "{} refs/heads/main",
                sh_git(work.path(), &["rev-parse", "refs/heads/main"])
            ),
            format!(
                "{} refs/tags/v1",
                sh_git(work.path(), &["rev-parse", "refs/tags/v1"])
            ),
        ],
        "the packed refs list every live ref, sorted by name"
    );

    let kinds = frames(&world)
        .into_iter()
        .map(|(kind, _)| kind)
        .collect::<Vec<_>>();
    assert!(
        kinds.contains(&"#commit"),
        "the push's ops ride #commit frames"
    );
    assert!(
        kinds.contains(&"#sync"),
        "a chain born from this push closes with #sync"
    );

    sh_git(work.path(), &["branch", "feature"]);
    http_push(work.path(), addr, &did, &owner(), &["feature"]).await;
    let lines = packed_lines(&snapshot(&world, &did).await);
    assert_eq!(
        lines.len(),
        3,
        "the branch is written into the snapshot before anything deletes it"
    );

    http_push(work.path(), addr, &did, &owner(), &[":feature"]).await;
    let lines = packed_lines(&snapshot(&world, &did).await);
    assert_eq!(
        lines.len(),
        2,
        "the snapshot no longer lists the deleted branch"
    );
    assert!(
        lines
            .iter()
            .all(|line| !line.ends_with("refs/heads/feature")),
        "the repo serves exactly the refs in the packed refs"
    );
}

#[tokio::test]
async fn the_refs_snapshot_appears_on_the_firehose_as_a_create_then_updates() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("auger").unwrap());
    seed(work.path(), b"hello\n");
    sh_git(work.path(), &["branch", "feature"]);
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["main", "feature"]).await;

    let snapshot_ops = |world: &World| {
        frames(world)
            .into_iter()
            .filter_map(|(_, payload)| payload)
            .flat_map(|payload| payload.ops)
            .filter(|op| op.path == format!("{}/self", git_refs::GIT_REFS_COLLECTION))
            .map(|op| op.action)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        snapshot_ops(&world),
        ["create"],
        "the push's #commit frame includes the snapshot record's create"
    );

    http_push(work.path(), addr, &did, &owner(), &[":feature"]).await;
    assert_eq!(
        snapshot_ops(&world),
        ["create", "update"],
        "a branch delete is another update to the snapshot record, never a delete op"
    );
}

#[tokio::test]
async fn repushing_identical_refs_is_a_no_op() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("anemone").unwrap());
    seed(work.path(), b"first\n");
    sh_git(work.path(), &["checkout", "-q", "-b", "feature"]);
    commit_file(
        work.path(),
        "kelp.txt",
        b"frond\n",
        "second",
        "2026-06-01T12:31:00+02:00",
    );
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["main", "feature"]).await;

    let latest_path = format!(
        "/xrpc/com.atproto.sync.getLatestCommit?did={}",
        percent_encode(did.as_str()),
    );
    let settled = get_json(&world, &latest_path).await;
    let record = snapshot(&world, &did).await;
    let frames_before = frames(&world).len();

    http_push(work.path(), addr, &did, &owner(), &["main", "feature"]).await;
    assert_eq!(
        get_json(&world, &latest_path).await,
        settled,
        "a no-op re-push, the shape git push --mirror sends for every current ref, won't move a commit"
    );
    assert_eq!(
        snapshot(&world, &did).await,
        record,
        "the stored snapshot bytes are what the first push wrote"
    );
    assert_eq!(
        frames(&world).len(),
        frames_before,
        "a no-op re-push doesn't emit firehose frames"
    );
}

#[tokio::test]
async fn the_legacy_sweep_deletes_old_ref_records_and_survives_its_chunking() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("atoll").unwrap());
    seed(work.path(), b"first\n");
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["main"]).await;
    let snapshot_before = snapshot(&world, &did).await;

    let legacy = RecordCollection::new("sh.tangled.git.ref").unwrap();
    let ops: Vec<(RecordAddress, chain::RecordOp)> = (0..205)
        .map(|nth| {
            (
                RecordAddress::new(
                    legacy.clone(),
                    RecordRkey::new(format!("legacy~{nth:03}")).unwrap(),
                ),
                chain::RecordOp::Create {
                    record: knot_types::RecordBody::new(
                        serde_ipld_dagcbor::to_vec(&serde_json::json!({
                            "$type": "sh.tangled.git.ref",
                            "sha": "0".repeat(40),
                            "createdAt": "2026-06-01T12:30:00Z",
                        }))
                        .unwrap(),
                    )
                    .unwrap(),
                },
            )
        })
        .collect();
    let layout = world.layout.clone();
    let chunks = tokio::task::spawn_blocking({
        let state = Arc::clone(&world.state);
        let did = did.clone();
        move || {
            let git = layout.open(&did).unwrap();
            let signer = state.secrets.signer(&state.knot_did).unwrap();
            let now = UnixSeconds::new(2_000);
            let feed = knot_xrpc::feed_of(&state, &did);
            let mut emit = feed.emit(&did, now);
            let chunks = futures::executor::block_on(chain::apply(
                &git, &did, &ops, &signer, &mut *emit, now,
            ))
            .unwrap();
            emit.finish().unwrap();
            chunks
        }
    })
    .await
    .unwrap();
    assert_eq!(
        chunks.len(),
        2,
        "205 creates split past the 200 ops each commit allows"
    );
    let seeded = get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={}&collection=sh.tangled.git.ref&rkey=legacy~000",
            percent_encode(did.as_str()),
        ),
    )
    .await;
    assert_eq!(seeded["value"]["$type"], "sh.tangled.git.ref");

    let swept = tokio::task::spawn_blocking({
        let state = Arc::clone(&world.state);
        move || knot_xrpc::migrate::legacy_state(&state)
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        swept, 2,
        "the sweep's deletes split across 2 chain commits of their own"
    );
    let empty = get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection=sh.tangled.git.ref",
            percent_encode(did.as_str()),
        ),
    )
    .await;
    assert!(
        empty["records"].as_array().unwrap().is_empty(),
        "the legacy collection serves an empty page after the sweep"
    );
    let (status, error) = common::get_error(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={}&collection=sh.tangled.git.ref&rkey=legacy~000",
            percent_encode(did.as_str()),
        ),
    )
    .await;
    assert_eq!(
        (status, error.as_str()),
        (http::StatusCode::BAD_REQUEST, "RecordNotFound")
    );
    assert_eq!(
        snapshot(&world, &did).await,
        snapshot_before,
        "the sweep won't touch the refs snapshot the push wrote"
    );
    let deletes = frames(&world)
        .into_iter()
        .filter_map(|(_, payload)| payload)
        .flat_map(|payload| payload.ops)
        .filter(|op| op.action == "delete" && op.path.starts_with("sh.tangled.git.ref/"))
        .count();
    assert_eq!(
        deletes, 205,
        "the sweep will emit a firehose delete for every legacy record, across the chunk boundary"
    );

    let frames_after_sweep = frames(&world).len();
    let again = tokio::task::spawn_blocking({
        let state = Arc::clone(&world.state);
        move || knot_xrpc::migrate::legacy_state(&state)
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(again, 0, "a second sweep is a no-op");
    assert_eq!(
        frames(&world).len(),
        frames_after_sweep,
        "the second sweep doesn't emit frames"
    );
    assert_eq!(
        snapshot(&world, &did).await,
        snapshot_before,
        "the snapshot is unchanged after the second sweep"
    );
}

#[tokio::test]
async fn the_legacy_sweep_drops_leftover_hidden_refs() {
    let world = World::new();
    let (did, bare, work) = empty_repo(&world, &RepoName::new("lagoon").unwrap());
    let bare = std::path::Path::new(&bare);
    seed(work.path(), b"first\n");
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["main"]).await;

    let repo = world.layout.open(&did).unwrap();
    let main_ref = knot_types::RefName::new("refs/heads/main").unwrap();
    let main = repo.find_ref(&main_ref).unwrap().unwrap();
    repo.update_ref(&knot_git::RefUpdate::Create {
        name: knot_types::RefName::new("refs/hidden/feature/main").unwrap(),
        new: main,
    })
    .unwrap();

    let sweep = || {
        let state = Arc::clone(&world.state);
        tokio::task::spawn_blocking(move || knot_xrpc::migrate::legacy_state(&state))
    };
    sweep().await.unwrap().unwrap();

    let hidden = sh_git(
        bare,
        &["for-each-ref", "--format=%(refname)", "refs/hidden"],
    );
    assert!(hidden.is_empty(), "hidden refs are swept: {hidden}");
    assert_eq!(
        world
            .layout
            .open(&did)
            .unwrap()
            .find_ref(&main_ref)
            .unwrap(),
        Some(main),
        "public refs are untouched"
    );

    assert_eq!(
        sweep().await.unwrap().unwrap(),
        0,
        "a second sweep is a no-op"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_boot_pass_catches_up_refs_that_moved_without_a_record() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("coral").unwrap());
    seed(work.path(), b"first\n");
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["main"]).await;

    let repo = world.layout.open(&did).unwrap();
    let main = repo
        .find_ref(&knot_types::RefName::new("refs/heads/main").unwrap())
        .unwrap()
        .unwrap();
    repo.update_ref(&knot_git::RefUpdate::Create {
        name: knot_types::RefName::new("refs/heads/ghost").unwrap(),
        new: main,
    })
    .unwrap();
    let state = std::sync::Arc::clone(&world.state);
    tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
        .await
        .unwrap();

    let lines = packed_lines(&snapshot(&world, &did).await);
    assert_eq!(sha_of(&lines, "refs/heads/ghost"), main.to_hex());
    assert_eq!(sha_of(&lines, "refs/heads/main"), main.to_hex());
    assert_eq!(
        frames(&world).last().map(|(kind, _)| kind),
        Some(&"#sync"),
        "recovery closes with a #sync frame"
    );

    let settled = chain::tip(&world.layout.open(&did).unwrap())
        .unwrap()
        .unwrap();
    let state = std::sync::Arc::clone(&world.state);
    tokio::task::spawn_blocking(move || knot_xrpc::materialize::enable_surfaces(&state))
        .await
        .unwrap();
    assert_eq!(
        chain::tip(&world.layout.open(&did).unwrap())
            .unwrap()
            .unwrap()
            .git,
        settled.git,
        "a second boot without drift doesn't move the tip"
    );
}

#[tokio::test]
async fn created_fork_serves_its_upstream_refs_at_birth() {
    let world = World::administered();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let (source_did, _bare, work) = empty_repo(&world, &RepoName::new("anchorage").unwrap());
    seed(work.path(), b"base\n");
    sh_git(work.path(), &["tag", "v1"]);
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &source_did, &owner(), &["main", "v1"]).await;

    world.publish_plc_pds(
        &Did::new_owned(source_did.as_str()).unwrap(),
        &KnotServiceUrl::new("https://knot.nel.pet").unwrap(),
    );
    let (status, created) = common::post_authed(
        &world,
        &common::nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({
            "name": "reef",
            "source": {
                "$type": "org.tangled.repo.defs#sourceTangled",
                "did": &source_did,
            },
        }),
    )
    .await;
    assert_eq!(
        status,
        http::StatusCode::OK,
        "fork create failed: {created}"
    );
    let fork_did = RepoDid::new(
        created["did"]
            .as_str()
            .expect("a created repo returns its did"),
    )
    .unwrap();

    // the fork populates through the background importer, so the birth records are written
    // once its fetch finishes; the timeout only bounds the failure, never the success
    let before = world.state.imports.processed();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while world.state.imports.processed() == before {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the importer never finished the fork's fetch");
    let record = snapshot(&world, &fork_did).await;
    assert_eq!(
        record["value"]["defaultBranch"], "main",
        "the fork's snapshot reports the default branch it took from the upstream"
    );
    let lines = packed_lines(&record);
    assert_eq!(
        sha_of(&lines, "refs/heads/main"),
        sh_git(work.path(), &["rev-parse", "refs/heads/main"]),
        "the seeded snapshot reports the upstream tip"
    );
    assert_eq!(
        sha_of(&lines, "refs/tags/v1"),
        sh_git(work.path(), &["rev-parse", "refs/tags/v1"]),
        "the seeded snapshot includes the upstream's tag"
    );
}

#[tokio::test]
async fn create_repo_writes_its_manifest_into_the_repo_account() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let (status, created) = common::post_authed(
        &world,
        &common::nsid("org.tangled.repo.createRepo"),
        &owner(),
        serde_json::json!({
            "name": "Lagoon",
            "description": "a shallow lagoon",
            "topics": ["reef", "tide"],
            "website": "https://lagoon.example/",
        }),
    )
    .await;
    assert_eq!(status, http::StatusCode::OK, "create failed: {created}");
    let did = created["did"].as_str().unwrap();

    let record = get_json(
        &world,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={did}&collection=org.tangled.repo.manifest&rkey=self"
        ),
    )
    .await;
    let value = &record["value"];
    assert_eq!(value["$type"], "org.tangled.repo.manifest");
    assert_eq!(value["declaration"]["owner"], owner().as_str());
    assert_eq!(value["declaration"]["name"], "Lagoon");
    assert_eq!(value["description"], "a shallow lagoon");
    assert_eq!(value["topics"], serde_json::json!(["reef", "tide"]));
    assert_eq!(value["website"], "https://lagoon.example/");

    assert!(
        frames(&world)
            .iter()
            .any(|(_, payload)| payload.as_ref().is_some_and(|payload| {
                payload
                    .ops
                    .iter()
                    .any(|op| op.action == "create" && op.path == "org.tangled.repo.manifest/self")
            })),
        "the manifest's create rides the firehose"
    );
}

#[tokio::test]
async fn the_legacy_create_route_is_gone() {
    let world = World::new();
    let (status, _) = common::post_authed(
        &world,
        &common::nsid("sh.tangled.repo.create"),
        &owner(),
        serde_json::json!({ "rkey": "lagoon", "name": "lagoon" }),
    )
    .await;
    assert_eq!(status, http::StatusCode::NOT_FOUND);
}
