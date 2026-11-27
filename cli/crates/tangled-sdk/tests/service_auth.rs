use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::executor::block_on;
use secrecy::ExposeSecret as _;
use serde_json::json;

const APPVIEW: &str = "https://appview.test";
const SERVICE_AUTH: &str = "com.atproto.server.getServiceAuth";
const RECEIVE_PACK: &str = "org.tangled.git.receivePack";
const TOKEN: &str = "e30.eyJleHAiOiAxNzAwMDAwMzAwfQ.sig";

fn setup() -> tangled_testkit::FakeHttp {
    let http = tangled_testkit::FakeHttp::new();
    http.reply(
        "com.atproto.server.createSession",
        tangled_testkit::Reply::json(json!({
            "did": "did:plc:owner",
            "handle": "owner.test",
            "accessJwt": "access",
            "refreshJwt": "refresh"
        })),
    )
    .reply(
        SERVICE_AUTH,
        tangled_testkit::Reply::json(json!({ "token": TOKEN })),
    );
    http
}

fn client(http: &tangled_testkit::FakeHttp) -> tangled::Tangled {
    block_on(
        http.client(APPVIEW)
            .login("owner.test", "password")
            .pds("https://pds.test")
            .send(),
    )
    .unwrap()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
}

fn asked(http: &tangled_testkit::FakeHttp) -> std::collections::HashMap<String, String> {
    let calls = http.calls_to(SERVICE_AUTH);
    assert_eq!(calls.len(), 1);
    calls[0].query.clone()
}

#[test]
fn a_service_auth_token_is_for_the_audience_and_the_method() {
    let http = setup();

    let token = block_on(
        client(&http)
            .current()
            .service_auth_token()
            .audience("did:web:knot.test".parse().unwrap())
            .method("org.tangled.repo.mintToken".parse().unwrap())
            .expires_in(Duration::from_secs(120))
            .send(),
    )
    .unwrap();

    assert_eq!(token.token.expose_secret(), TOKEN);
    assert_eq!(token.audience.as_str(), "did:web:knot.test");
    assert_eq!(token.method.as_str(), "org.tangled.repo.mintToken");
    assert_eq!(
        token.expires,
        Some(UNIX_EPOCH + Duration::from_secs(1_700_000_300))
    );
    assert!(!format!("{token:?}").contains(TOKEN));
    let query = asked(&http);
    assert_eq!(query["aud"], "did:web:knot.test");
    assert_eq!(query["lxm"], "org.tangled.repo.mintToken");
    let exp: i64 = query["exp"].parse().unwrap();
    assert!((exp - now() - 120).abs() <= 5, "{exp}");
}

#[test]
fn a_service_auth_token_with_no_lifetime_gets_the_default_of_the_pds() {
    let http = setup();

    block_on(
        client(&http)
            .current()
            .service_auth_token()
            .audience("did:web:knot.test".parse().unwrap())
            .method(RECEIVE_PACK.parse().unwrap())
            .send(),
    )
    .unwrap();

    assert!(!asked(&http).contains_key("exp"));
}

#[test]
fn a_lifetime_over_the_limit_is_refused() {
    let http = setup();
    let tangled = client(&http);

    for lifetime in [Duration::ZERO, Duration::from_secs(301)] {
        let error = block_on(
            tangled
                .current()
                .service_auth_token()
                .audience("did:web:knot.test".parse().unwrap())
                .method(RECEIVE_PACK.parse().unwrap())
                .expires_in(lifetime)
                .send(),
        )
        .unwrap_err();
        assert!(matches!(error, tangled::Error::Invalid { .. }), "{error}");
    }
    assert!(http.calls_to(SERVICE_AUTH).is_empty());
}

#[test]
fn a_service_auth_token_needs_an_account() {
    let http = setup();

    let error = block_on(
        http.client(APPVIEW)
            .current()
            .service_auth_token()
            .audience("did:web:knot.test".parse().unwrap())
            .method(RECEIVE_PACK.parse().unwrap())
            .send(),
    )
    .unwrap_err();

    assert!(matches!(error, tangled::Error::Unauthenticated), "{error}");
}

#[test]
fn a_push_token_is_for_the_knot_and_lasts_the_longest() {
    let http = setup();

    let token = block_on(client(&http).current().push_token("knot.test").send()).unwrap();

    assert_eq!(token.audience.as_str(), "did:web:knot.test");
    let query = asked(&http);
    assert_eq!(query["aud"], "did:web:knot.test");
    assert_eq!(query["lxm"], RECEIVE_PACK);
    let exp: i64 = query["exp"].parse().unwrap();
    assert!((exp - now() - 300).abs() <= 5, "{exp}");
}

#[test]
fn a_push_token_takes_a_url_and_a_port() {
    for (host, audience) in [
        ("http://localhost:6555", "did:web:localhost%3A6555"),
        ("https://knot.test/", "did:web:knot.test"),
    ] {
        let http = setup();
        block_on(client(&http).current().push_token(host).send()).unwrap();
        assert_eq!(asked(&http)["aud"], audience, "{host}");
    }
}

#[test]
fn a_push_to_tangled_org_is_for_knot1() {
    for host in ["tangled.org", "https://tangled.org"] {
        let http = setup();
        let token = block_on(client(&http).current().push_token(host).send()).unwrap();
        assert_eq!(
            token.audience.as_str(),
            "did:web:knot1.tangled.sh",
            "{host}"
        );
        assert_eq!(asked(&http)["aud"], "did:web:knot1.tangled.sh", "{host}");
    }
}

#[test]
fn a_push_token_for_a_bad_host_sends_nothing() {
    let http = setup();

    let error = block_on(
        client(&http)
            .current()
            .push_token("https://knot.test/did:plc:repo")
            .send(),
    )
    .unwrap_err();

    assert!(matches!(error, tangled::Error::Invalid { .. }), "{error}");
    assert!(http.calls_to(SERVICE_AUTH).is_empty());
}
