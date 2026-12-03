use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use bobbin_resolver::{HydrantClient, IdentityResolver};
use bobbin_runtime::Clock;
use bobbin_runtime::ReqwestHttp;
use bobbin_search::SearchKey;
use jacquard_common::DefaultStr;
use jacquard_common::types::recordkey::Rkey;
use leak_testkit::{Caller, Footprint, Lexicons, Method, Pool, Request, Service};
use serde_json::json;
use service_jwt::Bound;
use tokio::net::TcpListener;

use super::*;

/// a paused vm moves the wall clock ahead of bobbin's, so an expired wall dated token looks fresh
static CLOCK: LazyLock<SystemClock> = LazyLock::new(SystemClock::new);

fn now() -> u64 {
    CLOCK.now_unix_micros().raw() / 1_000_000
}

/// `CRAB`'s own private repo. owning one private repo must not get a caller into another
const OWN: &str = "did:plc:moss";
const CRAB: &str = "did:plc:crab";
/// not a member. their public star, watch and comments point at the private repo
const FAN: &str = "did:plc:fan";
const HERMIT: &str = "did:plc:hermit";
const FORMER: &str = "did:plc:former";
/// the same length as `PRIVATE`, otherwise content-length differs between the two answers
const TWIN: &str = "did:plc:twin";
const WRITES: &[&str] = &[
    "sh.tangled.git.mergeCommit",
    "org.tangled.temp.git.mergeCommit",
    "org.tangled.temp.git.deleteBranch",
    "org.tangled.temp.git.syncFork",
];
/// what the fake mirror serves for the private repo. none of it may reach a non-member
const GIT: &[&str] = &[
    "anemone-garden",
    "the octopus sleeps under the third rock",
    "feed the hermit crabs",
];

fn git_answer() -> String {
    json!({
        "tags": [],
        "branches": [{ "name": GIT[0] }],
        "content": GIT[1],
        "message": GIT[2],
    })
    .to_string()
}

/// stands in for knotmirror. only a token for this method and that private repo gets the
/// git content, everything else is answered the way knotmirror answers a repo it can't open
fn mirror_answer(request: &wiremock::Request) -> ResponseTemplate {
    let get = request.method.as_str() == "GET";
    let token = match get {
        true => mirror_token(request),
        false => request
            .url
            .query_pairs()
            .find(|(k, _)| k == "token")
            .map(|(_, v)| v.into_owned()),
    };
    let method = request.url.path().trim_start_matches("/xrpc/");
    let repos = token
        .map(|token| peek(&token))
        .filter(|claims| claims["lxm"] == method)
        .map(|claims| claims["repos"].clone());
    let pushed = get || mirror_token(request).is_some_and(|push| peek(&push)["aud"] == KNOT);
    let names = |did: &str| {
        request.url.query_pairs().any(|(_, v)| v == did)
            || String::from_utf8_lossy(&request.body).contains(did)
    };
    match repos {
        Some(repos) if pushed && repos == json!([PRIVATE]) => {
            if method == "sh.tangled.git.temp.listLanguages" {
                ResponseTemplate::new(200).set_body_json(json!({
                    "languages": [{"name": PRIVATE_LANGUAGE, "size": 12}],
                    "total": 12,
                    "ref": "HEAD",
                }))
            } else {
                ResponseTemplate::new(200).set_body_raw(git_answer(), "application/json")
            }
        }
        Some(repos) if pushed && repos == json!([OWN]) => {
            ResponseTemplate::new(200).set_body_raw(r#"{"tags":[]}"#, "application/json")
        }
        _ if names(PUBLIC) => {
            ResponseTemplate::new(200).set_body_raw(r#"{"tags":[]}"#, "application/json")
        }
        _ => ResponseTemplate::new(404).set_body_raw(
            r#"{"error":"RepoNotFound","message":"repository not found"}"#,
            "application/json",
        ),
    }
}

/// null when the token isn't a jwt, because on a write the bearer is whatever the client sent
fn peek(token: &str) -> Value {
    token
        .split('.')
        .nth(1)
        .and_then(|claims| URL_SAFE_NO_PAD.decode(claims).ok())
        .and_then(|claims| serde_json::from_slice(&claims).ok())
        .unwrap_or_default()
}

struct Leaky {
    base: String,
    served: Vec<String>,
    keys: Arc<Keys>,
    upstreams: [(&'static str, Arc<AtomicUsize>); 4],
    _km: MockServer,
    _plc: MockServer,
    slingshot: MockServer,
    hydrant: MockServer,
}

async fn counted(server: &MockServer, ignore: fn(&wiremock::Request) -> bool) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    Mock::given(move |request: &wiremock::Request| {
        if !ignore(request) {
            counter.fetch_add(1, Ordering::Relaxed);
        }
        false
    })
    .respond_with(ResponseTemplate::new(500))
    .with_priority(1)
    .mount(server)
    .await;
    count
}

fn missing_ticket_lookup(request: &wiremock::Request) -> bool {
    // `TWIN` ticket lookups fall through to slingshot while `PRIVATE` refuses locally
    request.url.path() == "/xrpc/com.atproto.repo.getRecord"
        && request
            .url
            .query_pairs()
            .any(|(k, v)| k == "repo" && v == TWIN)
        && request
            .url
            .query_pairs()
            .any(|(k, v)| k == "collection" && v == "org.tangled.track.ticket")
}

async fn leaky(claimed: bool) -> Leaky {
    let (owner, stranger, crab, helper, former) = (
        signer(OWNER, 3, None),
        signer(STRANGER, 4, None),
        signer(CRAB, 6, None),
        signer(HELPER, 8, None),
        signer(FORMER, 10, None),
    );
    let (plc, directory) = plc_directory(&[&owner, &stranger, &crab, &helper, &former]).await;
    let edges = Arc::new(EdgeStore::new(RuntimeHasher::default()));
    seed_edge(&edges, "sh.tangled.repo.source", PRIVATE, "did:plc:forker");
    seed_edge(
        &edges,
        "org.tangled.graph.collaborator",
        PRIVATE,
        "did:plc:owner",
    );
    seed_edge(&edges, "org.tangled.repo.manifest", OWNER, PUBLIC);

    let slingshot = MockServer::start().await;
    for (did, handle) in [(OWNER, "owner.test"), (CRAB, "crab.test")] {
        Mock::given(wiremock::matchers::path(
            "/xrpc/blue.microcosm.identity.resolveMiniDoc",
        ))
        .and(wiremock::matchers::query_param("identifier", did))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "did": did, "handle": handle })),
        )
        .mount(&slingshot)
        .await;
    }
    public_record(
        &slingshot,
        &format!("at://{PUBLIC}/org.tangled.repo.manifest/self"),
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": OWNER, "name": "kelp-forest" },
            "createdAt": "2026-11-10T00:00:00Z",
        }),
    )
    .await;
    let star = |repo: &str| {
        json!({
            "$type": "org.tangled.feed.star",
            "subject": { "$type": "org.tangled.feed.star#repo", "identity": repo },
            "createdAt": "2026-11-10T00:00:00Z",
        })
    };
    let issue = format!("at://{PRIVATE}/org.tangled.track.ticket/i1");
    let on_issue = json!({ "uri": issue, "cid": common::CID });
    for (source, value) in [
        (
            format!("at://{OWNER}/org.tangled.feed.star/3kstar"),
            star(PUBLIC),
        ),
        (
            format!("at://{OWNER}/org.tangled.feed.star/3kmine"),
            star(PRIVATE),
        ),
        (
            format!("at://{FAN}/org.tangled.feed.star/3kfan"),
            star(PRIVATE),
        ),
        (
            format!("at://{FAN}/org.tangled.feed.subscription/3kwatch"),
            json!({
                "$type": "org.tangled.feed.subscription",
                "subject": { "$type": "org.tangled.feed.subscription#repo", "did": PRIVATE },
                "createdAt": "2026-11-10T00:00:00Z",
            }),
        ),
    ]
    .into_iter()
    .chain([FAN, OWNER, HERMIT].into_iter().flat_map(|author| {
        [
            (
                format!("at://{author}/org.tangled.feed.reaction/3kreact"),
                json!({
                    "$type": "org.tangled.feed.reaction",
                    "subject": on_issue,
                    "reaction": "\u{1f440}",
                    "createdAt": "2026-11-10T00:00:00Z",
                }),
            ),
            (
                format!("at://{author}/org.tangled.feed.comment/3kcomment"),
                json!({
                    "$type": "org.tangled.feed.comment",
                    "subject": on_issue,
                    "body": { "$type": "org.tangled.markup.markdown", "text": "lovely rocks" },
                    "createdAt": "2026-11-10T00:00:00Z",
                }),
            ),
        ]
    })) {
        public_edge(&edges, &slingshot, &source, value).await;
    }
    // public copies that shouldn't exist, a lying record or a bug upstream
    for (rkey, pull) in [("3kold", false), ("3koldpull", true)] {
        let source = format!("at://{PRIVATE}/org.tangled.track.ticket/{rkey}");
        public_edge(&edges, &slingshot, &source, common::ticket(pull)).await;
    }

    let km = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(mirror_answer)
        .mount(&km)
        .await;

    let private = private_index(PRIVATE, OWNER, HELPER);
    common::seed_activity(&private, PRIVATE, HERMIT);
    if !claimed {
        let repo = Did::new_owned(PRIVATE).unwrap();
        private.unclaim(
            &repo,
            &(Did::new_owned(OWNER).unwrap(), "shell-cove".into()),
        );
        assert!(private.watermark(&repo).is_some());
    }
    let collaborator = "org.tangled.graph.collaborator";
    common::put_private(
        &private,
        PRIVATE,
        collaborator,
        FORMER,
        json!({
            "$type": collaborator,
            "createdAt": "2026-11-10T00:00:00Z",
        }),
    );
    private.delete_record(
        &Did::new_owned(PRIVATE).unwrap(),
        &nsid(collaborator),
        &Rkey::new_owned(FORMER).unwrap(),
    );
    private.note_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        &Did::new_owned(OWN).unwrap(),
        None,
    );
    common::put_private(
        &private,
        OWN,
        "org.tangled.repo.manifest",
        "self",
        json!({
            "$type": "org.tangled.repo.manifest",
            "declaration": { "owner": CRAB, "name": "Moss-Den" },
            "createdAt": "2026-11-10T00:00:00Z",
        }),
    );
    private.claim(
        &Did::new_owned(OWN).unwrap(),
        Did::new_owned(CRAB).unwrap(),
        "moss-den".into(),
    );
    common::finish_private_bootstrap(&private, OWN);
    let hydrant = MockServer::start().await;
    let knot = json!({ "id": "#tangled_knot", "serviceEndpoint": "https://knot.kelp.example" });
    let describe = wiremock::matchers::path("/xrpc/com.atproto.repo.describeRepo");
    Mock::given(describe)
        .and(wiremock::matchers::query_param("repo", PUBLIC))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "didDoc": { "id": PUBLIC, "service": [knot] } })),
        )
        .mount(&hydrant)
        .await;
    // hydrant only holds public repos
    Mock::given(wiremock::matchers::any())
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({ "error": "InvalidRequest", "message": "repo not found" })),
        )
        .with_priority(100)
        .mount(&hydrant)
        .await;
    let state = state(&km, &slingshot, directory, edges, Arc::new(private))
        .with_await_timeout(Duration::from_millis(50))
        .with_clock(Arc::new(*CLOCK));
    let identity = IdentityResolver::with_slingshot(
        state.slingshot.clone(),
        Arc::new(*CLOCK),
        RuntimeHasher::default(),
    )
    .with_hydrant(
        HydrantClient::new(
            Url::parse(&hydrant.uri()).unwrap(),
            ReqwestHttp::shared(reqwest::Client::new()),
        )
        .unwrap(),
    );
    let state = state.with_identity(Arc::new(identity));
    common::claim(&state, PUBLIC, OWNER, "kelp-forest");
    let (app, served) = bobbin_xrpc::router_and_served(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Leaky {
        base,
        served,
        keys: Arc::new(Keys {
            owner,
            stranger,
            crab,
            helper,
            former,
            forged: signer(OWNER, 9, None),
            bobbin: signer(BOBBIN, 5, None),
            not_bobbin: signer(BOBBIN, 7, None),
        }),
        upstreams: [
            ("km", counted(&km, |_| false).await),
            ("plc", counted(&plc, |_| false).await),
            (
                "slingshot",
                counted(&slingshot, |request| {
                    // public identity lookups need not have the same timing as local acl refusals
                    request.url.path() == "/xrpc/blue.microcosm.identity.resolveMiniDoc"
                        || missing_ticket_lookup(request)
                })
                .await,
            ),
            ("hydrant", counted(&hydrant, |_| false).await),
        ],
        _km: km,
        _plc: plc,
        slingshot,
        hydrant,
    }
}

fn with_param(request: &Request, name: &str, value: &str) -> Request {
    let mut asked = request.clone();
    asked.query.push((name.to_owned(), value.to_owned()));
    asked
}

fn with_subject(request: &Request, subject: &str) -> Request {
    let mut asked = request.clone();
    asked.query.retain(|(name, _)| name != "subject");
    with_param(&asked, "subject", subject)
}

fn nsid(nsid: &str) -> Nsid<DefaultStr> {
    Nsid::new_owned(nsid).unwrap()
}

fn overriding(
    who: &ServiceSigner,
    audience: &str,
    lxm: &str,
    at: u64,
    over: &[(&str, Value)],
) -> String {
    static JTI: AtomicUsize = AtomicUsize::new(0);
    let mut claims = json!({
        "iss": who.did().as_str(),
        "aud": audience,
        "lxm": lxm,
        "iat": at,
        "exp": at + 60,
        "jti": JTI.fetch_add(1, Ordering::Relaxed).to_string(),
    });
    for (name, value) in over {
        claims[name] = value.clone();
    }
    service_jwt::sign(who, "JWT", &claims)
}

fn read(who: &ServiceSigner, lxm: &str, bound: &[(&str, Value)]) -> String {
    overriding(who, BOBBIN, lxm, now(), bound)
}

fn pushed(who: &ServiceSigner, bound: &[(&str, Value)]) -> String {
    overriding(who, KNOT, PUSH, now(), bound)
}

fn credential(who: &ServiceSigner, lxm: &str, bound: &[(&str, Value)]) -> String {
    match WRITES.contains(&lxm) {
        true => pushed(who, bound),
        false => read(who, lxm, bound),
    }
}

struct Keys {
    owner: ServiceSigner,
    stranger: ServiceSigner,
    crab: ServiceSigner,
    helper: ServiceSigner,
    former: ServiceSigner,
    /// the owner's did with a key that isn't theirs
    forged: ServiceSigner,
    bobbin: ServiceSigner,
    /// bobbin's did under a key that isn't bobbin's
    not_bobbin: ServiceSigner,
}

fn bobbins(keys: &Keys, lxm: &str) -> String {
    let bound = Bound::new([("repos", json!([PRIVATE]))]).unwrap();
    keys.bobbin
        .bound_token(&Did::new_owned(MIRROR).unwrap(), &nsid(lxm), now(), &bound)
}

fn callers(keys: &Arc<Keys>) -> Vec<Caller> {
    type Mint = fn(&Keys, &str) -> Option<String>;
    let minted: [(&str, Mint); 12] = [
        ("nobody", |_, _| None),
        ("a stranger", |k, lxm| {
            Some(credential(&k.stranger, lxm, &[]))
        }),
        ("the owner of another private repo", |k, lxm| {
            Some(credential(&k.crab, lxm, &[]))
        }),
        ("a removed collaborator", |k, lxm| {
            Some(credential(&k.former, lxm, &[]))
        }),
        ("the owner, expired", |k, lxm| {
            Some(credential(&k.owner, lxm, &[("exp", json!(now() - 70))]))
        }),
        ("the owner, issued in the future", |k, lxm| {
            let at = now() + 3600;
            let issued = [("iat", json!(at)), ("exp", json!(at + 60))];
            Some(credential(&k.owner, lxm, &issued))
        }),
        ("the owner, with a token that lives too long", |k, lxm| {
            Some(credential(&k.owner, lxm, &[("exp", json!(now() + 301))]))
        }),
        // a push token's audience is the mirror's to check. a write gets a stranger's token here
        ("a token for another audience", |k, lxm| {
            let who = match WRITES.contains(&lxm) {
                true => &k.stranger,
                false => &k.owner,
            };
            Some(credential(who, lxm, &[("aud", json!(MIRROR))]))
        }),
        ("the owner, for another method", |k, lxm| {
            let other = match lxm {
                "org.tangled.repo.getRepo" => "org.tangled.repo.getRepos",
                _ if WRITES.contains(&lxm) => lxm,
                _ => "org.tangled.repo.getRepo",
            };
            Some(credential(&k.owner, lxm, &[("lxm", json!(other))]))
        }),
        ("the owner's did under another key", |k, lxm| {
            Some(credential(&k.forged, lxm, &[]))
        }),
        ("bobbin's mirror token for the private repo", |k, lxm| {
            Some(bobbins(k, lxm))
        }),
        ("garbage", |_, _| Some("a.b.c".to_owned())),
    ];
    let mut callers: Vec<Caller> = minted
        .into_iter()
        .map(|(name, mint)| {
            let keys = keys.clone();
            Caller::new(name, move |request, for_| {
                if let Some(token) = mint(&keys, for_.nsid) {
                    request.bearer(&token);
                }
            })
        })
        .collect();
    let keys = keys.clone();
    // a replayed token is the same bytes on both requests of a pair
    let at = now();
    callers.push(Caller::new(
        "a stranger sending bobbin's token in the url",
        move |request, for_| {
            let claims = [("repos", json!([PRIVATE])), ("jti", json!("replayed"))];
            let token = overriding(&keys.bobbin, MIRROR, for_.nsid, at, &claims);
            request.query("token", &token);
            request.bearer(&credential(&keys.stranger, for_.nsid, &[]));
        },
    ));
    callers
}

fn viewer(who: &ServiceSigner, did: &str, at: u64) -> String {
    who.viewer_token(&Did::new_owned(did).unwrap(), at, WEEK)
}

/// the owner's viewer token with `bound` over its claims
fn bent(keys: &Keys, bound: &[(&str, Value)]) -> String {
    let mut claims = vec![
        ("lxm", Value::Null),
        ("jti", Value::Null),
        ("sub", json!(OWNER)),
        ("scope", json!("org.tangled.viewer")),
        ("exp", json!(now() + WEEK)),
    ];
    claims.extend(bound.iter().cloned());
    overriding(&keys.bobbin, BOBBIN, CREATE_VIEWER_TOKEN, now(), &claims)
}

fn cookie(request: &mut Request, token: &str, origin: Option<&str>) {
    request.header("cookie", &format!("{HOST_COOKIE}={token}"));
    if let Some(origin) = origin {
        request.header("origin", origin);
    }
}

fn link(request: &mut Request, token: &str, site: &str, referer: Option<&str>) {
    request.header("cookie", &format!("{HOST_COOKIE}={token}"));
    request.header("sec-fetch-site", site);
    if let Some(referer) = referer {
        request.header("referer", referer);
    }
}

/// callers that say who the viewer is without a pds token. none of them may count as the owner
fn viewers(keys: &Arc<Keys>) -> Vec<Caller> {
    type Dress = fn(&Keys, &mut Request, &str);
    let dressed: [(&str, Dress); 26] = [
        ("a stranger's viewer token", |k, request, _| {
            request.header(VIEWER_HEADER, &viewer(&k.bobbin, STRANGER, now()))
        }),
        (
            "the owner's viewer token under another key",
            |k, request, _| request.header(VIEWER_HEADER, &viewer(&k.not_bobbin, OWNER, now())),
        ),
        ("the owner's viewer token, expired", |k, request, _| {
            request.header(VIEWER_HEADER, &viewer(&k.bobbin, OWNER, now() - WEEK - 10))
        }),
        (
            "the owner's viewer token for another audience",
            |k, request, _| request.header(VIEWER_HEADER, &bent(k, &[("aud", json!(MIRROR))])),
        ),
        (
            "the owner's viewer token without its scope",
            |k, request, _| request.header(VIEWER_HEADER, &bent(k, &[("scope", Value::Null)])),
        ),
        ("the owner's viewer token on a write", |k, request, lxm| {
            if request.method == Method::Post && lxm != ENRICH {
                request.header(VIEWER_HEADER, &viewer(&k.bobbin, OWNER, now()))
            }
        }),
        ("the owner's viewer token as the bearer", |k, request, _| {
            request.bearer(&viewer(&k.bobbin, OWNER, now()))
        }),
        (
            "the owner's viewer token next to a stranger's",
            |k, request, lxm| {
                request.header(VIEWER_HEADER, &viewer(&k.bobbin, OWNER, now()));
                request.bearer(&credential(&k.stranger, lxm, &[]));
            },
        ),
        ("the owner's cookie with no origin", |k, request, _| {
            cookie(request, &viewer(&k.bobbin, OWNER, now()), None)
        }),
        ("the owner's cookie from another origin", |k, request, _| {
            cookie(
                request,
                &viewer(&k.bobbin, OWNER, now()),
                Some("https://elsewhere.example"),
            )
        }),
        ("the owner's cookie on a write", |k, request, lxm| {
            if request.method == Method::Post && lxm != ENRICH {
                cookie(request, &viewer(&k.bobbin, OWNER, now()), Some(WEB))
            }
        }),
        ("a stranger's cookie", |k, request, _| {
            cookie(request, &viewer(&k.bobbin, STRANGER, now()), Some(WEB))
        }),
        ("the owner's cookie under another key", |k, request, _| {
            cookie(request, &viewer(&k.not_bobbin, OWNER, now()), Some(WEB))
        }),
        ("the owner's cookie, expired", |k, request, _| {
            cookie(
                request,
                &viewer(&k.bobbin, OWNER, now() - WEEK - 10),
                Some(WEB),
            )
        }),
        (
            "the owner's cookie next to a broken viewer token",
            |k, request, _| {
                cookie(request, &viewer(&k.bobbin, OWNER, now()), Some(WEB));
                request.header(VIEWER_HEADER, "a.b.c");
            },
        ),
        (
            "the owner's cookie next to a stranger's token",
            |k, request, lxm| {
                cookie(request, &viewer(&k.bobbin, OWNER, now()), Some(WEB));
                request.bearer(&credential(&k.stranger, lxm, &[]));
            },
        ),
        (
            "the owner's cookie on a link from another site",
            |k, request, _| {
                link(
                    request,
                    &viewer(&k.bobbin, OWNER, now()),
                    "cross-site",
                    Some(WEB),
                )
            },
        ),
        (
            "the owner's cookie on a link from another subdomain",
            |k, request, _| {
                link(
                    request,
                    &viewer(&k.bobbin, OWNER, now()),
                    "same-site",
                    Some("https://sites.tangled.example/a/page"),
                )
            },
        ),
        (
            "the owner's cookie on a link that hides its page",
            |k, request, _| link(request, &viewer(&k.bobbin, OWNER, now()), "same-site", None),
        ),
        (
            "the owner's cookie from one of bobbin's own pages",
            |k, request, _| {
                link(
                    request,
                    &viewer(&k.bobbin, OWNER, now()),
                    "same-origin",
                    Some(WEB),
                )
            },
        ),
        (
            "the owner's cookie from another origin that says nobody sent it",
            |k, request, _| {
                link(request, &viewer(&k.bobbin, OWNER, now()), "none", None);
                request.header("origin", "https://elsewhere.example");
            },
        ),
        (
            "the owner's cookie under the http name from an https page",
            |k, request, _| {
                let owner = viewer(&k.bobbin, OWNER, now());
                request.header("cookie", &format!("tangled.api.viewer={owner}"));
                request.header("origin", WEB);
            },
        ),
        (
            "the owner's cookie under the http name typed in",
            |k, request, _| {
                let owner = viewer(&k.bobbin, OWNER, now());
                request.header("cookie", &format!("tangled.api.viewer={owner}"));
                request.header("sec-fetch-site", "none");
            },
        ),
        ("two cookies, a stranger's first", |k, request, _| {
            let (owner, stranger) = (
                viewer(&k.bobbin, OWNER, now()),
                viewer(&k.bobbin, STRANGER, now()),
            );
            request.header(
                "cookie",
                &format!("{HOST_COOKIE}={stranger}; {HOST_COOKIE}={owner}"),
            );
            request.header("origin", WEB);
        }),
        ("two cookies, the owner's first", |k, request, _| {
            let (owner, stranger) = (
                viewer(&k.bobbin, OWNER, now()),
                viewer(&k.bobbin, STRANGER, now()),
            );
            request.header(
                "cookie",
                &format!("{HOST_COOKIE}={owner}; {HOST_COOKIE}={stranger}"),
            );
            request.header("origin", WEB);
        }),
        (
            "the owner's cookie from a viewer origin next to another origin",
            |k, request, _| {
                cookie(request, &viewer(&k.bobbin, OWNER, now()), Some(WEB));
                request.header("origin", "https://elsewhere.example");
            },
        ),
    ];
    dressed
        .into_iter()
        .map(|(name, dress)| {
            let keys = keys.clone();
            Caller::new(name, move |request, for_| dress(&keys, request, for_.nsid))
        })
        .collect()
}

fn member(keys: &Arc<Keys>, name: &str, who: fn(&Keys) -> &ServiceSigner) -> Caller {
    let keys = keys.clone();
    Caller::new(name, move |request: &mut Request, for_| {
        request.bearer(&credential(who(&keys), for_.nsid, &[]))
    })
}

/// a minimal lexicon for a route that has no lexicon file
fn query(id: &str, params: Value) -> Value {
    let required: Vec<_> = params.as_object().unwrap().keys().cloned().collect();
    json!({
        "lexicon": 1,
        "id": id,
        "defs": { "main": {
            "type": "query",
            "parameters": { "type": "params", "required": required, "properties": params },
        } },
    })
}

fn did_param() -> Value {
    json!({ "type": "string", "format": "did" })
}

fn probe_repo_name(did: &str) -> &'static str {
    match did {
        PRIVATE => "Shell-Cove",
        TWIN => "Shell-Dune",
        OWN => "Moss-Den",
        PUBLIC => "kelp-forest",
        _ => "no-such-repo",
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_repo_answers_like_a_missing_one_on_every_route() {
    check_routes(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unclaimed_snapshot_answers_like_a_missing_repo_on_every_route() {
    check_routes(false).await;
}

async fn check_routes(claimed: bool) {
    let w = leaky(claimed).await;
    // the routes about a user are only scanned for canaries, which says nothing if they're empty
    for route in ["listRepos", "countRepos"] {
        let url = format!("{}/xrpc/org.tangled.repo.{route}?subject={OWNER}", w.base);
        let body = reqwest::get(url).await.unwrap().text().await.unwrap();
        assert!(
            body.contains(PUBLIC) || body.contains(r#""count":1"#),
            "{route} {body}"
        );
    }

    let lexicons = Lexicons::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../lexicons"));
    let pool = Pool {
        private: PRIVATE.to_owned(),
        own: Some(OWN.to_owned()),
        public: PUBLIC.to_owned(),
        made_up: UNKNOWN.to_owned(),
        twin: TWIN.to_owned(),
        user: Some(OWNER.to_owned()),
    };
    let uri = json!({ "type": "string", "format": "at-uri" });
    let owner = member(&w.keys, "the owner", |k| &k.owner);
    let mut service = Service::new(&w.base, lexicons, pool, owner, w.served.clone())
        .member(member(&w.keys, "a collaborator", |k| &k.helper));
    if !claimed {
        service = service.unclaimed();
    }
    let upstreams = w.upstreams.clone();
    for caller in callers(&w.keys).into_iter().chain(viewers(&w.keys)) {
        service = service.caller(caller);
    }
    for canary in [
        "Shell-Cove",
        "shell-cove",
        "tide pools",
        "knot.oyster.cafe",
        HERMIT,
        PRIVATE_LANGUAGE,
    ]
    .iter()
    .chain(GIT)
    {
        service = service.canary(canary);
    }
    if claimed {
        service = service.canary(HELPER);
    }
    let published = "the record is public on the author's pds, the web is what keeps people from \
                     writing these for private repos, and it goes away when private repos move \
                     to atproto spaces with subscriptions";
    for nsid in [
        "org.tangled.feed.listStarsBy",
        "org.tangled.feed.listReactionsBy",
        "org.tangled.feed.listCommentsBy",
    ] {
        service = service.published(nsid, published);
    }
    let notice =
        "a notice answers {} whatever space it names, mirror_notices.rs checks who may send one";
    for nsid in [
        "org.tangled.space.notifyWrite",
        "org.tangled.space.notifySpaceDeleted",
        "org.tangled.knot.notifyLeaseGranted",
        "org.tangled.knot.notifyLeaseLapsed",
    ] {
        service = service.nothing_private(nsid, notice);
    }
    let report = service
        .names(|did| probe_repo_name(did).to_owned())
        .lexicon(query("org.tangled.track.getTicket", json!({ "uri": uri })))
        .lexicon(query(
            "org.tangled.track.getTickets",
            json!({ "uris": { "type": "array", "items": uri } }),
        ))
        .lexicon(query("org.tangled.bobbin.getCoverage", json!({})))
        .lexicon(query(
            "org.tangled.feed.subscription.getForActor",
            json!({ "subject": { "type": "string" }, "actor": did_param() }),
        ))
        .lexicon(query(
            "blue.microcosm.identity.resolveMiniDoc",
            json!({ "identifier": { "type": "string", "format": "at-identifier" } }),
        ))
        .lexicon(query(
            "sh.tangled.git.temp2.getBlob",
            json!({ "repo": did_param(), "ref": { "type": "string" }, "path": { "type": "string" } }),
        ))
        .lexicon(query(
            "sh.tangled.git.temp.formatPatch",
            json!({ "repo": did_param(), "from": { "type": "string" }, "to": { "type": "string" } }),
        ))
        .slot("org.tangled.repo.getRepo#repo", "at://{repo}/org.tangled.repo.manifest/self")
        .slot("org.tangled.repo.getRepos#repos", "at://{repo}/org.tangled.repo.manifest/self")
        .list("repos", 2)
        .list("dids", 2)
        .user("org.tangled.repo.getRepoByName#owner")
        .slot("org.tangled.repo.getRepoByName#name", "{name}")
        .user("org.tangled.temp.repo.getRepoByName#owner")
        .slot("org.tangled.temp.repo.getRepoByName#name", "{name}")
        .user("org.tangled.temp.repo.getRepoView#owner")
        .slot("org.tangled.temp.repo.getRepoView#name", "{name}")
        // each member gets their own viewer block, and
        // `the_repo_view_of_a_private_repo_is_each_members_own` checks who gets which
        .omit("org.tangled.temp.repo.getRepoView#viewer")
        .slot("org.tangled.actor.getProfile#actor", "at://{user}/sh.tangled.actor.profile/self")
        .slot("org.tangled.actor.getProfiles#actors", "at://{user}/sh.tangled.actor.profile/self")
        .slot("uri", "at://{repo}/org.tangled.track.ticket/i1")
        .slot("uris", "at://{repo}/org.tangled.track.ticket/i1")
        .slot("ticket", "at://{repo}/org.tangled.track.ticket/p1")
        .slot("org.tangled.feed.listStars#subject", "{repo}")
        .slot("org.tangled.feed.countStars#subject", "{repo}")
        .slot("org.tangled.feed.getStar#subject", "{repo}")
        .user("org.tangled.feed.getStar#actor")
        .slot("org.tangled.feed.listComments#subject", "at://{repo}/org.tangled.track.ticket/i1")
        .slot("org.tangled.feed.countComments#subject", "at://{repo}/org.tangled.track.ticket/i1")
        .slot("org.tangled.feed.listReactions#subject", "at://{repo}/org.tangled.track.ticket/i1")
        .slot("org.tangled.feed.countReactions#subject", "at://{repo}/org.tangled.track.ticket/i1")
        .slot("org.tangled.label.listDefinitions#subject", "{repo}")
        .slot("org.tangled.label.countDefinitions#subject", "{repo}")
        .slot("org.tangled.repo.listArtifacts#subject", "{repo}")
        .slot("org.tangled.repo.countArtifacts#subject", "{repo}")
        .slot("org.tangled.temp.notification.listRecipients#subject", "{repo}")
        .slot("org.tangled.feed.subscription.getForActor#subject", "{repo}")
        .slot("org.tangled.feed.subscription.getForActor#actor", FAN)
        .slot("org.tangled.string.listStrings#subject", "{user}")
        .slot("org.tangled.string.countStrings#subject", "{user}")
        .slot("org.tangled.string.getString#uri", "at://{user}/sh.tangled.string/3kstr")
        .slot("publicKey", "at://{user}/sh.tangled.publicKey/3kkey")
        .omit("author")
        .user("org.tangled.repo.listRepos#subject")
        .user("org.tangled.repo.countRepos#subject")
        .user("actor")
        .user("viewer")
        .user("actors")
        .user("identifier")
        .slot("org.tangled.temp.identity.resolveActor#name", "{name}")
        .user("org.tangled.graph.listFollows#subject")
        .user("org.tangled.graph.countFollows#subject")
        .user("org.tangled.graph.getFollow#subject")
        .user("org.tangled.publicKey.listKeys#subject")
        .user("org.tangled.publicKey.countKeys#subject")
        .user("org.tangled.feed.listStarsBy#subject")
        .user("org.tangled.feed.countStarsBy#subject")
        .user("org.tangled.feed.listReactionsBy#subject")
        .user("org.tangled.feed.countReactionsBy#subject")
        .user("org.tangled.graph.listFollowsBy#subject")
        .user("org.tangled.graph.countFollowsBy#subject")
        .user("org.tangled.repo.listCollaboratorInvitesBy#subject")
        .user("org.tangled.repo.listArtifactsBy#subject")
        .user("org.tangled.repo.countArtifactsBy#subject")
        .user("org.tangled.repo.listCollaboratorsBy#subject")
        .user("org.tangled.repo.countCollaboratorsBy#subject")
        .user("org.tangled.feed.listCommentsBy#subject")
        .user("org.tangled.feed.countCommentsBy#subject")
        .value("org.tangled.space.confirmNotify#token", json!("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"))
        .value("org.tangled.space.confirmNotify#challenge", json!("BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA"))
        .value("q", json!("tide"))
        .value("ref", json!("main"))
        .value("path", json!("README.md"))
        .value("prefix", json!("shell"))
        .value("tag", json!("v1"))
        .value("org.tangled.temp.git.getBranch#name", json!("main"))
        .value("from", json!(COMMIT))
        .value("to", json!(COMMIT))
        .value("base", json!(COMMIT))
        .value("head", json!(COMMIT))
        .value("baseCommit", json!(COMMIT))
        .value("headCommit", json!(COMMIT))
        .value("baseCommit1", json!(COMMIT))
        .value("baseCommit2", json!(COMMIT))
        .value("headCommit1", json!(COMMIT))
        .value("headCommit2", json!(COMMIT))
        .value("targetCommit", json!(COMMIT))
        .value("sourceCommit", json!(COMMIT))
        .value("target.commit", json!(COMMIT))
        .value("source.commit", json!(COMMIT))
        .value("branch", json!("main"))
        .value("org.tangled.temp.git.deleteBranch#branch", json!("feature"))
        .value("style", json!("merge"))
        .value("rev", json!("3jzfcijpj2z2a"))
        .value("ops", json!([]))
        .value("blocks", json!({ "$bytes": "" }))
        .variant(
            "org.tangled.temp.identity.resolveActor",
            "by repo did",
            |request| {
                let name = request.query.iter().find(|(key, _)| key == "name").unwrap().1.as_str();
                let did = [PRIVATE, TWIN, OWN, PUBLIC].into_iter().find(|did| probe_repo_name(did) == name).unwrap_or(UNKNOWN);
                let mut asked = request.clone();
                asked.query.retain(|(key, _)| key != "identifier" && key != "name");
                with_param(&asked, "identifier", did)
            },
        )
        .variant(
            "org.tangled.search.query",
            "with a private language filter",
            |request| {
                let mut asked = request.clone();
                asked.query.retain(|(key, _)| key != "q");
                with_param(&asked, "q", &format!("language:{PRIVATE_LANGUAGE}"))
            },
        )
        .variant(
            "org.tangled.search.query",
            "past the last page",
            |request| with_param(request, "offset", "10000"),
        )
        .variant(
            "org.tangled.search.query",
            "with a cursor relevance can't take",
            |request| {
                let uri = AtUri::new_owned(format!("at://{OWNER}/org.tangled.track.ticket/i1"));
                let key = SearchKey { created_at: 0, uri: uri.unwrap() };
                with_param(request, "cursor", &key.encode_token())
            },
        )
        .variant(
            "org.tangled.repo.listCollaboratorsBy",
            "of a collaborator on the private repo",
            |request| with_subject(request, HELPER),
        )
        .variant(
            "org.tangled.repo.listCollaboratorsBy",
            "of one removed from it",
            |request| with_subject(request, FORMER),
        )
        .nothing_private(
            "org.tangled.temp.git.syncFork",
            "a private repo can't be forked",
        )
        .skip(
            "org.tangled.temp.search.searchCode",
            "code search is a separate service this world doesn't run",
        )
        .wrapper(ENRICH, |inner| Request {
            nsid: ENRICH.to_owned(),
            method: Method::Post,
            query: Vec::new(),
            body: Some(enriched(&inner.nsid, inner.query.iter().cloned())),
            headers: Vec::new(),
        })
        .skip(
            "org.tangled.foster.unmarkLiarAccount",
            "names no repo, hydrant checks the caller",
        )
        .skip(
            "com.bad-example.pocket.getPreferences",
            "the caller's own preferences at the pocket service, names no repo",
        )
        .skip(
            "com.bad-example.pocket.putPreferences",
            "the caller's own preferences at the pocket service, names no repo",
        )
        .skip(
            "com.bad-example.pocket.getRecord",
            "the caller's own records at the pocket service, names no repo",
        )
        .skip(
            "com.bad-example.pocket.putRecord",
            "the caller's own records at the pocket service, names no repo",
        )
        .skip(
            "com.bad-example.pocket.deleteRecord",
            "the caller's own records at the pocket service, names no repo",
        )
        .footprint(move || {
            let footprint: Footprint = upstreams
                .iter()
                .map(|(name, count)| (name.to_string(), count.load(Ordering::Relaxed)))
                .collect();
            async move { footprint }
        })
        .check()
        .await;
    let requests = w.slingshot.received_requests().await.unwrap();
    let private: Vec<_> = requests
        .iter()
        .filter(|request| {
            request
                .url
                .query_pairs()
                .any(|(key, value)| key == "repo" && matches!(value.as_ref(), PRIVATE | OWN))
        })
        .map(|request| &request.url)
        .collect();
    assert!(
        private.is_empty(),
        "slingshot received private lookups: {private:?}"
    );
    let requests = w.hydrant.received_requests().await.unwrap();
    let private: Vec<_> = requests
        .iter()
        .filter(|request| {
            request.url.path() == "/xrpc/com.atproto.repo.describeRepo"
                && request
                    .url
                    .query_pairs()
                    .any(|(_, value)| matches!(value.as_ref(), PRIVATE | OWN))
        })
        .map(|request| &request.url)
        .collect();
    assert!(
        private.is_empty(),
        "hydrant was asked where private repos live: {private:?}"
    );
    report.assert_clean();
}
