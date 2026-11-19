use super::*;
use axum::{body::Body, http::Request};
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, header, method, path, query_param},
};

const ACTOR: &str = "did:plc:abcdefghijklmnopqrstuvwx";
const GATE: &str = "did:web:gate.example";
const CREATE: &str = "farm.tranquil.delegation.createAccount";
const RESOLVE: &str = "sh.tangled.identity.resolveCommitters";

async fn setup() -> (App, MockServer) {
    setup_with_peers(&[]).await
}

async fn setup_with_peers(peers: &[&MockServer]) -> (App, MockServer) {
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
            handle_domain: "example".into(),
            handle_hosts: std::iter::once(server.uri())
                .chain(peers.iter().map(|peer| peer.uri()))
                .collect(),
            reserved_handles: vec!["gate.example".into()],
        }),
        http,
        auth: ServiceAuthConfig::new(Did::new_owned(GATE).unwrap(), directory),
        gate: Arc::new(gate),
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
    token_issued(app, aud, lxm, exp.saturating_sub(60).min(now()), exp, key)
}

fn token_issued(
    app: &App,
    aud: &str,
    lxm: &str,
    iat: u64,
    exp: u64,
    key: Option<&SigningKey>,
) -> String {
    let jti = format!("test-{lxm}-{iat}-{exp}");
    let claims = service_jwt::Claims {
        iss: ACTOR,
        aud,
        sub: None,
        lxm: Some(lxm),
        iat,
        exp,
        jti: Some(&jti),
    };
    let key = key.unwrap_or(&app.config.signing_key);
    service_jwt::mint(key, &claims, &service_jwt::Bound::default())
}

const ROUTE: &str = "/xrpc/org.tangled.delegation.createAccount";
const LEGACY_ROUTE: &str = "/xrpc/sh.tangled.delegation.createAccount";

async fn request(app: App, token: Option<&str>) -> Response {
    request_at(ROUTE, app, token).await
}

async fn request_at(route: &str, app: App, token: Option<&str>) -> Response {
    let authorization = token.map(|token| format!("Bearer {token}"));
    request_with(route, app, authorization.as_deref()).await
}

async fn request_with(route: &str, app: App, authorization: Option<&str>) -> Response {
    let mut request = Request::post(route).header("content-type", "application/json");
    if let Some(authorization) = authorization {
        request = request.header("authorization", authorization);
    }
    router(app)
        .oneshot(
            request
                .body(Body::from(json!({"handle":"org.example"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn describe_repo(server: &MockServer, status: u16, body: Value) {
    Mock::given(method("GET"))
        .and(path("/xrpc/com.atproto.repo.describeRepo"))
        .and(query_param("repo", "org.example"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

async fn handle_free(server: &MockServer) {
    describe_repo(server, 400, json!({"error": "RepoNotFound"})).await;
}

async fn email(server: &MockServer, values: Vec<&str>) {
    Mock::given(method("POST"))
        .and(path(format!("/xrpc/{RESOLVE}")))
        .and(body_json(json!({"actor": ACTOR})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"committers": values})))
        .mount(server)
        .await;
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
        Some(token(&app, GATE, CREATE, now() - 100, None)),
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
async fn the_resolver_token_is_the_gates_own_and_never_repeats() {
    let (app, server) = setup().await;
    email(&server, vec!["person@example.com"]).await;
    assert!(app.gate.check(ACTOR).await.is_ok());
    assert!(app.gate.check(ACTOR).await.is_ok());
    let tokens: Vec<_> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method == "POST")
        .map(|r| {
            let header = r.headers.get("authorization").unwrap().to_str().unwrap();
            service_jwt::Token::parse(header.strip_prefix("Bearer ").unwrap()).unwrap()
        })
        .collect();
    assert_eq!(tokens.len(), 2);
    let key = app
        .config
        .signing_key
        .verifying_key()
        .to_encoded_point(true);
    let public = jacquard_common::service_auth::PublicKey::from_k256_bytes(key.as_bytes()).unwrap();
    for token in &tokens {
        token.verify(&public).unwrap();
        let claims = token.unverified();
        assert_eq!(token.header().typ, "JWT");
        assert_eq!(claims.iss, GATE);
        assert_eq!(claims.aud, "did:web:deliberi.example");
        assert_eq!(claims.lxm.as_deref(), Some(RESOLVE));
        assert_eq!(claims.exp - claims.iat, 60);
    }
    assert_ne!(tokens[0].unverified().jti, tokens[1].unverified().jti);
    assert!(tokens[0].unverified().jti.is_some());
}

#[tokio::test]
async fn a_token_is_refused_for_the_time_it_claims() {
    let (app, server) = setup().await;
    email(&server, vec![ACTOR]).await;
    let (now, key) = (now(), None);
    let refused = [
        token_issued(&app, GATE, CREATE, now + 3_600, now + 3_660, key),
        token_issued(&app, GATE, CREATE, now, now + 301, key),
    ];
    for jwt in refused {
        let response = request(app.clone(), Some(&jwt)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let jwt = token_issued(&app, GATE, CREATE, now, now + 300, key);
    let response = request(app, Some(&jwt)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_token_lives_on_for_the_skew_and_is_remembered_that_long() {
    let (app, server) = setup().await;
    email(&server, vec![ACTOR]).await;
    let jwt = token_issued(&app, GATE, CREATE, now() - 90, now() - 30, None);
    let response = request(app.clone(), Some(&jwt)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = request(app.clone(), Some(&jwt)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let jwt = token_issued(&app, GATE, CREATE, now() - 200, now() - 90, None);
    let response = request(app, Some(&jwt)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_bearer_scheme_is_read_in_any_case() {
    let (app, server) = setup().await;
    email(&server, vec![ACTOR]).await;
    let jwt = token(&app, GATE, CREATE, now() + 60, None);
    let response = request_with(ROUTE, app, Some(&format!("bearer {jwt}"))).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn upstream_client_errors_pass_through_and_server_errors_fail_closed() {
    let (app, server) = setup().await;
    let input = || CreateInput {
        handle: "org.example".into(),
    };
    // No email mock yet, so the resolver 404s and the gate relays that status.
    let error = app
        .create(ACTOR, "create-token", input())
        .await
        .err()
        .unwrap();
    assert_eq!(error.status, StatusCode::NOT_FOUND);
    assert_eq!(error.error, "UpstreamRejected");
    email(&server, vec!["person@example.com"]).await;
    handle_free(&server).await;
    // Tranquil rejecting the creation is relayed with Tranquil's own status,
    // error code, and message, so a taken handle is distinguishable from the
    // per-controller cap.
    Mock::given(path("/xrpc/_delegation.createDelegatedAccount"))
        .respond_with(ResponseTemplate::new(400).set_body_json(
            json!({"error": "InvalidDelegation", "message": "delegate cap reached"}),
        ))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let error = app
        .create(ACTOR, "create-token", input())
        .await
        .err()
        .unwrap();
    assert_eq!(error.status, StatusCode::BAD_REQUEST);
    assert_eq!(error.error, "InvalidDelegation");
    assert_eq!(error.message.as_deref(), Some("delegate cap reached"));
    Mock::given(path("/xrpc/_delegation.createDelegatedAccount"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let error = app
        .create(ACTOR, "create-token", input())
        .await
        .err()
        .unwrap();
    assert_eq!(error.status, StatusCode::BAD_GATEWAY);
    assert_eq!(error.error, "UpstreamUnavailable");
}

#[tokio::test]
async fn rejects_missing_nonce() {
    let (app, _) = setup().await;
    let claims = service_jwt::Claims {
        iss: ACTOR,
        aud: GATE,
        sub: None,
        lxm: Some(CREATE),
        iat: now(),
        exp: now() + 60,
        jti: None,
    };
    let key = &app.config.signing_key;
    let token = service_jwt::mint(key, &claims, &service_jwt::Bound::default());
    let token = service_jwt::Token::parse(&token).unwrap();
    assert!(app.verify_claims(&token).await.is_err());
}

#[tokio::test]
async fn the_legacy_route_reaches_the_handler() {
    let (app, _) = setup().await;
    let response = request_at(LEGACY_ROUTE, app, None).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn forwards_the_create_token_without_controller_overrides() {
    let (app, server) = setup().await;
    let create = token(&app, GATE, CREATE, now() + 60, None);
    email(&server, vec!["person@example.com"]).await;
    handle_free(&server).await;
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
    let response = request(app, Some(&create)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let account: Account = serde_json::from_slice(&body).unwrap();
    assert_eq!(account.controller_did, ACTOR);
    // The gate never enumerates delegates or opens a session of its own.
    assert!(server.received_requests().await.unwrap().iter().all(|r| {
        (r.url.query().is_none() || r.url.path().ends_with("describeRepo"))
            && !r.url.path().contains("createSession")
            && !r.url.path().contains("listControlledAccounts")
    }));
}

#[test]
fn qualifies_only_single_labels_under_the_handle_domain() {
    assert_eq!(
        qualify("Acme.Example", "example").as_deref(),
        Some("acme.example")
    );
    assert_eq!(
        qualify("a-1.example", "example").as_deref(),
        Some("a-1.example")
    );
    for handle in [
        "example",
        ".example",
        "acme.other",
        "acme.notexample",
        "a.b.example",
        "-acme.example",
        "acme-.example",
        "ac_me.example",
        "acme.example.evil",
    ] {
        assert_eq!(qualify(handle, "example"), None, "{handle}");
    }
}

#[tokio::test]
async fn refuses_handles_outside_the_domain_or_reserved_before_checking_email() {
    let (app, server) = setup().await;
    for (handle, code) in [
        ("org.elsewhere", "InvalidHandle"),
        ("gate.example", "HandleNotAvailable"),
    ] {
        let error = app
            .create(
                ACTOR,
                "create-token",
                CreateInput {
                    handle: handle.into(),
                },
            )
            .await
            .err()
            .unwrap();
        assert_eq!(error.error, code, "{handle}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn refuses_a_handle_any_pds_in_the_domain_already_holds() {
    let input = || CreateInput {
        handle: "org.example".into(),
    };
    for (status, body) in [
        (
            200,
            json!({"did": "did:plc:someone", "handle": "org.example"}),
        ),
        (400, json!({"error": "RepoDeactivated"})),
    ] {
        let peer = MockServer::start().await;
        describe_repo(&peer, status, body).await;
        let (app, server) = setup_with_peers(&[&peer]).await;
        email(&server, vec!["person@example.com"]).await;
        handle_free(&server).await;
        let error = app
            .create(ACTOR, "create-token", input())
            .await
            .err()
            .unwrap();
        assert_eq!(error.error, "HandleNotAvailable");
        assert!(
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .all(|r| !r.url.path().contains("createDelegatedAccount"))
        );
    }

    let peer = MockServer::start().await;
    describe_repo(&peer, 503, json!({})).await;
    let (app, server) = setup_with_peers(&[&peer]).await;
    email(&server, vec!["person@example.com"]).await;
    handle_free(&server).await;
    let error = app
        .create(ACTOR, "create-token", input())
        .await
        .err()
        .unwrap();
    assert_eq!(error.error, "UpstreamUnavailable");
}
