mod common;

use axum::Router;
use axum::body::Body;
use http::{HeaderMap, Request, StatusCode, header};
use knot_types::{RepoDid, ServiceDid, Visibility};
use tower::ServiceExt;

use common::{bearer_headers, ghost, git_router, knot_service_did, nsid, owner};

const PUSH: &str = "org.tangled.git.receivePack";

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
