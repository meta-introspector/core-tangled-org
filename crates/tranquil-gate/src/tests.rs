use super::*;
use axum::{body::Body, http::Request};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use k256::ecdsa::{Signature, signature::Signer};
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, header, method, path},
};

const ACTOR: &str = "did:plc:abcdefghijklmnopqrstuvwx";
const GATE: &str = "did:web:gate.example";
const CREATE: &str = "farm.tranquil.delegation.createAccount";
const LIST: &str = "farm.tranquil.delegation.listControlledAccounts";
const RESOLVE: &str = "sh.tangled.identity.resolveCommitters";

async fn setup() -> (App, MockServer) {
    let server = MockServer::start().await;
    let http = reqwest::Client::new();
    let directory = Arc::new(
        JacquardResolver::new(ReqwestHttp::new(http.clone()), Default::default()).with_plc_source(
            PlcSource::PlcDirectory {
                base: Uri::parse(format!("{}/", server.uri()).as_str())
                    .unwrap()
                    .to_owned(),
            },
        ),
    );
    let signing_key = SigningKey::from_slice(&[1; 32]).unwrap();
    let gate = gate::Gate::builder(
        http.clone(),
        GATE,
        signing_key.clone(),
        server.uri(),
        "did:web:deliberi.example",
    )
    .build();
    let app = App {
        config: Arc::new(RuntimeConfig {
            did: GATE.into(),
            tranquil_url: server.uri(),
            signing_key,
        }),
        http,
        auth: ServiceAuthConfig::new(Did::new_owned(GATE).unwrap(), directory),
        gate: Arc::new(gate),
        creation: Arc::new(Mutex::new(())),
    };
    let mut key = vec![0xe7, 1];
    key.extend_from_slice(
        app.config
            .signing_key
            .verifying_key()
            .to_encoded_point(true)
            .as_bytes(),
    );
    Mock::given(method("GET")).and(path(format!("/{ACTOR}"))).respond_with(ResponseTemplate::new(200).set_body_json(json!({
        "id": ACTOR, "verificationMethod": [{"id": format!("{ACTOR}#atproto"), "type":"Multikey", "controller": ACTOR,
            "publicKeyMultibase": format!("z{}", bs58::encode(key).into_string())}]
    }))).mount(&server).await;
    (app, server)
}

fn token(app: &App, aud: &str, lxm: &str, exp: u64, key: Option<&SigningKey>) -> String {
    let payload = json!({"iss": ACTOR, "aud": aud, "lxm": lxm, "iat": now(), "exp": exp, "jti": format!("test-{lxm}")});
    let input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#),
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap())
    );
    let signature: Signature = key
        .unwrap_or(&app.config.signing_key)
        .sign(input.as_bytes());
    format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
}

async fn request(app: App, token: Option<&str>) -> Response {
    let list = token_for_list(&app);
    request_with_list(app, token, &list).await
}

async fn request_with_list(app: App, token: Option<&str>, list: &str) -> Response {
    let mut request = Request::post("/xrpc/sh.tangled.delegation.createAccount")
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    router(app)
        .oneshot(
            request
                .body(Body::from(
                    json!({"handle":"org.example", "listServiceAuth":list}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn email(server: &MockServer, values: Vec<&str>) {
    Mock::given(method("POST"))
        .and(path(format!("/xrpc/{RESOLVE}")))
        .and(body_json(json!({"actor": ACTOR})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"committers": values})))
        .mount(server)
        .await;
}

fn token_for_list(app: &App) -> String {
    token(app, GATE, LIST, now() + 60, None)
}

#[tokio::test]
async fn rejects_missing_wrong_audience_expired_wrong_method_and_bad_signature() {
    let (app, server) = setup().await;
    let bad_key = SigningKey::from_slice(&[2; 32]).unwrap();
    let tokens = [
        None,
        Some(token(
            &app,
            "did:web:other.example",
            CREATE,
            now() + 60,
            None,
        )),
        Some(token(&app, GATE, CREATE, now() - 1, None)),
        Some(token(&app, GATE, RESOLVE, now() + 60, None)),
        Some(token(&app, GATE, CREATE, now() + 60, Some(&bad_key))),
    ];
    for token in tokens {
        assert!(
            request(app.clone(), token.as_deref())
                .await
                .status()
                .is_client_error()
        );
    }
    assert!(
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .all(|r| r.method == "GET")
    );
}

#[tokio::test]
async fn requires_an_email_not_the_did_fallback_and_rejects_replay() {
    let (app, server) = setup().await;
    email(&server, vec![ACTOR]).await;
    let jwt = token(&app, GATE, CREATE, now() + 60, None);
    let response = request(app.clone(), Some(&jwt)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    assert!(
        std::str::from_utf8(&body)
            .unwrap()
            .contains("VerifiedEmailRequired")
    );
    assert!(request(app, Some(&jwt)).await.status().is_client_error());
    assert_eq!(
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method == "POST")
            .count(),
        1
    );
}

#[tokio::test]
async fn quota_counts_accounts_from_pds() {
    let (app, server) = setup().await;
    email(&server, vec![ACTOR, "person@example.com"]).await;
    Mock::given(method("GET")).and(path("/xrpc/_delegation.listControlledAccounts")).and(header("authorization", format!("Bearer {}", token_for_list(&app))))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"controllerDid": ACTOR, "accounts": [{"did":"did:plc:first"},{"did":"did:plc:second"}]}))).mount(&server).await;
    let error = app
        .create(
            ACTOR,
            "create-token",
            CreateInput {
                handle: "org.example".into(),
                list_service_auth: token_for_list(&app),
            },
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.1, "DelegateLimitReached");
}

#[tokio::test]
async fn upstream_client_errors_pass_through_and_server_errors_fail_closed() {
    let (app, server) = setup().await;
    assert_eq!(
        app.create(
            ACTOR,
            "create-token",
            CreateInput {
                handle: "org.example".into(),
                list_service_auth: token_for_list(&app),
            }
        )
        .await
        .err()
        .unwrap()
        .0,
        StatusCode::NOT_FOUND
    );
    email(&server, vec!["person@example.com"]).await;
    Mock::given(path("/xrpc/_delegation.listControlledAccounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"accounts": []})))
        .mount(&server)
        .await;
    assert_eq!(
        app.create(
            ACTOR,
            "create-token",
            CreateInput {
                handle: "org.example".into(),
                list_service_auth: token_for_list(&app),
            }
        )
        .await
        .err()
        .unwrap()
        .0,
        StatusCode::NOT_FOUND
    );
    Mock::given(path("/xrpc/_delegation.createDelegatedAccount"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    assert_eq!(
        app.create(
            ACTOR,
            "create-token",
            CreateInput {
                handle: "org.example".into(),
                list_service_auth: token_for_list(&app),
            }
        )
        .await
        .err()
        .unwrap()
        .0,
        StatusCode::BAD_GATEWAY
    );
}

#[tokio::test]
async fn concurrent_requests_create_at_most_two_with_the_requester_as_owner() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (app, server) = setup().await;
    email(&server, vec!["person@example.com"]).await;
    let count = Arc::new(AtomicUsize::new(0));
    let read_count = count.clone();
    Mock::given(method("GET")).and(path("/xrpc/_delegation.listControlledAccounts"))
        .respond_with(move |_: &wiremock::Request| ResponseTemplate::new(200).set_body_json(json!({"controllerDid":ACTOR,
            "accounts": (0..read_count.load(Ordering::SeqCst)).map(|i| json!({"did":format!("did:plc:{i}")})).collect::<Vec<_>>() }))).mount(&server).await;
    let write_count = count.clone();
    Mock::given(method("POST")).and(path("/xrpc/_delegation.createDelegatedAccount"))
        .and(header("authorization", "Bearer create-token"))
        .and(body_json(json!({"handle":"org.example", "controllerScopes":OWNER})))
        .respond_with(move |_: &wiremock::Request| {
            let i = write_count.fetch_add(1, Ordering::SeqCst);
            ResponseTemplate::new(200).set_delay(Duration::from_millis(20))
                .set_body_json(json!({"did": format!("did:plc:{i}"), "handle":"org.example", "controllerDid":ACTOR}))
        }).mount(&server).await;
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let app = app.clone();
        tasks.push(tokio::spawn(async move {
            app.create(
                ACTOR,
                "create-token",
                CreateInput {
                    handle: "org.example".into(),
                    list_service_auth: token_for_list(&app),
                },
            )
            .await
        }));
    }
    let mut successes = 0;
    for task in tasks {
        if task.await.unwrap().is_ok() {
            successes += 1;
        }
    }
    assert_eq!(successes, 2);
    assert_eq!(count.load(Ordering::SeqCst), 2);
    let requests = server.received_requests().await.unwrap();
    let resolver = requests
        .iter()
        .find(|r| r.url.path() == format!("/xrpc/{RESOLVE}"))
        .unwrap();
    let raw = resolver
        .headers
        .get("authorization")
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("Bearer ")
        .unwrap();
    let parsed = jacquard_common::service_auth::parse_jwt(raw).unwrap();
    let key = jacquard_common::service_auth::PublicKey::from_k256_bytes(
        app.config
            .signing_key
            .verifying_key()
            .to_encoded_point(true)
            .as_bytes(),
    )
    .unwrap();
    jacquard_common::service_auth::verify_signature(&parsed, &key).unwrap();
    assert_eq!(parsed.claims().iss.as_str(), GATE);
    assert_eq!(parsed.claims().lxm.as_ref().unwrap().as_str(), RESOLVE);
}

#[tokio::test]
async fn rejects_missing_nonce() {
    let (app, _) = setup().await;
    let claims: ServiceAuthClaims = serde_json::from_value(json!({
        "iss": ACTOR, "aud": GATE, "iat": now(), "exp": now() + 60, "lxm": CREATE, "jti": null
    }))
    .unwrap();
    assert!(app.verify_claims(&claims).await.is_err());
}

#[tokio::test]
async fn forwards_both_tokens_without_controller_overrides() {
    let (app, server) = setup().await;
    let create = token(&app, GATE, CREATE, now() + 60, None);
    let list = token_for_list(&app);
    email(&server, vec!["person@example.com"]).await;
    Mock::given(method("GET"))
        .and(path("/xrpc/_delegation.listControlledAccounts"))
        .and(header("authorization", format!("Bearer {list}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"accounts":[]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/xrpc/_delegation.createDelegatedAccount"))
        .and(header("authorization", format!("Bearer {create}")))
        .and(body_json(
            json!({"handle":"org.example", "controllerScopes":OWNER}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"did":"did:plc:org", "handle":"org.example"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let response = request_with_list(app, Some(&create), &list).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let account: Account = serde_json::from_slice(&body).unwrap();
    assert_eq!(account.controller_did, ACTOR);
    assert!(
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .all(|r| r.url.query().is_none() && !r.url.path().contains("createSession"))
    );
}

#[tokio::test]
async fn passes_invalid_list_authorization_through_to_tranquil() {
    // The gate no longer validates listServiceAuth itself; Tranquil rejects it
    // and the gate relays Tranquil's status instead of masking it as a 502.
    let (app, server) = setup().await;
    email(&server, vec!["person@example.com"]).await;
    Mock::given(method("GET"))
        .and(path("/xrpc/_delegation.listControlledAccounts"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"error": "AuthMissing"})))
        .mount(&server)
        .await;
    let create = token(&app, GATE, CREATE, now() + 60, None);
    let response = request_with_list(app, Some(&create), "not-a-real-token").await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn rejects_another_controllers_valid_list_token_before_creation() {
    let (app, server) = setup().await;
    email(&server, vec!["person@example.com"]).await;
    let other = "did:plc:zyxwvutsrqponmlkjihgfedc";
    let payload = json!({"iss": other, "aud": GATE, "lxm": LIST,
        "iat": now(), "exp": now() + 60, "jti": "other-controller"});
    let input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256K","typ":"JWT"}"#),
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).unwrap())
    );
    let signature: Signature = SigningKey::from_slice(&[2; 32])
        .unwrap()
        .sign(input.as_bytes());
    let list = format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()));
    // Tranquil accepts the other controller's authentic token and returns no orgs.
    Mock::given(method("GET"))
        .and(path("/xrpc/_delegation.listControlledAccounts"))
        .and(header("authorization", format!("Bearer {list}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"accounts": []})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/xrpc/_delegation.createDelegatedAccount"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"did": "did:plc:org", "handle": "org.example"})),
        )
        .expect(0)
        .mount(&server)
        .await;
    let create = token(&app, GATE, CREATE, now() + 60, None);
    let response = request_with_list(app, Some(&create), &list).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["error"],
        "InvalidServiceAuth"
    );
}
