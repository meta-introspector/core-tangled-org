mod common;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::routing::get;
use knot_xrpc::links::{LINKABLE, redeem};
use knot_xrpc::{ROUTES, RouteKind};
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use service_jwt::link::{self, Canonical, Link};
use tower::ServiceExt;

use common::World;

const TREE: &str = "org.tangled.git.getTree";
const IMPORT_STATUS: &str = "org.tangled.repo.getImportStatus";
const MEMBER: &str = "did:plc:member";
const REPO: &str = "did:plc:repo";

async fn probe(request: Request) -> String {
    let repo = request
        .extensions()
        .get::<knot_atproto::LinkedRead>()
        .map(|linked| linked.repo.to_string());
    format!("{}\n{repo:?}", request.uri().query().unwrap_or("<none>"))
}

fn app(world: &World) -> Router {
    let layer = axum::middleware::from_fn_with_state(Arc::clone(&world.state), redeem);
    Router::new()
        .route(&format!("/xrpc/{TREE}"), get(probe))
        .route(&format!("/xrpc/{IMPORT_STATUS}"), get(probe))
        .layer(layer)
}

fn mint(world: &World, query: &Canonical, method: &str) -> String {
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    knot_atproto::mint_link(
        &signer,
        &Link {
            knot: world.state.knot_did.as_str(),
            member: MEMBER,
            repo: REPO,
            method,
            query,
            download: None,
            now: world.state.now().get() as u64,
        },
    )
}

fn canonical(query: &str) -> Canonical {
    link::canonical(query).unwrap()
}

async fn seen(app: &Router, uri: &str) -> (String, bool) {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    let (query, repo) = body.split_once('\n').unwrap();
    (query.to_owned(), repo != "None")
}

#[tokio::test]
async fn a_handler_sees_the_query_a_link_was_minted_for_whatever_spelling_came() {
    let world = World::new();
    let app = app(&world);
    let token = mint(&world, &canonical("a=A+b&x=1&x=2&flag="), TREE);
    for query in [
        "a=A+b&x=1&x=2&flag=",
        "x=1&a=A%20b&flag&x=2",
        "flag=&x=1&x=2&a=%41+b",
        "%61=%41+b&x=1&flag&x=2",
    ] {
        let got = seen(&app, &format!("/xrpc/{TREE}?{query}&token={token}")).await;
        assert_eq!(got, ("a=A+b&flag=&x=1&x=2".to_owned(), true), "{query}");
    }
}

#[tokio::test]
async fn a_link_for_one_order_of_a_repeated_name_opens_no_other() {
    let world = World::new();
    let app = app(&world);
    let token = mint(&world, &canonical("x=1&x=2"), TREE);
    let opened = seen(&app, &format!("/xrpc/{TREE}?x=1&x=2&token={token}")).await;
    assert_eq!(opened, ("x=1&x=2".to_owned(), true));
    let swapped = seen(&app, &format!("/xrpc/{TREE}?x=2&x=1&token={token}")).await;
    assert_eq!(swapped, ("x=2&x=1".to_owned(), false));
}

#[tokio::test]
async fn an_empty_value_and_no_value_at_all_are_different_links() {
    let world = World::new();
    let app = app(&world);
    let token = mint(&world, &canonical("ref="), TREE);
    let without = seen(&app, &format!("/xrpc/{TREE}?token={token}")).await;
    assert_eq!(without, ("<none>".to_owned(), false));
    let with = seen(&app, &format!("/xrpc/{TREE}?ref=&token={token}")).await;
    assert_eq!(with, ("ref=".to_owned(), true));
}

#[tokio::test]
async fn two_tokens_open_nothing_and_neither_reaches_the_handler() {
    let world = World::new();
    let app = app(&world);
    let token = mint(&world, &canonical("a=1"), TREE);
    let uri = format!("/xrpc/{TREE}?a=1&token={token}&t%6Fken={token}");
    assert_eq!(seen(&app, &uri).await, ("a=1".to_owned(), false));
}

#[tokio::test]
async fn a_query_that_cant_round_trip_opens_nothing_and_loses_only_its_token() {
    let world = World::new();
    let app = app(&world);
    let token = mint(&world, &canonical("a=1"), TREE);
    for (query, left) in [
        (format!("a=1;b=2&token={token}"), "a=1;b=2"),
        (format!("a=%zz&token={token}"), "a=%zz"),
        (format!("a=%ff&token={token}"), "a=%ff"),
        (format!("=x&token={token}"), "=x"),
        (format!("a=1&&token={token}"), "a=1&"),
    ] {
        let got = seen(&app, &format!("/xrpc/{TREE}?{query}")).await;
        assert_eq!(got, (left.to_owned(), false), "{query}");
    }
}

#[tokio::test]
async fn a_request_without_a_token_reaches_the_handler_as_it_came() {
    let world = World::new();
    let app = app(&world);
    let got = seen(&app, &format!("/xrpc/{TREE}?b=%41&;a=%zz")).await;
    assert_eq!(got, ("b=%41&;a=%zz".to_owned(), false));
}

#[tokio::test]
async fn a_link_opens_the_route_it_names_and_no_other() {
    let world = World::new();
    let app = app(&world);
    let token = mint(&world, &canonical("a=1"), TREE);
    let other = seen(&app, &format!("/xrpc/{IMPORT_STATUS}?a=1&token={token}")).await;
    assert_eq!(other, ("a=1".to_owned(), false));
    let unlisted = mint(&world, &canonical("a=1"), IMPORT_STATUS);
    let listed = seen(&app, &format!("/xrpc/{IMPORT_STATUS}?a=1&token={unlisted}")).await;
    assert_eq!(
        listed,
        ("a=1".to_owned(), false),
        "a link for a route outside LINKABLE"
    );
}

#[tokio::test]
async fn a_link_from_another_key_or_gone_by_a_second_opens_nothing() {
    let world = World::new();
    let app = app(&world);
    let query = canonical("a=1");
    let key = k256::ecdsa::SigningKey::from_slice(&[5u8; 32]).unwrap();
    let now = world.state.now().get() as u64;
    let link = |now| Link {
        knot: world.state.knot_did.as_str(),
        member: MEMBER,
        repo: REPO,
        method: TREE,
        query: &query,
        download: None,
        now,
    };
    let forged = link::mint(&key, &link(now));
    let stale = knot_atproto::mint_link(
        &world.state.secrets.signer(&world.state.knot_did).unwrap(),
        &link(now - link::LIFETIME_SECS - 1),
    );
    let last = knot_atproto::mint_link(
        &world.state.secrets.signer(&world.state.knot_did).unwrap(),
        &link(now - link::LIFETIME_SECS + 1),
    );
    for (token, opens) in [(forged, false), (stale, false), (last, true)] {
        let got = seen(&app, &format!("/xrpc/{TREE}?a=1&token={token}")).await;
        assert_eq!(got, ("a=1".to_owned(), opens));
    }
}

#[tokio::test]
async fn a_member_or_repo_that_isnt_a_did_is_no_link() {
    let world = World::new();
    let app = app(&world);
    let query = canonical("a=1");
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    for (member, repo) in [("nel", REPO), (MEMBER, "reef")] {
        let token = knot_atproto::mint_link(
            &signer,
            &Link {
                knot: world.state.knot_did.as_str(),
                member,
                repo,
                method: TREE,
                query: &query,
                download: None,
                now: world.state.now().get() as u64,
            },
        );
        let got = seen(&app, &format!("/xrpc/{TREE}?a=1&token={token}")).await;
        assert_eq!(got, ("a=1".to_owned(), false), "{member} {repo}");
    }
}

#[test]
fn every_linkable_name_is_a_get_read_route() {
    for nsid in LINKABLE {
        let route = ROUTES
            .iter()
            .find(|route| route.lxm == Some(*nsid))
            .unwrap_or_else(|| panic!("{nsid} isn't a route"));
        assert_eq!(
            (route.method, route.kind),
            ("GET", RouteKind::Read),
            "{nsid}"
        );
    }
}

fn sources_under(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources_under(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

// `OriginalUri` keeps the pre-rewrite uri with `token` when nested
#[test]
fn handlers_read_their_query_through_the_parsers_a_link_is_pinned_for() {
    let readers = [
        ("atproto.rs", "parts.uri"),
        ("links.rs", "request.uri()"),
        ("query.rs", "parts.uri"),
        ("reads.rs", "request.uri()"),
    ];
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources_under(&src, &mut files);
    let mut found = Vec::new();
    for path in files {
        let name = path.strip_prefix(&src).unwrap().display().to_string();
        if name == "tests.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for needle in ["parts.uri", "request.uri()", "OriginalUri", ".uri().query"] {
            for _ in text.matches(needle) {
                found.push((name.clone(), needle));
            }
        }
    }
    found.sort();
    let mut expected: Vec<_> = readers
        .iter()
        .map(|(file, needle)| ((*file).to_owned(), *needle))
        .collect();
    expected.sort();
    assert_eq!(found, expected);
}

fn spell(text: &str, picks: &[u8]) -> String {
    let mut out = String::new();
    for (index, byte) in text.bytes().enumerate() {
        let pick = picks[index % picks.len()];
        match byte {
            b' ' if pick.is_multiple_of(2) => out.push('+'),
            byte if byte.is_ascii_alphanumeric() && !pick.is_multiple_of(3) => {
                out.push(byte as char)
            }
            byte if pick.is_multiple_of(5) => out.push_str(&format!("%{byte:02x}")),
            byte => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn spelled(pairs: &[(String, String)], picks: &[u8]) -> String {
    pairs
        .iter()
        .map(|(name, value)| {
            let value = spell(value, picks);
            match value.is_empty() && picks[0].is_multiple_of(2) {
                true => spell(name, picks),
                false => format!("{}={value}", spell(name, picks)),
            }
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn view(query: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(query.as_bytes())
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_spelling_of_the_pinned_query_reaches_the_handler_as_the_canonical_one() {
    let world = World::new();
    let app = app(&world);
    let handle = tokio::runtime::Handle::current();
    let ask = |uri: &str| tokio::task::block_in_place(|| handle.block_on(seen(&app, uri)));
    let strategy = (
        prop::collection::vec(("[a-c]{1,3}", "\\PC{0,6}"), 1..6),
        prop::collection::vec(any::<u8>(), 1..8),
        prop::collection::vec(any::<u8>(), 1..8),
    );
    TestRunner::default()
        .run(&strategy, |(pairs, first, second)| {
            let canonical = Canonical::from_pairs(pairs.iter().cloned());
            let token = mint(&world, &canonical, TREE);
            for picks in [&first, &second] {
                let raw = spelled(&pairs, picks);
                let uri = format!("/xrpc/{TREE}?{raw}&token={token}");
                let got = ask(&uri);
                prop_assert_eq!(&got, &(canonical.query().to_owned(), true), "{}", raw);
                prop_assert_eq!(view(&got.0), view(canonical.query()));
            }
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn whatever_query_comes_a_handler_sees_no_token_and_a_pinned_link_opens_only_its_own() {
    let world = World::new();
    let app = app(&world);
    let handle = tokio::runtime::Handle::current();
    let ask = |uri: &str| tokio::task::block_in_place(|| handle.block_on(seen(&app, uri)));
    let pinned = canonical("a=1&b=2");
    let token = mint(&world, &pinned, TREE);
    TestRunner::default()
        .run(&"[a-c0-9%;&=+.fF]{0,24}", |query| {
            let uri = format!("/xrpc/{TREE}?{query}&token={token}");
            prop_assume!(uri.parse::<http::Uri>().is_ok());
            let (got, opened) = ask(&uri);
            prop_assert!(
                view(&got).iter().all(|(name, _)| name != "token"),
                "{}",
                got
            );
            match link::canonical(&format!("{query}&token={token}")) {
                Ok(canonical) => {
                    prop_assert_eq!(&got, canonical.query());
                    prop_assert_eq!(opened, canonical.hash() == pinned.hash());
                }
                Err(_) => prop_assert!(!opened),
            }
            Ok(())
        })
        .unwrap();
}
