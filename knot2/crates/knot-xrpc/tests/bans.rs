mod common;

use http::StatusCode;
use knot_index::Resolved;
use knot_types::{
    AccountDid, Did, Indexers, RecordCollection, RepoDid, ServiceDid, UnixSeconds, Visibility,
};
use serde_json::{Value, json};

use common::{
    World, collaborator_collection, committed_repo, declared, git_router, grant_body,
    grant_delete_body, nsid, owner, post_as, post_authed, service_jwt, sh_git, squid,
};

const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
const DELETE_RECORD: &str = "com.atproto.repo.deleteRecord";

fn world() -> World {
    let bobbin = Did::new_owned(common::bobbin().as_str()).unwrap();
    let defaults = declared(bobbin.as_str(), &["com.atproto.repo.describeRepo"]);
    let world = World::declaring_administered(Indexers::new(vec![defaults]).unwrap());
    world.publish_service(&bobbin, "#tangled_indexer", "https://bobbin.example");
    world.add_member(&owner(), &owner(), UnixSeconds::new(1_000));
    world
}

fn limpet() -> AccountDid {
    AccountDid::new("did:plc:limpet").unwrap()
}

async fn create_repo(world: &World, name: &str, private: bool) -> RepoDid {
    let (status, created) = post_authed(
        world,
        &nsid("org.tangled.repo.createRepo"),
        &owner(),
        json!({ "name": name, "private": private }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "creating {name}: {created}");
    RepoDid::new(created["did"].as_str().unwrap()).unwrap()
}

async fn offer(world: &World, repo: &RepoDid, subject: &AccountDid) -> (StatusCode, Value) {
    post_as(
        world,
        &nsid(CREATE_RECORD),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        grant_body(
            repo,
            &collaborator_collection(),
            subject,
            "2026-09-11T00:00:00Z",
        ),
    )
    .await
}

fn knot_repo(world: &World) -> RepoDid {
    RepoDid::new(world.state.knot_did.as_str()).unwrap()
}

fn block_collection() -> RecordCollection {
    RecordCollection::new("org.tangled.knot.block").unwrap()
}

async fn ban(world: &World, subject: &AccountDid) {
    let body = grant_body(
        &knot_repo(world),
        &block_collection(),
        subject,
        "1970-01-01T00:16:40Z",
    );
    let (status, answer) = post_authed(world, &nsid(CREATE_RECORD), &owner(), body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

async fn unban(world: &World, subject: &AccountDid) {
    let body = grant_delete_body(&knot_repo(world), &block_collection(), subject);
    let (status, answer) = post_authed(world, &nsid(DELETE_RECORD), &owner(), body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

fn collaborates(world: &World, repo: &RepoDid, did: &AccountDid) -> bool {
    world.state.index.ensure_collaborators(repo).unwrap();
    match world.state.index.effective_collaborator(repo, did) {
        Resolved::Ready(collaborates) => collaborates,
        Resolved::Warming => panic!("{repo}'s collaborators are still warming"),
    }
}

fn record_listed(world: &World, repo: &RepoDid, did: &AccountDid) -> bool {
    let key = format!("{}/{}", collaborator_collection(), did);
    let git = knot_git::Repo::open(world.layout.repo_path(repo).unwrap()).unwrap();
    futures::executor::block_on(knot_record::chain::leaves(&git))
        .unwrap()
        .keys()
        .any(|leaf| leaf.as_str() == key)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ban_takes_the_account_off_every_repos_collaborators() {
    let world = world();
    let vault = create_repo(&world, "vault", true).await;
    let atrium = create_repo(&world, "atrium", false).await;
    for repo in [&vault, &atrium] {
        let (status, answer) = offer(&world, repo, &limpet()).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert!(record_listed(&world, repo, &limpet()), "{repo}");
    }
    assert_eq!(
        world.state.index.can_access(&vault, &limpet()),
        Resolved::Ready(true)
    );

    ban(&world, &limpet()).await;
    for repo in [&vault, &atrium] {
        assert!(!collaborates(&world, repo, &limpet()), "{repo}");
        assert!(!record_listed(&world, repo, &limpet()), "{repo}");
    }
    assert_eq!(
        world.state.index.can_access(&vault, &limpet()),
        Resolved::Ready(false)
    );

    unban(&world, &limpet()).await;
    assert!(
        !collaborates(&world, &vault, &limpet()),
        "an unban doesn't bring collaborations back"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_banned_account_cant_be_made_a_collaborator() {
    let world = world();
    let vault = create_repo(&world, "vault", true).await;
    ban(&world, &limpet()).await;

    let (status, answer) = offer(&world, &vault, &limpet()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert!(!collaborates(&world, &vault, &limpet()));

    unban(&world, &limpet()).await;
    let (status, answer) = offer(&world, &vault, &limpet()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(collaborates(&world, &vault, &limpet()));
}

const ZERO_OID: &str = "0000000000000000000000000000000000000000";

fn delete_side(head: &str) -> Vec<u8> {
    let line = format!("{head} {ZERO_OID} refs/heads/side\0report-status delete-refs\n");
    [
        format!("{:04x}{line}", line.len() + 4).into_bytes(),
        b"0000".to_vec(),
    ]
    .concat()
}

fn receive_request(
    repo: &RepoDid,
    pusher: &AccountDid,
    body: axum::body::Body,
) -> http::Request<axum::body::Body> {
    use base64::Engine;
    let token = service_jwt(&nsid("org.tangled.git.receivePack"), pusher);
    let basic =
        base64::engine::general_purpose::STANDARD.encode(format!("x-tangled-token:{token}"));
    http::Request::builder()
        .method("POST")
        .uri(format!("/{repo}/git-receive-pack"))
        .header(http::header::AUTHORIZATION, format!("Basic {basic}"))
        .header(
            http::header::CONTENT_TYPE,
            "application/x-git-receive-pack-request",
        )
        .body(body)
        .unwrap()
}

async fn answer(response: axum::response::Response) -> (StatusCode, axum::body::Bytes) {
    let status = response.status();
    (
        status,
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
}

// the body only gets polled after the push is authorized. that first poll is the held moment
async fn assert_a_held_push_is_refused(revoke: impl FnOnce(&World, &RepoDid)) {
    use tower::ServiceExt;
    let world = world();
    let (repo, _work, head) = committed_repo(&world, "reef", Visibility::Private);
    sh_git(
        &world.layout.repo_path(&repo).unwrap(),
        &["update-ref", "refs/heads/side", &head],
    );
    world.add_collaborator(&repo, &squid(), &owner(), UnixSeconds::new(1_000));
    let router = git_router(&world);

    let (held, holding) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let body = delete_side(&head);
    let stream = futures::stream::once(async move {
        let _ = held.send(());
        let _ = released.await;
        Ok::<_, std::io::Error>(axum::body::Bytes::from(body))
    });
    let pushing = tokio::spawn(router.clone().oneshot(receive_request(
        &repo,
        &squid(),
        axum::body::Body::from_stream(stream),
    )));
    holding
        .await
        .expect("the push was authorized and asks for its body");
    revoke(&world, &repo);
    release.send(()).unwrap();
    let held = answer(pushing.await.unwrap().unwrap()).await;

    let side = knot_types::RefName::new("refs/heads/side").unwrap();
    assert_eq!(
        world
            .layout
            .open(&repo)
            .unwrap()
            .find_ref(&side)
            .unwrap()
            .map(|oid| oid.to_string()),
        Some(head.clone()),
        "the branch survives a push whose pusher lost the right while holding it"
    );
    let fresh = router
        .oneshot(receive_request(
            &repo,
            &squid(),
            axum::body::Body::from(delete_side(&head)),
        ))
        .await
        .unwrap();
    assert_eq!(
        held,
        answer(fresh).await,
        "a held push is refused like a fresh one"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_http_push_held_before_its_body_lands_nothing_after_its_pusher_is_removed() {
    assert_a_held_push_is_refused(|world, repo| {
        world.remove_collaborator(repo, &squid(), UnixSeconds::new(1_000))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_http_push_held_before_its_body_lands_nothing_after_its_pusher_is_banned() {
    assert_a_held_push_is_refused(|world, _| world.ban(&squid(), UnixSeconds::new(1_000))).await;
}

fn lfs_put(
    repo: &RepoDid,
    pusher: &AccountDid,
    oid: &knot_lfs::LfsOid,
    len: usize,
    body: axum::body::Body,
) -> http::Request<axum::body::Body> {
    use base64::Engine;
    let token = service_jwt(&nsid("org.tangled.git.receivePack"), pusher);
    let basic =
        base64::engine::general_purpose::STANDARD.encode(format!("x-tangled-token:{token}"));
    http::Request::builder()
        .method("PUT")
        .uri(format!("/{repo}/info/lfs/objects/{oid}"))
        .header(http::header::AUTHORIZATION, format!("Basic {basic}"))
        .header(http::header::CONTENT_LENGTH, len)
        .body(body)
        .unwrap()
}

fn lfs_oid(data: &[u8]) -> knot_lfs::LfsOid {
    knot_lfs::LfsOid::from_digest(knot_types::Sha256Digest::hash(data))
}

// the body only gets polled after the upload is authorized. that first poll is the held moment
async fn assert_a_held_lfs_upload_is_refused(revoke: impl FnOnce(&World, &RepoDid)) {
    use knot_lfs::{LfsStore, Pool};
    use tower::ServiceExt;
    let world = world();
    let (repo, _work, _) = committed_repo(&world, "reef", Visibility::Private);
    world.add_collaborator(&repo, &squid(), &owner(), UnixSeconds::new(1_000));
    let router = git_router(&world);

    let allowed: &[u8] = b"uploaded while allowed";
    let kept = lfs_oid(allowed);
    let (status, _) = answer(
        router
            .clone()
            .oneshot(lfs_put(
                &repo,
                &squid(),
                &kept,
                allowed.len(),
                allowed.into(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "a collaborator's upload lands");
    assert!(world.lfs.probe(Pool::Lfs, &repo, &kept).unwrap().is_some());

    let data: &'static [u8] = b"uploaded after losing the right";
    let oid = lfs_oid(data);
    let (held, holding) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let stream = futures::stream::once(async move {
        let _ = held.send(());
        let _ = released.await;
        Ok::<_, std::io::Error>(axum::body::Bytes::from_static(data))
    });
    let uploading = tokio::spawn(router.clone().oneshot(lfs_put(
        &repo,
        &squid(),
        &oid,
        data.len(),
        axum::body::Body::from_stream(stream),
    )));
    holding
        .await
        .expect("the upload was authorized and asks for its body");
    revoke(&world, &repo);
    release.send(()).unwrap();
    let held = answer(uploading.await.unwrap().unwrap()).await;

    assert_eq!(
        world.lfs.probe(Pool::Lfs, &repo, &oid).unwrap(),
        None,
        "an upload whose uploader lost the right while holding it stores nothing"
    );
    let fresh = router
        .oneshot(lfs_put(&repo, &squid(), &oid, data.len(), data.into()))
        .await
        .unwrap();
    assert_eq!(
        held,
        answer(fresh).await,
        "a held upload is refused like a fresh one"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_http_lfs_upload_held_before_its_body_stores_nothing_after_its_uploader_is_removed() {
    assert_a_held_lfs_upload_is_refused(|world, repo| {
        world.remove_collaborator(repo, &squid(), UnixSeconds::new(1_000))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_http_lfs_upload_held_before_its_body_stores_nothing_after_its_uploader_is_banned() {
    assert_a_held_lfs_upload_is_refused(|world, _| world.ban(&squid(), UnixSeconds::new(1_000)))
        .await;
}
