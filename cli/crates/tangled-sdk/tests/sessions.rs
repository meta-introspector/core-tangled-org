use std::sync::Arc;

use futures::executor::block_on;
use serde_json::json;

fn tokens() -> tangled_testkit::Reply {
    tangled_testkit::Reply::json(json!({
        "did": "did:plc:alice",
        "handle": "alice.test",
        "accessJwt": "access",
        "refreshJwt": "refresh"
    }))
}

fn client(
    http: &tangled_testkit::FakeHttp,
    store: &Arc<tangled::auth::MemoryStore>,
) -> tangled::Tangled {
    tangled::Tangled::builder()
        .transport(http.clone())
        .shared_session_store(Arc::clone(store) as Arc<dyn tangled::auth::SessionStore>)
        .build()
}

fn did() -> tangled::Did {
    tangled::Did::new_owned("did:plc:alice").unwrap()
}

#[test]
fn a_login_returns_a_client_and_keeps_the_session() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply("com.atproto.server.createSession", tokens());
    let store = Arc::new(tangled::auth::MemoryStore::default());
    let anonymous = client(&http, &store);

    let tangled = block_on(
        anonymous
            .login("@alice.test", "password")
            .pds("https://pds.test")
            .send(),
    )
    .unwrap();

    assert_eq!(tangled.did(), Some(&did()));
    assert!(anonymous.session().is_none());
    let Some(tangled::auth::Session::Password(session)) = tangled.session() else {
        panic!("no password session");
    };
    assert_eq!(session.handle, "alice.test");
    assert_eq!(session.pds, "https://pds.test");
    let key = tangled::auth::session_key(&did());
    assert!(
        block_on(tangled::auth::SessionStore::get(store.as_ref(), &key))
            .unwrap()
            .is_some()
    );

    let restored = block_on(client(&http, &store).restore(&did()))
        .unwrap()
        .unwrap();
    assert_eq!(restored.did(), Some(&did()));
}

#[test]
fn a_logout_removes_the_session() {
    let http = tangled_testkit::FakeHttp::new();
    http.reply("com.atproto.server.createSession", tokens())
        .reply(
            "com.atproto.server.deleteSession",
            tangled_testkit::Reply::json(json!({})),
        );
    let store = Arc::new(tangled::auth::MemoryStore::default());
    let tangled = block_on(
        client(&http, &store)
            .login("alice.test", "password")
            .pds("https://pds.test")
            .send(),
    )
    .unwrap();

    let anonymous = block_on(tangled.logout()).unwrap();

    assert!(anonymous.session().is_none());
    assert!(
        block_on(client(&http, &store).restore(&did()))
            .unwrap()
            .is_none()
    );
}
