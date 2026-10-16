mod common;

use axum::Router;
use axum::body::{Body, Bytes};
use http::{Request, StatusCode, header};
use tower::ServiceExt;

use knot_lfs::{ClaimedSize, LfsOid, LfsStore, Pool};
use knot_types::{AccountDid, RepoDid, RepoName, RepoRkey, Syncers, Visibility};

use common::{
    World, commit_file, declared, git_router, nsid, owner, service_jwt, sh_git, tag_early,
};

const PUSH: &str = "org.tangled.git.receivePack";
const FETCH: &str = "org.tangled.git.uploadPack";
const MEDIA: &[u8] = b"media that only members may fetch";

struct Stand {
    world: World,
    router: Router,
    hidden: RepoDid,
    open: RepoDid,
    ghost: RepoDid,
    work: tempfile::TempDir,
    head: String,
}

fn stranger() -> AccountDid {
    AccountDid::new("did:plc:stranger").unwrap()
}

fn bearer(actor: &AccountDid) -> String {
    bearer_for(PUSH, actor)
}

fn bearer_for(lxm: &str, actor: &AccountDid) -> String {
    format!("Bearer {}", service_jwt(&nsid(lxm), actor))
}

fn repo(world: &World, name: &str, visibility: Visibility) -> (RepoDid, tempfile::TempDir, String) {
    let did = RepoDid::new(format!("did:plc:{name}fixture")).unwrap();
    world.layout.create(&did).unwrap();
    world.register_as(
        &did,
        &RepoName::new(name).unwrap(),
        &RepoRkey::new(name).unwrap(),
        visibility,
    );
    let work = tempfile::tempdir().unwrap();
    sh_git(work.path(), &["init", "-q", "-b", "main"]);
    commit_file(
        work.path(),
        "README.md",
        name.as_bytes(),
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    let bare = world.layout.repo_path(&did).unwrap();
    sh_git(work.path(), &["push", "-q", bare.to_str().unwrap(), "main"]);
    sh_git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let head = sh_git(work.path(), &["rev-parse", "HEAD"])
        .trim()
        .to_string();
    (did, work, head)
}

fn stand() -> Stand {
    stand_in(World::new())
}

fn stand_in(world: World) -> Stand {
    let (hidden, work, head) = repo(&world, "hidden", Visibility::Private);
    let (open, _open_work, _) = repo(&world, "open", Visibility::Public);
    let router = git_router(&world);
    Stand {
        world,
        router,
        hidden,
        open,
        ghost: RepoDid::new("did:plc:ghostfixture").unwrap(),
        work,
        head,
    }
}

type Answer = (StatusCode, Vec<(String, String)>, Bytes);

async fn send(router: &Router, request: Request<Body>) -> Answer {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let mut headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_string()))
        .collect();
    headers.sort();
    (
        status,
        headers,
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
}

fn ask(method: &str, uri: &str, auth: Option<&str>, body: Vec<u8>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(auth) = auth {
        builder = builder.header(header::AUTHORIZATION, auth);
    }
    builder.body(Body::from(body)).unwrap()
}

fn lfs_ask(method: &str, uri: &str, auth: Option<&str>, body: Vec<u8>) -> Request<Body> {
    let mut request = ask(method, uri, auth, body);
    if method == "POST" {
        request.headers_mut().insert(
            header::CONTENT_TYPE,
            "application/vnd.git-lfs+json".parse().unwrap(),
        );
    }
    request
}

async fn hidden_and_missing(
    stand: &Stand,
    (hidden, ghost): &(String, String),
    method: &str,
    route: &str,
    auth: Option<&str>,
) -> (Answer, Answer) {
    let private = send(
        &stand.router,
        ask(method, &format!("{hidden}{route}"), auth, vec![]),
    )
    .await;
    let missing = send(
        &stand.router,
        ask(method, &format!("{ghost}{route}"), auth, vec![]),
    )
    .await;
    (private, missing)
}

fn has_challenge(answer: &Answer) -> bool {
    answer.1.contains(&(
        "www-authenticate".to_string(),
        "Basic realm=\"knot\"".to_string(),
    ))
}

fn addresses(stand: &Stand) -> Vec<(String, String)> {
    vec![
        (format!("/{}", stand.hidden), format!("/{}", stand.ghost)),
        (
            format!("/{}/hidden", owner()),
            format!("/{}/ghost", owner()),
        ),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn anonymous_git_asks_for_a_login_the_same_way_for_private_and_missing_repos() {
    let stand = stand();
    for pair in addresses(&stand) {
        let hidden = &pair.0;
        for (method, route) in [
            ("GET", "/info/refs?service=git-upload-pack"),
            ("GET", "/info/refs?service=git-receive-pack"),
            ("POST", "/git-upload-pack"),
            ("POST", "/git-upload-archive"),
            ("POST", "/git-receive-pack"),
        ] {
            let (private, missing) = hidden_and_missing(&stand, &pair, method, route, None).await;
            assert_eq!(
                private.0,
                StatusCode::UNAUTHORIZED,
                "{method} {hidden}{route}"
            );
            assert!(has_challenge(&private), "{method} {hidden}{route}");
            assert_eq!(
                private, missing,
                "{method} {hidden}{route} vs a missing repo"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_in_stranger_gets_the_plain_not_found_a_missing_repo_gets() {
    let stand = stand();
    let auth = bearer(&stranger());
    for pair in addresses(&stand) {
        let hidden = &pair.0;
        for (method, route) in [
            ("GET", "/info/refs?service=git-upload-pack"),
            ("POST", "/git-upload-pack"),
            ("GET", "/info/refs?service=git-receive-pack"),
            ("POST", "/git-receive-pack"),
        ] {
            let (private, missing) =
                hidden_and_missing(&stand, &pair, method, route, Some(&auth)).await;
            assert_eq!(private.0, StatusCode::NOT_FOUND, "{method} {hidden}{route}");
            assert!(!has_challenge(&private));
            assert_eq!(
                private, missing,
                "{method} {hidden}{route} vs a missing repo"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn early_data_with_credentials_is_asked_to_retry_after_the_handshake() {
    let stand = stand();
    let uri = |did: &RepoDid| format!("/{did}/info/refs?service=git-upload-pack");
    let early = |auth: Option<&str>, did: &RepoDid| tag_early(ask("GET", &uri(did), auth, vec![]));
    let token = bearer(&owner());
    assert_eq!(
        send(&stand.router, early(Some(&token), &stand.hidden))
            .await
            .0,
        StatusCode::TOO_EARLY
    );
    assert_eq!(
        send(&stand.router, early(Some(&token), &stand.open))
            .await
            .0,
        StatusCode::TOO_EARLY
    );
    assert_eq!(
        send(&stand.router, early(None, &stand.open)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        send(&stand.router, early(None, &stand.hidden)).await,
        send(&stand.router, early(None, &stand.ghost)).await,
    );
    assert_eq!(
        send(&stand.router, early(None, &stand.hidden)).await.0,
        StatusCode::TOO_EARLY
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_reads_a_private_repo_with_one_credential_and_nobody_else_does() {
    let stand = stand();
    let addr = common::serve_pushes(&stand.world).await;
    let scratch = tempfile::tempdir().unwrap();
    let clone = |label: &str, url: &str, auth: Option<&str>| {
        let dest = scratch.path().join(label);
        let header = auth.map(|auth| format!("http.extraHeader=Authorization: {auth}"));
        let mut args = Vec::new();
        if let Some(header) = &header {
            args.extend(["-c", header.as_str()]);
        }
        args.extend(["clone", "-q", url, dest.to_str().unwrap()]);
        let output = std::process::Command::new("git")
            .args(&args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stderr).to_string(),
            dest,
        )
    };
    let stranger_token = bearer(&stranger());
    let other_method = bearer_for("com.atproto.repo.getRecord", &owner());
    for url in [
        format!("http://{addr}/{}", stand.hidden),
        format!("http://{addr}/{}/hidden", owner()),
    ] {
        for lxm in [FETCH, PUSH] {
            let token = bearer_for(lxm, &owner());
            let (ok, stderr, dest) = clone(&format!("{lxm}{}", url.len()), &url, Some(&token));
            assert!(
                ok,
                "a {lxm} token has to carry info/refs and upload-pack:\n{stderr}"
            );
            assert_eq!(std::fs::read(dest.join("README.md")).unwrap(), b"hidden");
        }
        assert!(!clone("anonymous", &url, None).0);
        assert!(!clone("stranger", &url, Some(&stranger_token)).0);
        assert!(!clone("other", &url, Some(&other_method)).0);
    }
    let (ok, stderr, _) = clone("open", &format!("http://{addr}/{}", stand.open), None);
    assert!(
        ok,
        "anonymous clone of a public repo is untouched:\n{stderr}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fetch_token_never_pushes() {
    let stand = stand();
    let fetch = bearer_for(FETCH, &owner());
    let hidden = format!("/{}", stand.hidden);
    for (method, route) in [
        ("GET", "/info/refs?service=git-receive-pack"),
        ("POST", "/git-receive-pack"),
    ] {
        let answer = send(
            &stand.router,
            ask(method, &format!("{hidden}{route}"), Some(&fetch), vec![]),
        )
        .await;
        assert_eq!(answer.0, StatusCode::UNAUTHORIZED, "{method} {route}");
    }
    let read = send(
        &stand.router,
        ask(
            "GET",
            &format!("{hidden}/info/refs?service=git-upload-pack"),
            Some(&fetch),
            vec![],
        ),
    )
    .await;
    assert_eq!(read.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_declared_syncer_fetches_a_private_repo_only_while_a_member_holds_a_lease() {
    let gitmirror = AccountDid::new("did:web:gitmirror.example").unwrap();
    let declared = declared(gitmirror.as_str(), &[FETCH]);
    let stand = stand_in(World::declaring(Syncers::new(vec![declared]).unwrap()));
    stand
        .world
        .state
        .index
        .ensure_collaborators(&stand.hidden)
        .unwrap();
    let refs = |did: &RepoDid| format!("/{did}/info/refs?service=git-upload-pack");
    let fetch = bearer_for(FETCH, &gitmirror);
    let get = |uri: String, auth: String| ask("GET", &uri, Some(&auth), vec![]);

    let private = send(&stand.router, get(refs(&stand.hidden), fetch.clone())).await;
    let missing = send(&stand.router, get(refs(&stand.ghost), fetch.clone())).await;
    assert_eq!(private.0, StatusCode::NOT_FOUND);
    assert_eq!(private, missing, "nobody holds a lease yet");
    assert_eq!(
        send(&stand.router, get(refs(&stand.open), fetch.clone()))
            .await
            .0,
        StatusCode::OK
    );

    let member = send(
        &stand.router,
        get(refs(&stand.hidden), bearer_for(FETCH, &owner())),
    )
    .await;
    assert_eq!(
        member.0,
        StatusCode::OK,
        "the owner's fetch renews their lease"
    );
    assert_eq!(
        send(&stand.router, get(refs(&stand.hidden), fetch.clone()))
            .await
            .0,
        StatusCode::OK
    );

    let push = send(
        &stand.router,
        get(
            format!("/{}/info/refs?service=git-receive-pack", stand.hidden),
            bearer_for(PUSH, &gitmirror),
        ),
    )
    .await;
    assert_eq!(push.0, StatusCode::UNAUTHORIZED, "a syncer never pushes");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cached_pack_is_never_served_to_someone_who_was_not_checked() {
    let stand = stand();
    let mut body = Vec::new();
    let want = format!("want {}\n", stand.head);
    body.extend(format!("{:04x}{want}", want.len() + 4).into_bytes());
    body.extend_from_slice(b"0000");
    body.extend_from_slice(b"0009done\n");
    let token = bearer(&owner());
    let post = |auth: Option<&str>| {
        ask(
            "POST",
            &format!("/{}/git-upload-pack", stand.hidden),
            auth,
            body.clone(),
        )
    };
    for _ in 0..2 {
        assert_eq!(
            send(&stand.router, post(Some(&token))).await.0,
            StatusCode::OK
        );
    }
    assert_eq!(
        send(&stand.router, post(None)).await.0,
        StatusCode::UNAUTHORIZED
    );
    let stranger_token = bearer(&stranger());
    assert_eq!(
        send(&stand.router, post(Some(&stranger_token))).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_pushes_to_a_private_repo_over_https() {
    let stand = stand();
    let addr = common::serve_pushes(&stand.world).await;
    commit_file(
        stand.work.path(),
        "NOTES.md",
        b"more",
        "second",
        "2026-06-01T12:31:00+02:00",
    );
    let (ok, output) = common::http_push(
        stand.work.path(),
        addr,
        &stand.hidden,
        &stranger(),
        &["main"],
    )
    .await;
    assert!(
        !ok,
        "a stranger can't push, and sees a missing repo:\n{output}"
    );
    let (ok, output) =
        common::http_push(stand.work.path(), addr, &stand.hidden, &owner(), &["main"]).await;
    assert!(ok, "the owner pushes to their own private repo:\n{output}");
}

fn seeded_object(stand: &Stand, repo: &RepoDid) -> LfsOid {
    let oid = LfsOid::from_digest(knot_types::Sha256Digest::hash(MEDIA));
    let store = &stand.world.lfs;
    store
        .put(
            Pool::Lfs,
            repo,
            &oid,
            ClaimedSize::new(MEDIA.len() as u64),
            &mut &MEDIA[..],
        )
        .unwrap();
    oid
}

fn batch(operation: &str, oid: &LfsOid) -> Vec<u8> {
    serde_json::json!({
        "operation": operation,
        "transfers": ["basic"],
        "objects": [{"oid": oid.as_str(), "size": MEDIA.len()}],
        "hash_algo": "sha256",
    })
    .to_string()
    .into_bytes()
}

#[tokio::test(flavor = "multi_thread")]
async fn lfs_downloads_follow_the_same_rules_as_git() {
    let stand = stand();
    let oid = seeded_object(&stand, &stand.hidden);
    let public_oid = seeded_object(&stand, &stand.open);
    assert_eq!(oid, public_oid);
    let member = bearer(&owner());
    let outsider = bearer(&stranger());
    for (hidden, ghost) in addresses(&stand) {
        for (method, route, body) in [
            (
                "POST",
                "/info/lfs/objects/batch".to_string(),
                batch("download", &oid),
            ),
            ("GET", format!("/info/lfs/objects/{oid}"), vec![]),
        ] {
            let go = |base: &str, auth: Option<&str>| {
                lfs_ask(method, &format!("{base}{route}"), auth, body.clone())
            };
            let anonymous = send(&stand.router, go(&hidden, None)).await;
            assert_eq!(anonymous.0, StatusCode::UNAUTHORIZED, "{hidden}{route}");
            assert!(has_challenge(&anonymous));
            assert_eq!(
                anonymous,
                send(&stand.router, go(&ghost, None)).await,
                "{hidden}{route}"
            );
            let stranger = send(&stand.router, go(&hidden, Some(&outsider))).await;
            assert_eq!(stranger.0, StatusCode::NOT_FOUND, "{hidden}{route}");
            assert_eq!(
                stranger,
                send(&stand.router, go(&ghost, Some(&outsider))).await
            );
            assert_eq!(
                send(&stand.router, go(&hidden, Some(&member))).await.0,
                StatusCode::OK
            );
        }
    }
    let open = send(
        &stand.router,
        ask(
            "GET",
            &format!("/{}/info/lfs/objects/{oid}", stand.open),
            None,
            vec![],
        ),
    )
    .await;
    assert_eq!(open.0, StatusCode::OK, "public objects stay anonymous");
}

#[tokio::test(flavor = "multi_thread")]
async fn lfs_uploads_authenticate_before_the_repo_is_looked_up() {
    let stand = stand();
    let oid = LfsOid::from_digest(knot_types::Sha256Digest::hash(MEDIA));
    let go = |did: &RepoDid, auth: Option<&str>| {
        lfs_ask(
            "POST",
            &format!("/{did}/info/lfs/objects/batch"),
            auth,
            batch("upload", &oid),
        )
    };
    let probe = send(&stand.router, go(&stand.hidden, None)).await;
    assert_eq!(probe.0, StatusCode::UNAUTHORIZED);
    assert_eq!(probe, send(&stand.router, go(&stand.ghost, None)).await);
    let outsider = bearer(&stranger());
    let hidden = send(&stand.router, go(&stand.hidden, Some(&outsider))).await;
    assert_eq!(hidden.0, StatusCode::NOT_FOUND);
    assert_eq!(
        hidden,
        send(&stand.router, go(&stand.ghost, Some(&outsider))).await
    );
    let member = bearer(&owner());
    assert_eq!(
        send(&stand.router, go(&stand.hidden, Some(&member)))
            .await
            .0,
        StatusCode::OK
    );
}
