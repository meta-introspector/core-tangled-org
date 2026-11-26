mod query;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jacquard_common::service_auth::PublicKey;
use serde_json::{Value, json};

use crate::names::REPOS;
use crate::{Sign, Token, sign};

pub use query::{Canonical, Opened, Pinned, Refused, canonical, open};

/// not `JWT`, so a link never passes as a service token
pub const TYP: &str = "tangled-link+jwt";
pub const LIFETIME_SECS: u64 = 60;
pub const GIT_METHOD: &str = "org.tangled.git.uploadPack";
pub const GIT_LIFETIME_SECS: u64 = 15 * 60;
pub const GIT_FRAGMENT: &str = "tangled-read=";

fn lifetime(method: &str) -> u64 {
    match method {
        GIT_METHOD => GIT_LIFETIME_SECS,
        _ => LIFETIME_SECS,
    }
}
pub const DOWNLOAD_BYTES: usize = 255;

pub struct Link<'a> {
    pub knot: &'a str,
    pub member: &'a str,
    pub repo: &'a str,
    pub method: &'a str,
    pub query: &'a Canonical,
    pub download: Option<Download<'a>>,
    pub now: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Download<'a>(&'a str);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a download name is 1 to {DOWNLOAD_BYTES} bytes")]
pub struct BadDownload;

impl<'a> Download<'a> {
    pub fn new(name: &'a str) -> Result<Self, BadDownload> {
        (1..=DOWNLOAD_BYTES)
            .contains(&name.len())
            .then_some(Self(name))
            .ok_or(BadDownload)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linked {
    pub sub: String,
    pub repo: String,
    pub download: Option<String>,
}

pub fn mint(key: &dyn Sign, link: &Link) -> String {
    let mut claims = json!({
        "iss": link.knot,
        "aud": link.knot,
        "sub": link.member,
        "iat": link.now,
        "exp": link.now + lifetime(link.method),
        REPOS: [link.repo],
        "method": link.method,
        "q": URL_SAFE_NO_PAD.encode(link.query.hash()),
    });
    if let Some(download) = link.download {
        claims["download"] = json!(download.0);
    }
    sign(key, TYP, &claims)
}

/// allows future `iat` because a slow knot clock shouldn't reject fresh links
pub fn verify(
    pinned: &Pinned,
    key: &PublicKey,
    knot: &str,
    method: &str,
    now: i64,
) -> Option<Linked> {
    let token = Token::parse(pinned.token()).ok()?;
    let claims = token.unverified();
    let signed_lifetime = claims.exp.checked_sub(claims.iat)?;
    let for_this_query =
        token.bound("q")?.as_str()? == URL_SAFE_NO_PAD.encode(pinned.canonical().hash());
    let ours = token.header().typ == TYP
        && claims.iss == knot
        && claims.aud == knot
        && claims.lxm.is_none()
        && claims.exp > now
        && (0..=lifetime(method) as i64).contains(&signed_lifetime)
        && token.bound("method")?.as_str()? == method
        && for_this_query;
    if !ours {
        return None;
    }
    let verified = token.verify(key).ok()?;
    let [Value::String(repo)] = verified.bound(REPOS)?.as_array()?.as_slice() else {
        return None;
    };
    let download = match verified.bound("download") {
        None => None,
        Some(Value::String(name)) => Some(Download::new(name).ok()?.0.to_owned()),
        Some(_) => return None,
    };
    Some(Linked {
        sub: verified.sub()?.to_owned(),
        repo: repo.clone(),
        download,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Audience, Checks, MethodRule, Token, sign};
    use http::Uri;
    use jacquard_common::service_auth::PublicKey;
    use k256::ecdsa::SigningKey;
    use serde_json::{Value, json};

    const KNOT: &str = "did:web:knot.example";
    const METHOD: &str = "com.atproto.sync.getBlob";

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_slice(&[seed; 32]).unwrap()
    }

    fn public(seed: u8) -> PublicKey {
        let point = key(seed).verifying_key().to_encoded_point(true);
        PublicKey::from_k256_bytes(point.as_bytes()).unwrap()
    }

    const QUERY: &str = "cid=bafy&did=did%3Aplc%3Areef";

    fn query() -> Canonical {
        canonical(QUERY).unwrap()
    }

    fn pin(raw: &str, query: &str) -> Pinned {
        let request = format!("/xrpc/m?{query}&token={raw}").parse().unwrap();
        match open(&request) {
            Opened::Carried {
                pinned: Some(pinned),
                ..
            } => pinned,
            _ => panic!("{raw:?} didn't pin {query:?}"),
        }
    }

    fn link(query: &Canonical) -> Link<'_> {
        Link {
            knot: KNOT,
            member: "did:plc:nel",
            repo: "did:plc:reef",
            method: METHOD,
            query,
            download: Some(Download::new("squid.png").unwrap()),
            now: 1_000,
        }
    }

    fn minted() -> String {
        mint(&key(1), &link(&query()))
    }

    fn verified(raw: &str, now: i64) -> Option<Linked> {
        verify(&pin(raw, QUERY), &public(1), KNOT, METHOD, now)
    }

    fn payload(raw: &str) -> Value {
        let payload = raw.split('.').nth(1).unwrap();
        let bytes = URL_SAFE_NO_PAD.decode(payload).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn claims() -> Value {
        payload(&minted())
    }

    fn forged(edit: impl FnOnce(&mut Value)) -> String {
        let mut claims = claims();
        edit(&mut claims);
        sign(&key(1), TYP, &claims)
    }

    #[test]
    fn a_link_says_who_may_read_what_for_a_minute() {
        let claims = claims();
        let q = URL_SAFE_NO_PAD.encode(query().hash());
        assert_eq!(
            claims,
            json!({
                "iss": KNOT, "aud": KNOT, "sub": "did:plc:nel",
                "iat": 1_000, "exp": 1_060,
                "repos": ["did:plc:reef"], "method": METHOD, "q": q,
                "download": "squid.png",
            })
        );
        assert!(claims.get("lxm").is_none());
    }

    #[test]
    fn a_link_is_good_for_its_member_repo_and_name() {
        let linked = verified(&minted(), 1_001).unwrap();
        assert_eq!(linked.sub, "did:plc:nel");
        assert_eq!(linked.repo, "did:plc:reef");
        assert_eq!(linked.download.as_deref(), Some("squid.png"));
    }

    #[test]
    fn a_link_may_name_no_download() {
        let query = query();
        let raw = mint(
            &key(1),
            &Link {
                download: None,
                ..link(&query)
            },
        );
        assert!(payload(&raw).get("download").is_none());
        assert_eq!(verified(&raw, 1_001).unwrap().download, None);
    }

    #[test]
    fn a_link_dies_at_its_exp_with_no_grace() {
        let raw = minted();
        assert!(verified(&raw, 1_059).is_some());
        assert!(verified(&raw, 1_060).is_none());
        assert!(verified(&raw, 1_061).is_none());
    }

    #[test]
    fn a_link_isnt_held_to_a_clock_that_runs_behind_the_knots() {
        assert!(
            verified(&minted(), 900).is_some(),
            "iat in the future still reads"
        );
    }

    #[test]
    fn a_link_signed_by_another_key_is_refused() {
        let other = mint(&key(2), &link(&query()));
        assert!(verified(&other, 1_001).is_none());
    }

    #[test]
    fn a_link_for_another_method_or_query_is_refused() {
        let raw = minted();
        let pinned = pin(&raw, QUERY);
        let other = "com.atproto.sync.getRepo";
        assert!(verify(&pinned, &public(1), KNOT, other, 1_001).is_none());
        let pinned = pin(&raw, "cid=bafz&did=did%3Aplc%3Areef");
        assert!(verify(&pinned, &public(1), KNOT, METHOD, 1_001).is_none());
    }

    #[test]
    fn a_link_from_another_knot_is_refused() {
        let raw = minted();
        let other = "did:web:other.example";
        assert!(verify(&pin(&raw, QUERY), &public(1), other, METHOD, 1_001).is_none());
        let ours_to_another = forged(|c| c["aud"] = json!("did:web:other.example"));
        assert!(verified(&ours_to_another, 1_001).is_none());
        let theirs = forged(|c| c["iss"] = json!("did:web:other.example"));
        assert!(verified(&theirs, 1_001).is_none());
    }

    #[test]
    fn a_service_token_is_no_link() {
        let mut claims = claims();
        claims["lxm"] = json!(METHOD);
        let service = sign(&key(1), "JWT", &claims);
        assert!(verified(&service, 1_001).is_none(), "typ JWT");
        assert!(verified(&sign(&key(1), "jwt+link", &claims), 1_001).is_none());
    }

    #[test]
    fn a_link_that_names_a_lxm_is_refused() {
        let raw = forged(|c| c["lxm"] = json!(METHOD));
        assert!(verified(&raw, 1_001).is_none());
    }

    #[test]
    fn a_link_is_no_service_token() {
        let raw = minted();
        let token = Token::parse(&raw).unwrap();
        let checks = Checks::new(
            Audience::Exact {
                did: KNOT,
                services: &[],
            },
            MethodRule::Is(METHOD),
        );
        assert!(checks.check(&token, 1_001).is_err(), "the type is wrong");
        let any_type = Checks {
            typ: None,
            ..checks
        };
        assert!(
            matches!(
                any_type.check(&token, 1_001),
                Err(crate::CheckError::MethodMismatch { actual: None, .. })
            ),
            "and it names no lxm"
        );
    }

    #[test]
    fn a_link_names_exactly_one_repo() {
        for repos in [
            json!([]),
            json!(["did:plc:reef", "did:plc:cove"]),
            json!("did:plc:reef"),
            json!([1]),
            Value::Null,
        ] {
            let raw = forged(|c| c["repos"] = repos.clone());
            assert!(verified(&raw, 1_001).is_none(), "{repos}");
        }
        let missing = forged(|c| {
            c.as_object_mut().unwrap().remove("repos");
        });
        assert!(verified(&missing, 1_001).is_none());
    }

    #[test]
    fn a_link_that_lives_over_a_minute_or_ends_before_it_began_is_refused() {
        assert!(verified(&forged(|c| c["exp"] = json!(1_061)), 1_001).is_none());
        assert!(verified(&forged(|c| c["exp"] = json!(1_060)), 1_001).is_some());
        assert!(verified(&forged(|c| c["exp"] = json!(999)), 900).is_none());
    }

    #[test]
    fn a_link_without_a_member_or_method_or_query_is_refused() {
        for name in ["sub", "method", "q"] {
            let raw = forged(|c| {
                c.as_object_mut().unwrap().remove(name);
            });
            assert!(verified(&raw, 1_001).is_none(), "{name}");
        }
        for (name, value) in [("sub", json!(1)), ("method", json!(1)), ("q", json!([1]))] {
            let raw = forged(|c| c[name] = value.clone());
            assert!(verified(&raw, 1_001).is_none(), "{name}");
        }
    }

    #[test]
    fn a_name_that_cant_open_cant_be_minted() {
        for name in ["", &"a".repeat(256)] {
            assert!(Download::new(name).is_err(), "{} bytes", name.len());
        }
        for name in ["a", &"a".repeat(255), "\u{1f980}.png"] {
            let query = query();
            let link = Link {
                download: Some(Download::new(name).unwrap()),
                ..link(&query)
            };
            let linked = verified(&mint(&key(1), &link), 1_001).unwrap();
            assert_eq!(linked.download.as_deref(), Some(name));
        }
    }

    #[test]
    fn a_download_that_isnt_a_name_is_refused() {
        for download in [json!(1), json!(""), json!("a".repeat(256)), Value::Null] {
            let raw = forged(|c| c["download"] = download.clone());
            assert!(verified(&raw, 1_001).is_none(), "{download}");
        }
        assert!(verified(&forged(|c| c["download"] = json!("a".repeat(255))), 1_001).is_some());
    }

    #[test]
    fn garbage_is_no_link() {
        for raw in ["", "a.b.c", "token", &minted()[..40]] {
            assert!(verified(raw, 1_001).is_none(), "{raw:?}");
        }
    }

    fn opened(request: &str) -> (Uri, Option<Pinned>) {
        let Opened::Carried { uri, pinned } = open(&request.parse().unwrap()) else {
            panic!("the request carried a token");
        };
        (uri, pinned)
    }

    #[test]
    fn a_link_minted_for_a_query_opens_that_query_in_any_spelling() {
        let pinned = canonical("a=1&b=x+y").unwrap();
        let raw = mint(
            &key(1),
            &Link {
                query: &pinned,
                ..link(&query())
            },
        );
        let (uri, pin) = opened(&format!("/xrpc/m?b=x%20y&token={raw}&a=%31"));
        let pin = pin.unwrap();
        assert_eq!(uri, "/xrpc/m?a=1&b=x+y");
        assert_eq!(pin.canonical(), &pinned);
        assert!(verify(&pin, &public(1), KNOT, METHOD, 1_001).is_some());

        let (uri, pin) = opened(&format!("/xrpc/m?b=x%20y&token={raw}&a=2"));
        let pin = pin.unwrap();
        assert_eq!(uri, "/xrpc/m?a=2&b=x+y");
        assert!(verify(&pin, &public(1), KNOT, METHOD, 1_001).is_none());
    }
}
