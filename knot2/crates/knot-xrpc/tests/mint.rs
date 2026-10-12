mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::StatusCode;

use knot_atproto::ServiceJwt;
use knot_types::service_auth::{PublicKey, parse_jwt, verify_signature};
use knot_types::{AccountDid, DidService, Nsid, RepoDid, RepoName, ServiceDid, UnixSeconds};

use common::{World, empty_repo, owner, post_as, post_authed};

fn mint_method() -> Nsid {
    Nsid::new_owned("org.tangled.repo.mintToken").expect("the mint method NSID parses")
}

fn stranger() -> AccountDid {
    AccountDid::new("did:plc:stranger").expect("the stranger DID parses")
}

fn collaborator() -> AccountDid {
    AccountDid::new("did:plc:limpet").expect("the collaborator DID parses")
}

fn foreign_repo() -> RepoDid {
    RepoDid::new("did:plc:not_hosted_anywhere").expect("the foreign repo DID parses")
}

fn spindle() -> DidService {
    DidService::new_owned("did:web:spindle.test").expect("the spindle fixture DID parses")
}

fn secret_method() -> Nsid {
    Nsid::new_owned("org.tangled.secret.addSecret").expect("the secret method NSID parses")
}

fn mint_body(repo: &RepoDid, exp: i64) -> serde_json::Value {
    serde_json::json!({
        "repo": repo,
        "aud": spindle(),
        "lxm": secret_method(),
        "exp": exp,
    })
}

fn mint_as(
    world: &World,
    repo: &RepoDid,
    actor: &AccountDid,
    exp: i64,
) -> (StatusCode, serde_json::Value) {
    let body = mint_body(repo, exp);
    futures::executor::block_on(post_as(
        world,
        &mint_method(),
        actor,
        &ServiceDid::new(repo.as_str()).unwrap(),
        body,
    ))
}

fn token_in(response: &serde_json::Value) -> ServiceJwt {
    ServiceJwt::new(
        response["token"]
            .as_str()
            .expect("The mint returns a token."),
    )
    .expect("This minted token has three JWT segments.")
}

fn claims_of(token: &ServiceJwt) -> serde_json::Value {
    let payload = token
        .as_str()
        .split('.')
        .nth(1)
        .expect("This token has a payload segment.");
    serde_json::from_slice(
        &URL_SAFE_NO_PAD
            .decode(payload)
            .expect("This payload is base64url."),
    )
    .expect("This payload is JSON.")
}

#[tokio::test]
async fn owner_mint_should_be_signed_by_knot_key_for_repo() {
    let world = World::new();
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());

    let (status, response) = mint_as(&world, &repo, &owner(), 1_030);
    assert_eq!(status, StatusCode::OK, "{response}");
    let token = token_in(&response);

    let parsed = parse_jwt(token.as_str()).expect("This minted token parsez as a JWT.");
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let key = PublicKey::from_k256_bytes(knot_runtime::Signer::public_key(&signer).as_bytes())
        .expect("The knot key converts to a verifying key.");
    verify_signature(&parsed, &key).expect("This repo token verifies under the knot's key.");

    let claims = claims_of(&token);
    assert_eq!(claims["iss"], repo.as_str());
    assert_eq!(claims["aud"], spindle().as_str());
    assert_eq!(claims["lxm"], secret_method().as_str());
    assert_eq!(claims["iat"], 1_000);
    assert_eq!(claims["exp"], 1_030);
    assert_eq!(claims["act"]["sub"], owner().as_str());
    assert!(!claims["jti"].as_str().unwrap().is_empty());

    let (_, second) = mint_as(&world, &repo, &owner(), 1_030);
    assert_ne!(
        claims_of(&token_in(&second))["jti"],
        claims["jti"],
        "Every mint gets its own JTI."
    );
}

#[tokio::test]
async fn stranger_mint_ought_to_return_403_mentioning_roster() {
    let world = World::new();
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());

    let (status, response) = mint_as(&world, &repo, &stranger(), 1_030);
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    let message = response["message"]
        .as_str()
        .expect("This 403 has a message.");
    assert!(message.contains("roster"), "{message}");
    assert!(message.contains("collaborator"), "{message}");
}

#[tokio::test]
async fn freshly_revoked_collaborator_must_not_be_able_to_mint() {
    let world = World::new();
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());
    let collaborator = collaborator();
    world.add_collaborator(&repo, &collaborator, &owner(), UnixSeconds::new(1_000));

    let (admitted, _) = mint_as(&world, &repo, &collaborator, 1_030);
    assert_eq!(admitted, StatusCode::OK);

    world.remove_collaborator(&repo, &collaborator, UnixSeconds::new(1_001));
    let (status, response) = mint_as(&world, &repo, &collaborator, 1_030);
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    assert!(
        response["message"]
            .as_str()
            .expect("This 403 has a message.")
            .contains("roster"),
        "{response}"
    );
}

#[tokio::test]
async fn out_of_bounds_exp_should_be_refused() {
    let world = World::new();
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());

    for (exp, want) in [(999, "future"), (1_100, "60")] {
        let (status, response) = mint_as(&world, &repo, &owner(), exp);
        assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
        let message = response["message"].as_str().unwrap_or_default();
        assert!(message.contains(want), "exp {exp}: {message}");
    }
}

#[tokio::test]
async fn mint_without_lxm_ought_to_be_refused() {
    let world = World::new();
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());

    let body = serde_json::json!({
        "repo": repo,
        "aud": spindle(),
        "exp": 1_030,
    });

    let (status, response) = futures::executor::block_on(post_as(
        &world,
        &mint_method(),
        &owner(),
        &ServiceDid::new(repo.as_str()).unwrap(),
        body,
    ));
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
}

#[tokio::test]
async fn calling_session_should_be_addressed_to_repo() {
    let world = World::new();
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());

    let body = mint_body(&repo, 1_030);
    let (status, response) =
        futures::executor::block_on(post_authed(&world, &mint_method(), &owner(), body));
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{response}");
}

#[tokio::test]
async fn mint_for_unhosted_repo_should_return_404() {
    let world = World::new();
    let _ = empty_repo(&world, &RepoName::new("kelp").unwrap());

    let body = serde_json::json!({
        "repo": foreign_repo(),
        "aud": spindle(),
        "lxm": secret_method(),
        "exp": 1_030,
    });
    let (status, response) = futures::executor::block_on(post_as(
        &world,
        &mint_method(),
        &owner(),
        &ServiceDid::new(foreign_repo().as_str()).unwrap(),
        body,
    ));
    assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
}
