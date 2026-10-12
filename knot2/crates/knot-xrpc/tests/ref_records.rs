mod common;

use common::{
    World, commit_file, empty_repo, get_json, http_push, nsid, owner, percent_encode, post_authed,
    serve_pushes, sh_git,
};
use knot_events::{EventCursor, ReplayBounds, ReplayBytes, ReplayEvents};
use knot_record::{chain, git_ref};
use knot_types::{
    AccountDid, Did, KnotServiceUrl, RecordCollection, RepoDid, RepoName, UnixMicros, UnixSeconds
};
use serde::Deserialize;
use serde_json::Value;

fn collection() -> RecordCollection {
    RecordCollection::new("sh.tangled.git.ref").unwrap()
}

fn seed(work: &std::path::Path, contents: &[u8]) {
    commit_file(
        work,
        "README.md",
        contents,
        "first",
        "2026-06-01T12:30:00+02:00",
    );
}

async fn records(world: &World, did: &RepoDid) -> Vec<Value> {
    get_json(
        world,
        &format!(
            "/xrpc/com.atproto.repo.listRecords?repo={}&collection={}",
            percent_encode(did.as_str()),
            collection()
        ),
    )
    .await["records"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn record_of<'r>(items: &'r [Value], rkey: &str) -> &'r Value {
    items
        .iter()
        .find(|item| {
            item["uri"]
                .as_str()
                .is_some_and(|uri| uri.ends_with(&format!("{}/{rkey}", collection())))
        })
        .unwrap_or_else(|| panic!("no record for rkey {rkey} in {items:?}"))
}

#[derive(Debug, Deserialize)]
struct OpProbe {
    action: String,
    path: String,
}

#[derive(Deserialize)]
struct CommitProbe {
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
async fn a_push_lands_one_record_per_ref_the_knot_serves_over_com_atproto() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("squid").unwrap());
    seed(work.path(), b"hello\n");
    sh_git(work.path(), &["tag", "v1"]);
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["main", "v1"]).await;

    let items = records(&world, &did).await;
    assert_eq!(items.len(), 2, "one record per live ref: {items:?}");
    let main = record_of(&items, "refs~2fheads~2fmain");
    assert_eq!(
        main["value"]["$type"], collection().as_str(),
        "the stored bytes carry their own type"
    );
    assert_eq!(
        main["value"]["sha"],
        sh_git(work.path(), &["rev-parse", "refs/heads/main"]),
        "the record value is the ref's present object"
    );
    assert_eq!(
        main["value"]["x-tngl-editor"], owner().as_str(),
        "the pusher rides the undeclared editor field"
    );
    assert_eq!(
        record_of(&items, "refs~2ftags~2fv1")["value"]["sha"],
        sh_git(work.path(), &["rev-parse", "refs/tags/v1"]),
        "an annotated tag records its tag object"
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
    assert_eq!(
        records(&world, &did).await.len(),
        3,
        "the branch's record landed before anything deletes it"
    );

    http_push(work.path(), addr, &did, &owner(), &[":feature"]).await;
    let items = records(&world, &did).await;
    assert_eq!(items.len(), 2, "the deleted branch's record went with it");
    assert!(record_of(&items, "refs~2fheads~2fmain")["value"].is_object());
    let deletes = frames(&world)
        .into_iter()
        .filter_map(|(_, payload)| payload)
        .flat_map(|payload| payload.ops)
        .filter(|op| op.action == "delete")
        .map(|op| op.path.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        deletes,
        [format!("{}/refs~2fheads~2ffeature", collection())],
        "the deletion rides the op list as a deleteRecord"
    );
}

#[tokio::test]
async fn the_pusher_and_the_skip_ci_option_ride_the_undeclared_fields() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("anemone").unwrap());
    seed(work.path(), b"first\n");
    let limpet = AccountDid::new("did:plc:limpet").unwrap();
    world.add_collaborator(&did, &limpet, &owner(), UnixSeconds::new(1_000));
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["-o", "skip-ci", "main"]).await;

    commit_file(
        work.path(),
        "kelp.txt",
        b"frond\n",
        "second",
        "2026-06-01T12:31:00+02:00",
    );
    sh_git(work.path(), &["checkout", "-q", "-b", "feature"]);
    http_push(work.path(), addr, &did, &limpet, &["feature"]).await;

    let items = records(&world, &did).await;
    assert_eq!(items.len(), 2, "main and feature, one record each");
    let main = record_of(&items, "refs~2fheads~2fmain");
    assert_eq!(
        main["value"]["x-tngl-editor"], owner().as_str(),
        "a push that doesn't touch main leaves its stored record bytes alone"
    );
    assert_eq!(
        main["value"]["x-tngl-push-options"][0], "skip-ci",
        "the options of the push that moved main stay with it"
    );
    let feature = record_of(&items, "refs~2fheads~2ffeature");
    assert_eq!(
        feature["value"]["x-tngl-editor"], "did:plc:limpet",
        "the collaborator's push names the collaborator"
    );
    assert!(
        feature["value"].get("x-tngl-push-options").is_none(),
        "Push without options doesn't write options field"
    );

    let settled = chain::tip(&world.layout.open(&did).unwrap())
        .unwrap()
        .unwrap()
        .git;
    http_push(work.path(), addr, &did, &owner(), &["feature"]).await;
    assert_eq!(
        chain::tip(&world.layout.open(&did).unwrap())
            .unwrap()
            .unwrap()
            .git,
        settled,
        "a no-op update, the shape git push --mirror sends for every current ref, writes nothing"
    );
    assert_eq!(
        record_of(&records(&world, &did).await, "refs~2fheads~2ffeature")["value"]["x-tngl-editor"],
        "did:plc:limpet",
        "the no-op re-push leaves the stored record bytes alone"
    );
}

#[tokio::test]
async fn a_mirror_sized_first_push_chunks_at_two_hundred_ops() {
    let world = World::new();
    let (did, _bare, work) = empty_repo(&world, &RepoName::new("atoll").unwrap());
    seed(work.path(), b"first\n");
    (1..=250).for_each(|branch| {
        sh_git(work.path(), &["branch", &format!("b{branch}")]);
    });
    let addr = serve_pushes(&world).await;
    http_push(work.path(), addr, &did, &owner(), &["--all"]).await;

    let repo = world.layout.open(&did).unwrap();
    let tip = chain::tip(&repo).unwrap().expect("the chain exists");
    let framed = chain::framed_revs(&repo, tip.git, UnixMicros::new(0), 400);
    assert!(framed.found.len() >= 2, "251 refs need several commits");
    let mut creates = 0usize;
    let seqs = framed
        .found
        .iter()
        .map(|(seq, oid)| {
            let frame = chain::frame_blob(&repo, *oid)
                .unwrap()
                .expect("every commit in this chain frames");
            let (kind, payload) = decoded(&frame);
            assert_eq!(kind, "#commit", "a chain commit frames as #commit");
            let payload = payload.expect("#commit carries its payload");
            assert_eq!(
                payload.seq,
                seq.get(),
                "a chunk's frame seq is the microsecond field of its own rev"
            );
            assert!(
                payload.ops.len() <= chain::MAX_OPS_PER_COMMIT,
                "a chunk respects the firehose operation ceiling"
            );
            assert!(
                payload.ops.iter().all(|op| {
                    op.action == "create"
                        && (op
                            .path
                            .starts_with(&format!("{}/refs~2fheads~2f", collection()))
                            || op.path == "org.tangled.git.refs/self")
                }),
                "every op names a head ref record or the summary seeded at birth: {:?}",
                payload.ops
            );
            creates += payload
                .ops
                .iter()
                .filter(|op| {
                    op.path
                        .starts_with(&format!("{}/refs~2fheads~2f", collection()))
                })
                .count();
            *seq
        })
        .collect::<Vec<_>>();
    assert_eq!(creates, 251, "main plus 250 branches, one op each");
    assert!(
        seqs.windows(2).all(|pair| pair[0] > pair[1]),
        "framed_revs walks newest first and no two commits share a seq"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_boot_pass_catches_up_a_ref_that_moved_without_a_record() {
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

    let items = records(&world, &did).await;
    assert_eq!(items.len(), 2, "the boot pass materialized the drift");
    let ghost = record_of(&items, "refs~2fheads~2fghost");
    assert_eq!(ghost["value"]["sha"], main.to_hex());
    assert!(
        ghost["value"].get("x-tngl-editor").is_none(),
        "a catch-up record names no editor, because one commit merged an unknown author"
    );
    assert!(
        ghost["value"].get("x-tngl-push-options").is_none(),
        "a catch-up record carries no options"
    );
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
        "a second boot with nothing to do moves no tip"
    );

    let long = "a".repeat(git_ref::MAX_RKEY_BYTES);
    sh_git(work.path(), &["branch", &long]);
    http_push(work.path(), addr, &did, &owner(), &["main", &long]).await;
    let items = records(&world, &did).await;
    assert_eq!(
        items.len(),
        2,
        "the over-budget ref is skipped and the rest syncs: {items:?}"
    );
    assert_eq!(
        record_of(&items, "refs~2fheads~2fmain")["value"]["sha"],
        sh_git(work.path(), &["rev-parse", "refs/heads/main"]),
        "main's record stays live beside the skipped ref"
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
    let (status, created) = post_authed(
        &world,
        &nsid("org.tangled.repo.createRepo"),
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
            .expect("a created repo answers its did"),
    )
    .unwrap();

    // the fork populates through the background importer, so the birth records land
    // once its fetch finishes; the timeout only bounds the failure, never the success
    let before = world.state.imports.processed();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while world.state.imports.processed() == before {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the importer never finished the fork's fetch");
    let items = records(&world, &fork_did).await;
    let main = record_of(&items, "refs~2fheads~2fmain");
    assert_eq!(
        main["value"]["sha"],
        sh_git(work.path(), &["rev-parse", "refs/heads/main"]),
        "the seeded record names the upstream tip"
    );
    assert_eq!(
        main["value"]["$type"], collection().as_str(),
        "the seeded bytes carry the collection type"
    );
    assert!(
        main["value"].get("x-tngl-editor").is_none(),
        "a fork's birth record names no pusher"
    );
}

#[tokio::test]
async fn create_repo_writes_its_manifest_into_the_repo_account() {
    let world = World::new();
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    let (status, created) = post_authed(
        &world,
        &nsid("org.tangled.repo.createRepo"),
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
    let (status, _) = post_authed(
        &world,
        &nsid("sh.tangled.repo.create"),
        &owner(),
        serde_json::json!({ "rkey": "lagoon", "name": "lagoon" }),
    )
    .await;
    assert_eq!(status, http::StatusCode::NOT_FOUND);
}
