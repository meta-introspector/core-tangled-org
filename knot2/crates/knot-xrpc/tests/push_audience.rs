mod common;

use axum::Router;
use axum::body::Body;
use http::{HeaderMap, Request, StatusCode, header};
use knot_types::{RefName, RepoDid, ServiceDid, Visibility};
use tower::ServiceExt;

use common::{bearer_headers, committed_repo, ghost, git_router, knot_service_did, nsid, owner};

const PUSH: &str = "org.tangled.git.receivePack";
const ZERO_OID: &str = "0000000000000000000000000000000000000000";
const EMPTY_PACK: &str = "5041434b0000000200000000029d08823bd8a8eab510ad6ac75c823cfd3ed31e";

fn push_token(audience: &ServiceDid) -> HeaderMap {
    bearer_headers(&nsid(PUSH), &owner(), audience)
}

fn addressed_to(repo: &RepoDid) -> HeaderMap {
    push_token(&ServiceDid::new(repo.as_str()).unwrap())
}

async fn status_of(
    router: &Router,
    request: http::request::Builder,
    headers: HeaderMap,
    body: Body,
) -> StatusCode {
    let mut request = request.body(body).unwrap();
    request.headers_mut().extend(headers);
    router.clone().oneshot(request).await.unwrap().status()
}

async fn advert(router: &Router, prefix: &str, headers: HeaderMap) -> StatusCode {
    let get = Request::get(format!("/{prefix}/info/refs?service=git-receive-pack"));
    status_of(router, get, headers, Body::empty()).await
}

async fn receive(router: &Router, prefix: &str, headers: HeaderMap) -> StatusCode {
    let post = Request::post(format!("/{prefix}/git-receive-pack")).header(
        header::CONTENT_TYPE,
        "application/x-git-receive-pack-request",
    );
    status_of(router, post, headers, Body::empty()).await
}

fn create_ref(head: &str, name: &str) -> Vec<u8> {
    let line = format!("{ZERO_OID} {head} {name}\0report-status\n");
    let pack = (0..EMPTY_PACK.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&EMPTY_PACK[at..at + 2], 16).unwrap());
    [
        format!("{:04x}{line}", line.len() + 4).into_bytes(),
        b"0000".to_vec(),
    ]
    .concat()
    .into_iter()
    .chain(pack)
    .collect()
}

async fn upload_batch(router: &Router, prefix: &str, headers: HeaderMap) -> StatusCode {
    let body = serde_json::json!({
        "operation": "upload",
        "transfers": ["basic"],
        "objects": [{ "oid": "a".repeat(64), "size": 3 }],
        "hash_algo": "sha256",
    });
    let post = Request::post(format!("/{prefix}/info/lfs/objects/batch"))
        .header(header::CONTENT_TYPE, "application/vnd.git-lfs+json");
    status_of(router, post, headers, Body::from(body.to_string())).await
}

#[tokio::test]
async fn a_push_token_addressed_to_the_repo_lands_a_ref_update() {
    let world = common::World::new();
    let (hidden, _work, head) = committed_repo(&world, "hidden", Visibility::Private);
    let router = git_router(&world);
    let name = "refs/heads/from-repo-token";
    let post = Request::post(format!("/{hidden}/git-receive-pack")).header(
        header::CONTENT_TYPE,
        "application/x-git-receive-pack-request",
    );

    assert_eq!(
        status_of(
            &router,
            post,
            addressed_to(&hidden),
            Body::from(create_ref(&head, name)),
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        world
            .layout
            .open(&hidden)
            .unwrap()
            .find_ref(&RefName::new(name).unwrap())
            .unwrap()
            .map(|oid| oid.to_string()),
        Some(head)
    );
}

#[tokio::test]
async fn a_push_token_addressed_to_the_repo_pushes_only_by_its_did() {
    let world = common::World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let other = world.fixture_repo("other", Visibility::Private);
    let router = git_router(&world);
    let by_path = format!("{}/hidden", owner());

    for (what, answer) in [
        (
            "advert",
            advert(&router, hidden.as_str(), addressed_to(&hidden)).await,
        ),
        (
            "lfs upload",
            upload_batch(&router, hidden.as_str(), addressed_to(&hidden)).await,
        ),
    ] {
        assert_eq!(
            answer,
            StatusCode::OK,
            "{what} by did with a token addressed to it"
        );
    }
    for (what, answer) in [
        (
            "advert by path",
            advert(&router, &by_path, addressed_to(&hidden)).await,
        ),
        (
            "lfs upload by path",
            upload_batch(&router, &by_path, addressed_to(&hidden)).await,
        ),
        (
            "advert to another repo",
            advert(&router, other.as_str(), addressed_to(&hidden)).await,
        ),
        (
            "lfs upload to another repo",
            upload_batch(&router, other.as_str(), addressed_to(&hidden)).await,
        ),
    ] {
        assert_eq!(answer, StatusCode::UNAUTHORIZED, "{what}");
    }
    assert_eq!(
        advert(&router, &by_path, addressed_to(&ghost())).await,
        StatusCode::UNAUTHORIZED,
        "by path, a token addressed to the repo answers like one addressed to any other"
    );
    for prefix in [hidden.as_str(), by_path.as_str()] {
        assert_eq!(
            advert(&router, prefix, push_token(&knot_service_did())).await,
            StatusCode::OK,
            "a knot push token still pushes at {prefix}"
        );
    }
}

// the docs say a did url takes no .git suffix, so <did>.git names a repo that
// isn't there, and the advert, the push and lfs all have to agree on that
#[tokio::test]
async fn a_did_url_with_a_git_suffix_is_a_missing_repo_on_every_git_route() {
    let world = common::World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let router = git_router(&world);
    let suffixed = format!("{hidden}.git");
    let missing = ghost();

    for (token, label) in [
        (push_token(&knot_service_did()), "a knot token"),
        (addressed_to(&hidden), "a token addressed to the repo"),
    ] {
        let answers = |prefix: String| {
            let router = &router;
            let token = token.clone();
            async move {
                [
                    advert(router, &prefix, token.clone()).await,
                    receive(router, &prefix, token.clone()).await,
                    upload_batch(router, &prefix, token).await,
                ]
            }
        };
        assert_eq!(
            answers(suffixed.clone()).await,
            answers(missing.to_string()).await,
            "advert, push and lfs batch with {label}"
        );
    }
}
