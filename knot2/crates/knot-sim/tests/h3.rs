mod common;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use common::{Edge, extract_pack, fetch_body, git, index_pack, object_set};
use http::Method;
use knot_edge::RequiresFullHandshake;
use knot_git::Layout;
use knot_pack::{RepoLookup, RepoResolver, RepoTarget};
use knot_types::{ObjectFormat, RepoDid};

fn seed_bare(work: &Path, bare: &Path, format: ObjectFormat) -> String {
    let fmt = format!("--object-format={}", format.capability());
    std::fs::create_dir_all(work).unwrap();
    git(work, &["init", &fmt, "-q", "-b", "main"]);
    std::fs::write(work.join("README.md"), "h3 over the simulated quic edge\n").unwrap();
    git(work, &["add", "-A"]);
    git(work, &["commit", "-q", "-m", "c1"]);
    std::fs::write(work.join("extra.txt"), "a second object\n").unwrap();
    git(work, &["add", "-A"]);
    git(work, &["commit", "-q", "-m", "c2"]);
    git(work, &["push", "-q", bare.to_str().unwrap(), "main"]);
    git(bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(work, &["rev-parse", "HEAD"])
}

fn init(dir: &Path, format: ObjectFormat) {
    std::fs::create_dir_all(dir).unwrap();
    let fmt = format!("--object-format={}", format.capability());
    git(dir, &["init", &fmt, "-q", dir.to_str().unwrap()]);
}

fn serve_dids() -> Arc<dyn RepoResolver> {
    Arc::new(
        |target: &RepoTarget, _viewer: &knot_acl::Viewer| match target {
            RepoTarget::Did(did) => RepoLookup::Hosted(knot_acl::ReadGrant::internal(did.clone())),
            RepoTarget::OwnerPath(_, _) => RepoLookup::Unhosted,
        },
    )
}

async fn clone_over_h3(edge: &Edge, did: &RepoDid, tip: &str) -> Vec<u8> {
    let connection = edge
        .client
        .connect(edge.addr, "localhost")
        .unwrap()
        .await
        .unwrap();
    let quic = connection.clone();
    let (mut driver, mut sender) = h3::client::new(h3_quinn::Connection::new(connection))
        .await
        .unwrap();
    let drive = tokio::spawn(async move {
        let _ = std::future::poll_fn(|cx| driver.poll_close(cx)).await;
    });

    let warmup = http::Request::get(format!(
        "https://localhost/{did}/info/refs?service=git-upload-pack"
    ))
    .header("git-protocol", "version=2")
    .body(())
    .unwrap();
    let mut warm = sender.send_request(warmup).await.unwrap();
    common::finish_request(&mut warm).await;
    assert!(
        warm.recv_response().await.unwrap().status().is_success(),
        "h3 info/refs advertisement must serve over QUIC"
    );
    common::drain(&mut warm).await;

    let request = http::Request::builder()
        .method(Method::POST)
        .uri(format!("https://localhost/{did}/git-upload-pack"))
        .header("content-type", "application/x-git-upload-pack-request")
        .header("git-protocol", "version=2")
        .body(())
        .unwrap();
    let mut stream = sender.send_request(request).await.unwrap();
    stream.send_data(fetch_body(tip)).await.unwrap();
    common::finish_request(&mut stream).await;
    let response = stream.recv_response().await.unwrap();
    assert!(
        response.status().is_success(),
        "h3 upload-pack returned {}",
        response.status()
    );
    let out = common::drain(&mut stream).await;
    quic.close(0u32.into(), b"done");
    drive.abort();
    out
}

async fn cloned_set(
    layout: &Layout,
    did: &RepoDid,
    tip: &str,
    format: ObjectFormat,
) -> BTreeSet<String> {
    let certdir = tempfile::tempdir().unwrap();
    let clonedir = tempfile::tempdir().unwrap();
    let edge = common::serve_edge(certdir.path(), || {
        let (write_routes, advertisement) = knot_pack::edge_routes(knot_pack::EdgeConfig {
            pack_slots: knot_resource::PackSlots::new(4),
            ..knot_pack::EdgeConfig::serving(
                knot_acl::Repos::new(layout.clone()),
                serve_dids(),
                Arc::new(knot_runtime::SystemClock),
            )
        });
        (RequiresFullHandshake::new(write_routes), advertisement)
    })
    .await;
    let pack = extract_pack(&clone_over_h3(&edge, did, tip).await);
    edge.shutdown.cancel();
    edge.task.abort();
    init(clonedir.path(), format);
    index_pack(clonedir.path(), &pack);
    object_set(clonedir.path())
}

async fn the_live_h3_transport_is_logically_reproducible(format: ObjectFormat, did: &RepoDid) {
    let scan = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();

    let layout = Layout::new(scan.path()).with_object_format(format);
    layout.create(did).unwrap();
    let bare = layout.repo_path(did).unwrap();
    let tip = seed_bare(&scratch.path().join("work"), &bare, format);
    let truth = object_set(&bare);

    let first = cloned_set(&layout, did, &tip, format).await;
    let second = cloned_set(&layout, did, &tip, format).await;

    assert_eq!(
        first, second,
        "{format:?}: two independent live h3 connections must deliver the same object set"
    );
    assert_eq!(
        first, truth,
        "{format:?}: the h3 clone's object set must equal the bare's full object set"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_h3_transport_replays_to_the_same_object_set_off_the_recorded_trace() {
    the_live_h3_transport_is_logically_reproducible(
        ObjectFormat::SHA1,
        &RepoDid::new("did:plc:squid").unwrap(),
    )
    .await;
    the_live_h3_transport_is_logically_reproducible(
        ObjectFormat::SHA256,
        &RepoDid::new("did:plc:cuttle").unwrap(),
    )
    .await;
}
