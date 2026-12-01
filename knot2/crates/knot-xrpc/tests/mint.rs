mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::StatusCode;

use knot_atproto::ServiceJwt;
use knot_types::service_auth::{PublicKey, parse_jwt, verify_signature};
use knot_types::{
    AccountDid, DidService, Indexers, Nsid, RepoDid, RepoName, ServiceDid, UnixSeconds, Visibility,
};

use common::{
    World, asked_as_missing, bobbin, declared, empty_repo, name_spindle, owner, post_as,
    post_authed, world_declaring,
};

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

fn syncer() -> DidService {
    DidService::new_owned(bobbin().as_str()).unwrap()
}

fn mint_body(repo: &RepoDid, exp: i64) -> serde_json::Value {
    serde_json::json!({
        "repo": repo,
        "aud": syncer(),
        "lxm": UPLOAD_PACK,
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
    let world = world_declaring(&[UPLOAD_PACK]);
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());
    world.list_default_indexers(&repo);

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
    assert_eq!(claims["aud"], syncer().as_str());
    assert_eq!(claims["lxm"], UPLOAD_PACK);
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
    let world = world_declaring(&[UPLOAD_PACK]);
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());
    let collaborator = collaborator();
    world.add_collaborator(&repo, &collaborator, &owner(), UnixSeconds::new(1_000));
    world.list_default_indexers(&repo);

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
async fn an_exp_already_past_is_refused() {
    let world = world_declaring(&[UPLOAD_PACK]);
    let (repo, _bare, _work) = empty_repo(&world, &RepoName::new("kelp").unwrap());
    world.list_default_indexers(&repo);

    let (status, response) = mint_as(&world, &repo, &owner(), 999);
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    let message = response["message"].as_str().unwrap_or_default();
    assert!(message.contains("future"), "{message}");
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
        "aud": syncer(),
        "lxm": UPLOAD_PACK,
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

const SPINDLE_READS: [&str; 5] = [
    "org.tangled.ci.getPipeline",
    "org.tangled.ci.getWorkflowDefinition",
    "org.tangled.ci.listWorkflowDefinitions",
    "org.tangled.ci.queryPipelines",
    "org.tangled.ci.subscribePipelineLogs",
];
const SPINDLE_PUSH_METHODS: [&str; 13] = [
    "org.tangled.ci.approvePipeline",
    "org.tangled.ci.cancelPipeline",
    "org.tangled.ci.retryPipeline",
    "org.tangled.event.notifyEvent",
    "org.tangled.secret.addSecret",
    "org.tangled.secret.listSecrets",
    "org.tangled.secret.removeSecret",
    "org.tangled.webhook.createWebhook",
    "org.tangled.webhook.deleteWebhook",
    "org.tangled.webhook.listWebhookDeliveries",
    "org.tangled.webhook.listWebhooks",
    "org.tangled.webhook.retryWebhookDelivery",
    "org.tangled.webhook.updateWebhook",
];
const UPLOAD_PACK: &str = "org.tangled.git.uploadPack";
const GET_PIPELINE: &str = "org.tangled.ci.getPipeline";
const DESCRIBE_REPO: &str = "com.atproto.repo.describeRepo";
const CI_READER: &str = "did:web:ci-reader.test";

fn spindle_account() -> AccountDid {
    AccountDid::new(spindle().as_str()).expect("the spindle fixture is an account DID")
}

fn mint_for(
    world: &World,
    repo: &RepoDid,
    actor: &AccountDid,
    aud: &DidService,
    lxm: &str,
) -> (StatusCode, serde_json::Value) {
    mint_for_exp(world, repo, actor, aud, lxm, 1_030)
}

fn mint_for_exp(
    world: &World,
    repo: &RepoDid,
    actor: &AccountDid,
    aud: &DidService,
    lxm: &str,
    exp: i64,
) -> (StatusCode, serde_json::Value) {
    let body = serde_json::json!({ "repo": repo, "aud": aud, "lxm": lxm, "exp": exp });
    futures::executor::block_on(post_as(
        world,
        &mint_method(),
        actor,
        &ServiceDid::new(repo.as_str()).unwrap(),
        body,
    ))
}

fn read_repo(world: &World, name: &str, visibility: Visibility) -> RepoDid {
    let repo = world.fixture_repo(name, visibility);
    name_spindle(world, &repo, Some(&spindle_account()));
    repo
}

fn lease_bobbin(world: &World, repo: &RepoDid) {
    let indexer = ServiceDid::from(bobbin());
    world
        .state
        .index
        .refresh_lease(repo, &indexer, world.state.now());
}

#[tokio::test]
async fn an_account_that_cant_push_mints_every_spindle_read_for_a_public_repo() {
    let world = World::new();
    let repo = read_repo(&world, "open", Visibility::Public);

    for lxm in SPINDLE_READS {
        let (status, response) = mint_for(&world, &repo, &stranger(), &spindle(), lxm);
        assert_eq!(status, StatusCode::OK, "{lxm}: {response}");
        let claims = claims_of(&token_in(&response));
        assert_eq!(claims["lxm"], lxm);
        assert_eq!(claims["aud"], spindle().as_str());
        assert_eq!(claims["act"]["sub"], stranger().as_str());
    }
}

#[tokio::test]
async fn an_exp_past_the_knots_ceiling_is_signed_at_the_ceiling() {
    let world = World::new();
    let repo = read_repo(&world, "hidden", Visibility::Private);
    let actor = collaborator();
    world.add_collaborator(&repo, &actor, &owner(), UnixSeconds::new(1_000));

    let browser_now = 1_006;
    let (status, response) = mint_for_exp(
        &world,
        &repo,
        &actor,
        &spindle(),
        GET_PIPELINE,
        browser_now + 55,
    );
    assert_eq!(status, StatusCode::OK, "{response}");
    let token = token_in(&response);
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    let key = PublicKey::from_k256_bytes(knot_runtime::Signer::public_key(&signer).as_bytes())
        .expect("The knot key converts to a verifying key.");
    verify_signature(&parse_jwt(token.as_str()).unwrap(), &key)
        .expect("This repo token verifies under the knot's key.");
    let claims = claims_of(&token);
    assert_eq!(claims["iat"], 1_000);
    assert_eq!(claims["exp"], 1_060);
}

#[tokio::test]
async fn a_stranger_minting_a_spindle_read_for_a_private_repo_gets_the_missing_answer() {
    let world = World::new();
    let hidden = read_repo(&world, "hidden", Visibility::Private);

    let answer = asked_as_missing(
        &hidden,
        async |repo| mint_for(&world, repo, &stranger(), &spindle(), GET_PIPELINE),
        "a stranger's read mint",
    )
    .await;
    assert_eq!(answer.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_listed_indexer_mints_a_spindle_read_only_while_it_holds_a_lease() {
    let world = World::declaring(
        Indexers::new(vec![
            declared(bobbin().as_str(), &[DESCRIBE_REPO]),
            declared(CI_READER, &[GET_PIPELINE]),
        ])
        .unwrap(),
    );
    let hidden = read_repo(&world, "hidden", Visibility::Private);
    world.list_default_indexers(&hidden);
    let ci_reader = AccountDid::new(CI_READER).unwrap();

    let before = asked_as_missing(
        &hidden,
        async |repo| mint_for(&world, repo, &ci_reader, &spindle(), GET_PIPELINE),
        "an indexer with no lease",
    )
    .await;
    assert_eq!(before.0, StatusCode::NOT_FOUND);

    let now = world.state.now();
    world
        .state
        .index
        .refresh_lease(&hidden, &ServiceDid::from(&ci_reader), now);
    let (status, response) = mint_for(&world, &hidden, &ci_reader, &spindle(), GET_PIPELINE);
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(
        claims_of(&token_in(&response))["act"]["sub"],
        ci_reader.as_str()
    );
}

#[tokio::test]
async fn a_leased_indexer_mints_no_spindle_read_its_methods_dont_name() {
    let world = world_declaring(&[DESCRIBE_REPO]);
    let hidden = read_repo(&world, "hidden", Visibility::Private);
    world.list_default_indexers(&hidden);
    lease_bobbin(&world, &hidden);

    let (status, response) = mint_for(&world, &hidden, &bobbin(), &spindle(), GET_PIPELINE);
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{response}");
}

#[tokio::test]
async fn an_indexer_the_repo_doesnt_list_gets_no_lease_through_a_mint() {
    let world = world_declaring(&[DESCRIBE_REPO]);
    let hidden = read_repo(&world, "hidden", Visibility::Private);
    lease_bobbin(&world, &hidden);

    let answer = asked_as_missing(
        &hidden,
        async |repo| mint_for(&world, repo, &bobbin(), &spindle(), GET_PIPELINE),
        "an indexer off the list",
    )
    .await;
    assert_eq!(answer.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_read_token_only_goes_to_the_spindle_the_repo_names() {
    let world = World::new();
    let named = read_repo(&world, "named", Visibility::Public);
    let unnamed = world.fixture_repo("unnamed", Visibility::Public);
    let other = DidService::new_owned("did:web:other.test").unwrap();

    let (status, response) = mint_for(&world, &named, &owner(), &other, GET_PIPELINE);
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    let (status, response) = mint_for(&world, &unnamed, &owner(), &spindle(), GET_PIPELINE);
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
}

#[tokio::test]
async fn a_pusher_can_only_renew_ci_write_tokens_at_the_current_spindle() {
    for lxm in SPINDLE_PUSH_METHODS {
        let world = World::new();
        let repo = read_repo(&world, "hidden", Visibility::Private);
        let pusher = collaborator();
        world.add_collaborator(&repo, &pusher, &owner(), UnixSeconds::new(1_000));
        let old = spindle();
        let new = AccountDid::new("did:web:new-spindle.test").unwrap();
        let (status, _) = mint_for(&world, &repo, &pusher, &old, lxm);
        assert_eq!(status, StatusCode::OK, "{lxm} at the original spindle");

        name_spindle(&world, &repo, Some(&new));
        let new = DidService::new_owned(new.as_str()).unwrap();
        let (status, _) = mint_for(&world, &repo, &pusher, &old, lxm);
        assert_eq!(status, StatusCode::FORBIDDEN, "{lxm} at the old spindle");
        let (status, _) = mint_for(&world, &repo, &pusher, &new, lxm);
        assert_eq!(status, StatusCode::OK, "{lxm} at the current spindle");
        let answer = asked_as_missing(
            &repo,
            async |repo| mint_for(&world, repo, &stranger(), &old, lxm),
            lxm,
        )
        .await;
        assert_eq!(answer.0, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn a_pusher_can_only_mint_tokens_for_audiences_the_repo_names() {
    let world = world_declaring(&[DESCRIBE_REPO]);
    let repo = read_repo(&world, "hidden", Visibility::Private);
    let pusher = collaborator();
    world.add_collaborator(&repo, &pusher, &owner(), UnixSeconds::new(1_000));
    let syncer = syncer();
    let unrelated = DidService::new_owned("did:web:other.test").unwrap();

    let (status, _) = mint_for(&world, &repo, &pusher, &syncer, UPLOAD_PACK);
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "the knot's default is not a repo allow entry"
    );

    world.list_default_indexers(&repo);
    for (aud, lxm, expected) in [
        (&syncer, UPLOAD_PACK, StatusCode::OK),
        (&spindle(), GET_PIPELINE, StatusCode::OK),
        (&unrelated, UPLOAD_PACK, StatusCode::FORBIDDEN),
        (&spindle(), UPLOAD_PACK, StatusCode::FORBIDDEN),
        (&syncer, GET_PIPELINE, StatusCode::FORBIDDEN),
        (&syncer, SPINDLE_PUSH_METHODS[0], StatusCode::FORBIDDEN),
    ] {
        let (status, response) = mint_for(&world, &repo, &pusher, aud, lxm);
        assert_eq!(status, expected, "{aud} on {lxm}: {}", response["message"]);
    }
}

#[tokio::test]
async fn a_pusher_cannot_mint_while_the_indexer_list_is_unavailable() {
    let world = world_declaring(&[DESCRIBE_REPO]);
    let repo = world.fixture_repo("open", Visibility::Public);
    world.list_default_indexers(&repo);
    let syncer = syncer();
    let path = world.layout.repo_path(&repo).unwrap();
    std::fs::remove_file(path.join("HEAD")).unwrap();
    world.state.index.refresh_indexers(&repo).unwrap_err();

    let (status, response) = mint_for(&world, &repo, &owner(), &syncer, UPLOAD_PACK);
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{response}");
    assert_eq!(response["error"], "ProjectionWarming", "{response}");
}

#[tokio::test]
async fn every_other_method_stays_push_gated_for_a_reader() {
    let world = world_declaring(&[DESCRIBE_REPO]);
    let open = read_repo(&world, "open", Visibility::Public);
    let hidden = read_repo(&world, "hidden", Visibility::Private);
    world.list_default_indexers(&hidden);
    lease_bobbin(&world, &hidden);

    for lxm in [
        "org.tangled.secret.addSecret",
        "org.tangled.secret.listSecrets",
        "org.tangled.ci.cancelPipeline",
        "org.tangled.git.getTree",
    ] {
        let (status, response) = mint_for(&world, &open, &stranger(), &spindle(), lxm);
        assert_eq!(status, StatusCode::FORBIDDEN, "{lxm}: {response}");
        let (status, response) = mint_for(&world, &hidden, &bobbin(), &spindle(), lxm);
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{lxm}: {response}");
    }
}
