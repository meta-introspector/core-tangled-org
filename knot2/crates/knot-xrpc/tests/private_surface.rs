mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{Request, StatusCode, header};
use k256::ecdsa::SigningKey;
use serde_json::json;
use tower::ServiceExt;

use knot_acl::{Admitted, Viewer as AclViewer, read_grant};
use knot_atproto::ServiceJwt;
use knot_index::Resolved;
use knot_lfs::{ClaimedSize, LfsOid, LfsStore, Pool};
use knot_pack::HandleResolver;
use knot_types::{AccountDid, Handle, Indexers, Oid, RepoDid, ServiceDid, UnixSeconds, Visibility};
use knot_xrpc::links::LINKABLE;
use knot_xrpc::{ROUTES, RouteKind, RouteSpec};
use service_jwt::link::{self, Link};

use common::{
    Answer, NO_DATE, World, answer_from, asked_as_missing, commit_file, declared, enable_chain,
    ghost, name_spindle, nsid, oneshot, owner, post_as, request, sh_git, sh_git_at,
};

const FETCH: &str = "org.tangled.git.uploadPack";
const PUSH: &str = "org.tangled.git.receivePack";
const TICKET: &str = "org.tangled.track.ticket";
const COMMENT: &str = "org.tangled.feed.comment";
const MARKUP: &str = "org.tangled.markup.markdown";
const CREATE_RECORD: &str = "com.atproto.repo.createRecord";
const NOT_A_ROUTE_LXM: &str = "org.tangled.knot.describeKnot";
const MEDIA: &[u8] = b"media that only members may fetch";
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89,
];
const HANDLE: &str = "olaren.dev";
const ELSEWHERE: &str = "did:plc:elsewhere";

fn account(did: &str) -> AccountDid {
    AccountDid::new(did).unwrap()
}

fn helper() -> AccountDid {
    account("did:plc:helper")
}

fn blocked() -> AccountDid {
    account("did:plc:blocked")
}

fn removed() -> AccountDid {
    account("did:plc:removed")
}

fn neighbour() -> AccountDid {
    account("did:plc:neighbour")
}

fn undeclared() -> AccountDid {
    account("did:web:deliberi.example")
}

fn wide() -> AccountDid {
    common::bobbin()
}

fn narrow() -> AccountDid {
    account("did:web:narrow.example")
}

fn ci() -> AccountDid {
    account("did:web:ci.example")
}

fn at(seconds: i64) -> UnixSeconds {
    UnixSeconds::new(seconds)
}

fn every_read_lxm() -> Vec<&'static str> {
    let mut lxms: BTreeSet<&'static str> = ROUTES
        .iter()
        .filter(|route| {
            matches!(
                route.kind,
                RouteKind::Read | RouteKind::Git | RouteKind::Lfs
            )
        })
        .filter_map(|route| route.lxm)
        .collect();
    lxms.extend([FETCH, PUSH]);
    lxms.into_iter().collect()
}

fn every_write_lxm() -> Vec<&'static str> {
    ROUTES
        .iter()
        .filter(|route| route.kind == RouteKind::Write)
        .filter_map(|route| route.lxm)
        .collect()
}

fn indexers() -> Indexers {
    let mut allowed = every_read_lxm();
    allowed.extend(every_write_lxm());
    Indexers::new(vec![
        declared(wide().as_str(), &allowed),
        declared(narrow().as_str(), &[NOT_A_ROUTE_LXM]),
    ])
    .unwrap()
}

struct FakeHandles;

impl HandleResolver for FakeHandles {
    fn resolve(
        &self,
        handle: Handle,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<AccountDid>> + Send + '_>> {
        Box::pin(async move { (handle.as_str() == HANDLE).then(owner) })
    }
}

fn lease_every_indexer(rig: &Rig) {
    let now = rig.world.state.now();
    for indexer in rig.world.state.indexers.iter() {
        rig.world
            .state
            .index
            .refresh_lease(&rig.hidden.did, indexer.did(), now);
    }
}

fn router_for(world: &World) -> Router {
    let (write_routes, advertisement) = knot_pack::edge_routes(knot_pack::EdgeConfig {
        receive: Some(knot_xrpc::receive_advertiser(Arc::clone(&world.state))),
        authenticator: Some(knot_xrpc::read_authenticator(Arc::clone(&world.state))),
        handle_resolver: Some(Arc::new(FakeHandles)),
        ..knot_pack::EdgeConfig::serving(
            knot_acl::Repos::new(world.layout.clone()),
            knot_pack::index_resolver(Arc::clone(&world.state.index)),
            Arc::new(knot_runtime::SystemClock),
        )
    });
    write_routes
        .merge(advertisement.into_router())
        .merge(world.router.clone())
        .layer(axum::middleware::from_fn(
            |mut request: axum::extract::Request, next: axum::middleware::Next| async move {
                if request.extensions().get::<knot_pack::EarlyData>().is_none() {
                    request.extensions_mut().insert(knot_pack::EarlyData::No);
                }
                next.run(request).await
            },
        ))
}

fn jwt(lxm: &str, issuer: &AccountDid, audience: &str, expires: i64) -> String {
    static NONCE: AtomicU64 = AtomicU64::new(0);
    let claims = json!({
        "iss": issuer.as_str(),
        "aud": audience,
        "exp": expires,
        "iat": expires - 2,
        "jti": format!("surface-{}", NONCE.fetch_add(1, Ordering::SeqCst)),
        "lxm": lxm,
    });
    let key = SigningKey::from_bytes(&[9u8; 32].into()).unwrap();
    format!("Bearer {}", service_jwt::sign(&key, "JWT", &claims))
}

fn knot_audience() -> String {
    common::knot_service_did().to_string()
}

// the clock starts at 1_000 seconds so one is still live and the other long expired
const LIVE: i64 = 1_001;
const EXPIRED: i64 = 500;

#[derive(Clone)]
struct Facts {
    head: String,
    first: String,
    ticket: String,
    ticket_cid: String,
    blob: String,
    object: String,
}

struct Site {
    did: RepoDid,
    name: &'static str,
    facts: Facts,
    _work: tempfile::TempDir,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Depth {
    Bare,
    Rich,
}

async fn site(
    world: &World,
    name: &'static str,
    visibility: Visibility,
    depth: Depth,
    loaded: bool,
) -> Site {
    let did = RepoDid::new(format!("did:plc:{name}fixture")).unwrap();
    world.layout.create(&did).unwrap();
    world.register_as(
        &did,
        &knot_types::RepoName::new(name).unwrap(),
        &knot_types::RepoRkey::new(name).unwrap(),
        visibility,
    );
    if loaded {
        world.state.index.ensure_collaborators(&did).unwrap();
    }
    if visibility == Visibility::Private {
        world.list_default_indexers(&did);
    }
    let work = tempfile::tempdir().unwrap();
    let dir = work.path();
    sh_git(dir, &["init", "-q", "-b", "main"]);
    commit_file(
        dir,
        "README.md",
        b"# vault\n",
        "first",
        "2026-06-01T12:30:00+02:00",
    );
    commit_file(
        dir,
        "src/main.rs",
        b"fn main() {}\n",
        "add main",
        "2026-06-01T12:31:00+02:00",
    );
    commit_file(
        dir,
        "logo.png",
        b"\x89PNG\r\n\x1a\n0000binarybytes\x00\x01",
        "add logo",
        "2026-06-01T12:32:00+02:00",
    );
    sh_git_at(
        dir,
        "2026-06-01T12:32:30+02:00",
        &["tag", "-a", "v1.0.0", "-m", "release one"],
    );
    sh_git(dir, &["branch", "feature"]);
    commit_file(
        dir,
        "README.md",
        b"# vault\n\nmore\n",
        "update readme",
        "2026-06-01T12:33:00+02:00",
    );
    let bare = world.layout.repo_path(&did).unwrap();
    sh_git(
        dir,
        &[
            "push",
            "-q",
            "--tags",
            bare.to_str().unwrap(),
            "main",
            "feature",
        ],
    );
    sh_git(&bare, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let rev = |spec: &str| sh_git(dir, &["rev-parse", spec]).trim().to_string();
    let mut facts = Facts {
        head: rev("HEAD"),
        first: rev("HEAD~3"),
        ticket: "3jzfcijpj2z2a".to_string(),
        ticket_cid: String::new(),
        blob: String::new(),
        object: LfsOid::from_digest(knot_types::Sha256Digest::hash(MEDIA)).to_string(),
    };
    if depth == Depth::Rich {
        enrich(world, &did, &mut facts).await;
    }
    Site {
        did,
        name,
        facts,
        _work: work,
    }
}

async fn enrich(world: &World, did: &RepoDid, facts: &mut Facts) {
    let audience = ServiceDid::new(did.as_str()).unwrap();
    enable_chain(world, did);
    let upload = Request::post("/xrpc/com.atproto.repo.uploadBlob")
        .header(
            header::AUTHORIZATION,
            jwt("com.atproto.repo.uploadBlob", &owner(), did.as_str(), LIVE),
        )
        .header(header::CONTENT_TYPE, "image/png")
        .body(Body::from(PNG.to_vec()))
        .unwrap();
    let uploaded = world.router.clone().oneshot(upload).await.unwrap();
    assert_eq!(uploaded.status(), StatusCode::OK);
    let uploaded: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(uploaded.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    facts.blob = uploaded["blob"]["ref"]["$link"]
        .as_str()
        .unwrap()
        .to_string();

    let (status, ticket) = post_as(
        world,
        &nsid(CREATE_RECORD),
        &owner(),
        &audience,
        json!({
            "repo": did,
            "collection": TICKET,
            "record": {
                "$type": TICKET,
                "repo": did,
                "title": "kelp with a picture",
                "body": {
                    "$type": MARKUP,
                    "text": "a forest",
                    "blobs": [{
                        "$type": "org.tangled.markup.embed.image",
                        "image": uploaded["blob"],
                    }],
                },
                "state": "open",
                "createdAt": "2026-09-30T00:00:00Z",
            },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{ticket}");
    let ticket_rkey = common::rkey_of(&ticket);
    facts.ticket = ticket_rkey.to_string();
    facts.ticket_cid = ticket["cid"].as_str().unwrap().to_string();

    let (status, comment) = post_as(
        world,
        &nsid(CREATE_RECORD),
        &owner(),
        &audience,
        json!({
            "repo": did,
            "collection": COMMENT,
            "record": {
                "$type": COMMENT,
                "subject": { "uri": ticket["uri"], "cid": ticket["cid"] },
                "body": { "$type": MARKUP, "text": "pretty" },
                "createdAt": "2026-09-30T00:00:01Z",
            },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{comment}");

    common::create_patch(
        world,
        did,
        &ticket_rkey,
        &Oid::from_hex(&facts.first).unwrap(),
        &Oid::from_hex(&facts.head).unwrap(),
    )
    .await;

    let oid = LfsOid::from_digest(knot_types::Sha256Digest::hash(MEDIA));
    world
        .lfs
        .put(
            Pool::Lfs,
            did,
            &oid,
            ClaimedSize::new(MEDIA.len() as u64),
            &mut &MEDIA[..],
        )
        .unwrap();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Full,
    Warming,
    CollaboratorsUnloaded,
}

struct Rig {
    world: World,
    router: Router,
    hidden: Site,
    open: Site,
}

async fn rig(mode: Mode, depth: Depth) -> Rig {
    let world = match mode {
        Mode::Warming => World::warming(),
        _ => World::declaring_with_operator(indexers()),
    };
    let full = mode == Mode::Full;
    let hidden = site(&world, "vault", Visibility::Private, depth, full).await;
    let open = site(&world, "daisy", Visibility::Public, depth, full).await;
    if full {
        world.add_collaborator(&hidden.did, &helper(), &owner(), at(1_000));
        world.add_collaborator(&hidden.did, &blocked(), &owner(), at(1_000));
        world.ban(&blocked(), at(1_001));
        world.add_collaborator(&hidden.did, &removed(), &owner(), at(1_000));
        world.remove_collaborator(&hidden.did, &removed(), at(1_001));
        let attic = site(&world, "attic", Visibility::Private, Depth::Bare, true).await;
        world.add_collaborator(&attic.did, &neighbour(), &owner(), at(1_000));
        name_spindle(&world, &attic.did, Some(&ci()));
        world
            .state
            .index
            .refresh_lease(&attic.did, &ServiceDid::from(wide()), world.state.now());
        let _ = world.state.index.take_unsaved_leases(world.state.now());
        drop(attic);
    }
    if mode == Mode::CollaboratorsUnloaded {
        world.state.index.rebuild().unwrap();
    }
    let router = router_for(&world);
    Rig {
        world,
        router,
        hidden,
        open,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Viewer {
    Anonymous,
    GarbageToken,
    WrongMethodToken,
    ExpiredToken,
    WrongAudienceToken,
    AnotherReposAudience,
    Stranger,
    StrangerWithRepoAudience,
    BlockedCollaborator,
    RemovedCollaborator,
    UndeclaredService,
    IndexerWithoutLease,
    IndexerWithLeaseButMethodNotListed,
    OtherReposSpindle,
    MemberOfAnotherPrivateRepo,
    KnotAdmin,
    BlockedCollaboratorWithRepoAudience,
    RepoTokenForAnotherRepo,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    NoLease,
    Leased,
}

impl Viewer {
    fn all(phase: Phase, mode: Mode) -> Vec<Viewer> {
        use Viewer::*;
        let basic = [
            Anonymous,
            GarbageToken,
            WrongMethodToken,
            ExpiredToken,
            WrongAudienceToken,
            AnotherReposAudience,
            Stranger,
            StrangerWithRepoAudience,
            UndeclaredService,
        ];
        let seeded = [
            BlockedCollaborator,
            RemovedCollaborator,
            IndexerWithLeaseButMethodNotListed,
            OtherReposSpindle,
            MemberOfAnotherPrivateRepo,
            KnotAdmin,
            BlockedCollaboratorWithRepoAudience,
            RepoTokenForAnotherRepo,
        ];
        let mut viewers = basic.to_vec();
        if mode == Mode::Full {
            viewers.extend(seeded);
        }
        if phase == Phase::NoLease && mode != Mode::Warming {
            viewers.push(IndexerWithoutLease);
        }
        viewers
    }

    fn token(self, lxm: &str, target: &str) -> Option<String> {
        let knot = knot_audience();
        let as_account = |who: &AccountDid| Some(jwt(lxm, who, &knot, LIVE));
        match self {
            Viewer::Anonymous => None,
            Viewer::GarbageToken => Some("Bearer not.a.token".to_string()),
            Viewer::WrongMethodToken => Some(jwt(NOT_A_ROUTE_LXM, &owner(), &knot, LIVE)),
            Viewer::ExpiredToken => Some(jwt(lxm, &owner(), &knot, EXPIRED)),
            Viewer::WrongAudienceToken => {
                Some(jwt(lxm, &owner(), "did:web:elsewhere.example", LIVE))
            }
            Viewer::AnotherReposAudience => Some(jwt(lxm, &owner(), ELSEWHERE, LIVE)),
            Viewer::Stranger => as_account(&common::stranger()),
            Viewer::StrangerWithRepoAudience => Some(jwt(lxm, &common::stranger(), target, LIVE)),
            Viewer::BlockedCollaborator => as_account(&blocked()),
            Viewer::RemovedCollaborator => as_account(&removed()),
            Viewer::UndeclaredService => as_account(&undeclared()),
            Viewer::IndexerWithoutLease => as_account(&wide()),
            Viewer::IndexerWithLeaseButMethodNotListed => as_account(&narrow()),
            Viewer::OtherReposSpindle => as_account(&ci()),
            Viewer::MemberOfAnotherPrivateRepo => as_account(&neighbour()),
            Viewer::KnotAdmin => as_account(&common::fencer()),
            Viewer::BlockedCollaboratorWithRepoAudience => Some(jwt(lxm, &blocked(), target, LIVE)),
            Viewer::RepoTokenForAnotherRepo => {
                Some(jwt(lxm, &account("did:plc:atticfixture"), target, LIVE))
            }
        }
    }

    fn missing_answer(self, by_path: bool) -> &'static [StatusCode] {
        match self {
            Viewer::Anonymous => &[StatusCode::UNAUTHORIZED, StatusCode::NOT_FOUND],
            _ if self.skips_the_knot() && by_path => &[StatusCode::UNAUTHORIZED],
            Viewer::GarbageToken
            | Viewer::WrongMethodToken
            | Viewer::ExpiredToken
            | Viewer::WrongAudienceToken
            | Viewer::AnotherReposAudience => &[StatusCode::UNAUTHORIZED],
            _ => &[StatusCode::NOT_FOUND],
        }
    }

    // owner/name urls only take tokens addressed to the knot
    fn skips_the_knot(self) -> bool {
        matches!(
            self,
            Viewer::WrongAudienceToken
                | Viewer::AnotherReposAudience
                | Viewer::StrangerWithRepoAudience
                | Viewer::BlockedCollaboratorWithRepoAudience
                | Viewer::RepoTokenForAnotherRepo
        )
    }
}

#[derive(Clone)]
struct Probe {
    label: String,
    method: &'static str,
    path: String,
    query: Vec<(String, String)>,
    body: Vec<u8>,
    content_type: Option<&'static str>,
    control: bool,
}

struct Form {
    label: &'static str,
    owner: String,
    name_suffix: &'static str,
    trailing_slash: bool,
}

struct Target {
    did: String,
    name: String,
}

impl Target {
    fn of(did: &RepoDid, name: &str, suffix: &str) -> Self {
        Self {
            did: did.to_string(),
            name: format!("{name}{suffix}"),
        }
    }

    fn swaps(&self) -> [(&str, &str); 2] {
        [(&self.did, "<repo>"), (&self.name, "<name>")]
    }
}

impl Probe {
    fn uri(&self, form: &Form, target: &Target) -> String {
        let path = self
            .path
            .replace("{owner}", &form.owner)
            .replace("{did}", &target.did)
            .replace("{name}", &target.name);
        let path = if form.trailing_slash {
            format!("{path}/")
        } else {
            path
        };
        if self.query.is_empty() {
            return path;
        }
        let query: Vec<String> = self
            .query
            .iter()
            .map(|(key, value)| {
                let value = value.replace("{did}", &target.did);
                format!("{key}={}", common::percent_encode(&value))
            })
            .collect();
        format!("{path}?{}", query.join("&"))
    }
}

fn forms_of(route: &RouteSpec) -> Vec<Form> {
    let owner_did = owner().to_string();
    if !route.path.contains("{name}") {
        return vec![Form {
            label: "as is",
            owner: owner_did,
            name_suffix: "",
            trailing_slash: false,
        }];
    }
    let form = |label, owner: &str, name_suffix, trailing_slash| Form {
        label,
        owner: owner.to_string(),
        name_suffix,
        trailing_slash,
    };
    vec![
        form("owner did", &owner_did, "", false),
        form("owner handle", HANDLE, "", false),
        form(".git suffix", &owner_did, ".git", false),
        form("trailing slash", &owner_did, "", true),
    ]
}

fn readable_forms(route: &RouteSpec) -> Vec<Form> {
    forms_of(route)
        .into_iter()
        .filter(|form| {
            let lfs_by_handle = route.kind == RouteKind::Lfs && form.label == "owner handle";
            !(form.trailing_slash || lfs_by_handle)
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn base_query(nsid: &str, facts: &Facts) -> Vec<(String, String)> {
    let ticket_uri = format!("at://{{did}}/{TICKET}/{}", facts.ticket);
    match nsid.rsplit('.').next().unwrap() {
        "getTree" => pairs(&[("repo", "{did}"), ("ref", "main"), ("path", "src")]),
        "listCommits" => pairs(&[("repo", "{did}"), ("ref", "main"), ("limit", "2")]),
        "getBranch" => pairs(&[("repo", "{did}"), ("name", "main")]),
        "getTag" => pairs(&[("repo", "{did}"), ("tag", "v1.0.0")]),
        "getBlob" if nsid.starts_with("org.") => {
            pairs(&[("repo", "{did}"), ("ref", "main"), ("path", "README.md")])
        }
        "getEntry" => pairs(&[("repo", "{did}"), ("ref", "main"), ("path", "src/main.rs")]),
        "getBlame" => pairs(&[("repo", "{did}"), ("ref", "main"), ("path", "README.md")]),
        "getDiff" => pairs(&[
            ("repo", "{did}"),
            ("base", facts.first.as_str()),
            ("head", facts.head.as_str()),
        ]),
        "getArchive" => pairs(&[
            ("repo", "{did}"),
            ("ref", "main"),
            ("format", "tar.gz"),
            ("prefix", "vault"),
        ]),
        "listLanguages" => pairs(&[("repo", "{did}"), ("ref", "main")]),
        "getRecord" if nsid.starts_with("com.atproto.sync") => pairs(&[
            ("did", "{did}"),
            ("collection", TICKET),
            ("rkey", facts.ticket.as_str()),
        ]),
        "getRecord" => pairs(&[
            ("repo", "{did}"),
            ("collection", TICKET),
            ("rkey", facts.ticket.as_str()),
        ]),
        "getBlocks" => pairs(&[("did", "{did}"), ("cids", facts.blob.as_str())]),
        "listRecords" => pairs(&[("repo", "{did}"), ("collection", TICKET)]),
        "getBlob" => pairs(&[("did", "{did}"), ("cid", facts.blob.as_str())]),
        "listRecordVersions" => pairs(&[("uri", ticket_uri.as_str())]),
        "listRepoOps" => pairs(&[("space", "{did}")]),
        "getRepo" | "getLatestCommit" | "getRepoStatus" | "listBlobs" => pairs(&[("did", "{did}")]),
        _ => pairs(&[("repo", "{did}")]),
    }
}

fn get_probes(route: &RouteSpec, facts: &Facts) -> Vec<Probe> {
    let nsid = route.lxm.unwrap();
    let base = base_query(nsid, facts);
    let anchors = ["repo", "did", "space"];
    let probe = |label: String, query: Vec<(String, String)>, control: bool| Probe {
        label,
        method: "GET",
        path: route.path.to_string(),
        query,
        body: Vec::new(),
        content_type: None,
        control,
    };
    let mut probes = vec![probe("valid".to_string(), base.clone(), true)];
    for (index, (key, _)) in base.iter().enumerate() {
        if anchors.contains(&key.as_str()) {
            continue;
        }
        let mut without = base.clone();
        without.remove(index);
        probes.push(probe(format!("{key} missing"), without, false));
        for junk in ["nope", "../../etc/passwd", "", "\u{0}\u{7f}"] {
            let mut query = base.clone();
            query[index].1 = junk.to_string();
            probes.push(probe(format!("{key}={junk:?}"), query, false));
        }
    }
    for (key, value) in [
        ("limit", "0"),
        ("limit", "999999999"),
        ("cursor", "\u{ff}bad-cursor"),
    ] {
        let mut query = base.clone();
        query.retain(|(existing, _)| existing != key);
        query.push((key.to_string(), value.to_string()));
        probes.push(probe(format!("{key}={value:?}"), query, false));
    }
    probes
}

fn pkt(line: &str) -> Vec<u8> {
    format!("{:04x}{line}", line.len() + 4).into_bytes()
}

fn git_probes(route: &RouteSpec, facts: &Facts) -> Vec<Probe> {
    let path = route.path.replace("{did}", "{owner}");
    let path = if route.path.contains("{name}") {
        path
    } else {
        route.path.to_string()
    };
    let probe = |label: &str,
                 query: Vec<(String, String)>,
                 body: Vec<u8>,
                 content_type: Option<&'static str>,
                 control: bool| Probe {
        label: label.to_string(),
        method: route.method,
        path: path.clone(),
        query,
        body,
        content_type,
        control,
    };
    if route.path.ends_with("/info/refs") {
        return vec![
            probe(
                "fetch advert",
                pairs(&[("service", "git-upload-pack")]),
                vec![],
                None,
                true,
            ),
            probe(
                "push advert",
                pairs(&[("service", "git-receive-pack")]),
                vec![],
                None,
                false,
            ),
            probe("no service", vec![], vec![], None, false),
            probe(
                "bogus service",
                pairs(&[("service", "git-bogus")]),
                vec![],
                None,
                false,
            ),
        ];
    }
    let mut want = pkt(&format!("want {}\n", facts.head));
    want.extend_from_slice(b"0000");
    want.extend_from_slice(b"0009done\n");
    let (valid, content_type): (Vec<u8>, &'static str) = if route.path.ends_with("/git-upload-pack")
    {
        (want, "application/x-git-upload-pack-request")
    } else if route.path.ends_with("/git-upload-archive") {
        (
            pkt("argument --format=tar\n"),
            "application/x-git-upload-archive-request",
        )
    } else {
        (Vec::new(), "application/x-git-receive-pack-request")
    };
    let control = route.path.ends_with("/git-upload-pack");
    vec![
        probe("valid", vec![], valid, Some(content_type), control),
        probe("empty", vec![], vec![], Some(content_type), false),
        probe(
            "garbage",
            vec![],
            b"zzzz not a pkt line".to_vec(),
            Some(content_type),
            false,
        ),
    ]
}

fn lfs_batch(operation: &str, oid: &str) -> Vec<u8> {
    json!({
        "operation": operation,
        "transfers": ["basic"],
        "objects": [{ "oid": oid, "size": MEDIA.len() }],
        "hash_algo": "sha256",
    })
    .to_string()
    .into_bytes()
}

fn lfs_probes(route: &RouteSpec, facts: &Facts) -> Vec<Probe> {
    let named = route.path.contains("{name}");
    let base = match named {
        true => route.path.replace("{did}", "{owner}"),
        false => route.path.to_string(),
    };
    let json_type = Some("application/vnd.git-lfs+json");
    let probe = |label: &str,
                 path: String,
                 body: Vec<u8>,
                 content_type: Option<&'static str>,
                 control: bool| Probe {
        label: label.to_string(),
        method: route.method,
        path,
        query: Vec::new(),
        body,
        content_type,
        control,
    };
    match (route.method, route.path.ends_with("/batch")) {
        ("POST", _) => vec![
            probe(
                "download",
                base.clone(),
                lfs_batch("download", &facts.object),
                json_type,
                true,
            ),
            probe(
                "upload",
                base.clone(),
                lfs_batch("upload", &facts.object),
                json_type,
                false,
            ),
            probe("not json", base.clone(), b"{".to_vec(), json_type, false),
            probe(
                "no objects",
                base,
                b"{\"operation\":\"download\"}".to_vec(),
                json_type,
                false,
            ),
        ],
        ("GET", _) => vec![
            probe(
                "valid",
                base.replace("{oid}", &facts.object),
                vec![],
                None,
                true,
            ),
            probe(
                "bad oid",
                base.replace("{oid}", "nothex"),
                vec![],
                None,
                false,
            ),
        ],
        _ => vec![
            probe(
                "valid",
                base.replace("{oid}", &facts.object),
                MEDIA.to_vec(),
                None,
                false,
            ),
            probe(
                "empty",
                base.replace("{oid}", &facts.object),
                vec![],
                None,
                false,
            ),
            probe(
                "bad oid",
                base.replace("{oid}", "nothex"),
                MEDIA.to_vec(),
                None,
                false,
            ),
        ],
    }
}

fn probes_of(route: &RouteSpec, facts: &Facts) -> Vec<Probe> {
    match route.kind {
        RouteKind::Read => get_probes(route, facts),
        RouteKind::Git => git_probes(route, facts),
        RouteKind::Lfs => lfs_probes(route, facts),
        other => panic!("{other:?} routes have no read probes"),
    }
}

fn next_peer() -> SocketAddr {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed) % 90_000;
    SocketAddr::new(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + n)), 4000)
}

async fn send(
    router: &Router,
    probe: &Probe,
    form: &Form,
    target: &Target,
    auth: Option<String>,
) -> Answer {
    let body = String::from_utf8_lossy(&probe.body).replace("{did}", &target.did);
    let mut request = request(
        probe.method,
        &probe.uri(form, target),
        auth.as_deref(),
        probe.content_type,
        body,
    );
    request.extensions_mut().insert(ConnectInfo(next_peer()));
    answer_from(router, request, &target.swaps(), NO_DATE).await
}

#[derive(Default)]
struct Tally {
    routes: BTreeSet<(&'static str, &'static str)>,
    compared: usize,
    viewers: BTreeSet<Viewer>,
    exact: usize,
    statuses: BTreeMap<StatusCode, usize>,
}

fn is_read_surface(route: &&RouteSpec) -> bool {
    matches!(
        route.kind,
        RouteKind::Read | RouteKind::Git | RouteKind::Lfs
    )
}

async fn sweep(rig: &Rig, phase: Phase, mode: Mode, tally: &mut Tally) {
    let hidden = &rig.hidden;
    for route in ROUTES.iter().filter(is_read_surface) {
        let lxm = route.lxm.unwrap();
        for probe in probes_of(route, &hidden.facts) {
            for form in forms_of(route) {
                let here = Target::of(&hidden.did, hidden.name, form.name_suffix);
                let missing = Target::of(&ghost(), "ghost", form.name_suffix);
                for viewer in Viewer::all(phase, mode) {
                    let by_path = route.path.contains("{name}");
                    let ask = |target: &Target| viewer.token(lxm, &target.did);
                    let private = send(&rig.router, &probe, &form, &here, ask(&here)).await;
                    let absent = send(&rig.router, &probe, &form, &missing, ask(&missing)).await;
                    let who = format!(
                        "{viewer:?} on {} {} ({}, {})",
                        route.method, route.path, probe.label, form.label
                    );
                    assert_ne!(private.0, StatusCode::OK, "{who}");
                    assert!(
                        private.0.is_client_error() || mode != Mode::Full,
                        "{who}: {private:?}"
                    );
                    // a listed indexer already knows the repo exists, its 401 leaks nothing
                    if viewer == Viewer::IndexerWithLeaseButMethodNotListed {
                        assert!(
                            private.0 == StatusCode::UNAUTHORIZED || private == absent,
                            "{who}: {private:?} vs a missing repo {absent:?}"
                        );
                    } else {
                        assert_eq!(private, absent, "{who} vs a missing repo");
                    }
                    if probe.label == "valid" || probe.label.starts_with("fetch advert") {
                        if mode == Mode::Full && !form.trailing_slash {
                            assert!(
                                viewer.missing_answer(by_path).contains(&absent.0)
                                    || (route.kind == RouteKind::Read
                                        && absent.0 == StatusCode::BAD_REQUEST)
                                    || (route.lxm == Some(PUSH)
                                        && absent.0 == StatusCode::UNAUTHORIZED),
                                "{who}: the missing repo answers {}",
                                absent.0
                            );
                        }
                        tally.exact += 1;
                    }
                    *tally.statuses.entry(absent.0).or_default() += 1;
                    tally.viewers.insert(viewer);
                    tally.compared += 1;
                    tally.routes.insert((route.method, route.path));
                }
            }
        }
    }
}

async fn control(
    rig: &Rig,
    who: &AccountDid,
    audience: Option<&str>,
    site: &Site,
) -> BTreeSet<(&'static str, &'static str)> {
    let mut answered = BTreeSet::new();
    let mut cached = BTreeSet::new();
    for route in ROUTES.iter().filter(is_read_surface) {
        let lxm = route.lxm.unwrap();
        for probe in probes_of(route, &site.facts)
            .into_iter()
            .filter(|probe| probe.control)
        {
            for form in readable_forms(route) {
                let target = Target::of(&site.did, site.name, form.name_suffix);
                let auth = audience.map(|audience| jwt(lxm, who, audience, LIVE));
                let answer = send(&rig.router, &probe, &form, &target, auth).await;
                assert_eq!(
                    answer.0,
                    StatusCode::OK,
                    "{who} on {} {} ({}, {}): {}",
                    route.method,
                    route.path,
                    probe.label,
                    form.label,
                    answer.2
                );
                if audience.is_some()
                    && !answer.1.iter().any(|(name, value)| {
                        name == "cache-control"
                            && value
                                .split(',')
                                .any(|directive| directive.trim() == "no-store")
                    })
                {
                    cached.insert((route.method, route.path));
                }
                answered.insert((route.method, route.path));
            }
        }
    }
    assert!(
        cached.is_empty(),
        "private responses without no-store: {cached:?}"
    );
    answered
}

fn the_controlled_surface() -> BTreeSet<(&'static str, &'static str)> {
    ROUTES
        .iter()
        .filter(is_read_surface)
        .filter(|route| {
            !route.path.ends_with("/git-receive-pack")
                && !route.path.ends_with("/git-upload-archive")
                && route.method != "PUT"
        })
        .map(|route| (route.method, route.path))
        .collect()
}

fn the_swept_surface() -> BTreeSet<(&'static str, &'static str)> {
    ROUTES
        .iter()
        .filter(is_read_surface)
        .map(|route| (route.method, route.path))
        .collect()
}

// skips `KnotAdmin` below because `RouteKind::Open` includes admin routes
fn open_probe(route: &RouteSpec) -> Probe {
    let post = route.method == "POST";
    Probe {
        label: "open".to_string(),
        method: route.method,
        path: route.path.to_string(),
        query: pairs(&[("repo", "{did}"), ("did", "{did}")]),
        body: match post {
            true => json!({ "repo": "{did}", "repoDid": "{did}", "did": "{did}" })
                .to_string()
                .into_bytes(),
            false => Vec::new(),
        },
        content_type: post.then_some("application/json"),
        control: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_open_route_answers_a_private_repo_like_a_missing_one() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let form = &forms_of(&ROUTES[0])[0];
    let here = Target::of(&rig.hidden.did, rig.hidden.name, "");
    let missing = Target::of(&ghost(), "ghost", "");
    let open: Vec<&RouteSpec> = ROUTES
        .iter()
        .filter(|route| route.kind == RouteKind::Open)
        .collect();
    for route in &open {
        let lxm = route
            .lxm
            .unwrap_or_else(|| route.path.trim_start_matches("/xrpc/"));
        let probe = open_probe(route);
        for viewer in Viewer::all(Phase::NoLease, Mode::Full) {
            if viewer == Viewer::KnotAdmin {
                continue;
            }
            let ask = |target: &Target| viewer.token(lxm, &target.did);
            let private = send(&rig.router, &probe, form, &here, ask(&here)).await;
            let absent = send(&rig.router, &probe, form, &missing, ask(&missing)).await;
            assert_eq!(
                private, absent,
                "{viewer:?} on {} {} vs a missing repo",
                route.method, route.path
            );
        }
    }
    assert!(open.len() >= 16, "{} open routes", open.len());
}

#[test]
fn the_route_table_names_each_route_once() {
    let unique: BTreeSet<_> = ROUTES
        .iter()
        .map(|route| (route.method, route.path))
        .collect();
    assert_eq!(unique.len(), ROUTES.len());
    let kinds: BTreeMap<_, usize> = ROUTES.iter().fold(BTreeMap::new(), |mut kinds, route| {
        *kinds.entry(format!("{:?}", route.kind)).or_default() += 1;
        kinds
    });
    assert!(
        kinds.len() == 6 && kinds.values().all(|count| *count > 0),
        "every kind has routes: {kinds:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_repo_reads_like_a_missing_one_on_every_route_to_every_viewer_not_allowed() {
    let bare = rig(Mode::Full, Depth::Bare).await;
    let mut tally = Tally::default();
    sweep(&bare, Phase::NoLease, Mode::Full, &mut tally).await;
    assert_eq!(
        bare.world
            .state
            .index
            .take_unsaved_leases(bare.world.state.now()),
        None,
        "no read, allowed or denied, makes a lease"
    );

    let rig = rig(Mode::Full, Depth::Rich).await;
    let now = rig.world.state.now();
    let public = control(&rig, &owner(), None, &rig.open).await;
    assert_eq!(
        public,
        the_controlled_surface(),
        "the public twin answers every probe anonymously"
    );
    let knot = knot_audience();
    let owned = control(&rig, &owner(), Some(&knot), &rig.hidden).await;
    assert_eq!(
        owned,
        the_controlled_surface(),
        "the owner reads every route"
    );
    let helped = control(&rig, &helper(), Some(&knot), &rig.hidden).await;
    assert_eq!(
        helped,
        the_controlled_surface(),
        "a collaborator reads every route"
    );
    assert_eq!(
        rig.world.state.index.take_unsaved_leases(now),
        None,
        "the members' reads refreshed nothing"
    );
    lease_every_indexer(&rig);

    sweep(&rig, Phase::Leased, Mode::Full, &mut tally).await;

    assert_eq!(tally.routes, the_swept_surface());
    assert_eq!(tally.viewers.len(), 18, "every kind of viewer was tried");
    assert!(tally.exact > 0 && tally.compared > tally.exact);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_collaborator_gets_the_owners_answer_on_every_route() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    let mut compared = BTreeSet::new();
    for route in ROUTES.iter().filter(is_read_surface) {
        if !the_controlled_surface().contains(&(route.method, route.path)) {
            continue;
        }
        let lxm = route.lxm.unwrap();
        for probe in probes_of(route, &hidden.facts)
            .into_iter()
            .filter(|probe| probe.control)
        {
            let form = &forms_of(route)[0];
            let target = Target::of(&hidden.did, hidden.name, form.name_suffix);
            let as_who = |who: &AccountDid| Some(jwt(lxm, who, &knot_audience(), LIVE));
            // the first fetch streams the pack and later ones come from the cache with a
            // content-length, so warm it first
            send(&rig.router, &probe, form, &target, as_who(&owner())).await;
            let owned = send(&rig.router, &probe, form, &target, as_who(&owner())).await;
            let helped = send(&rig.router, &probe, form, &target, as_who(&helper())).await;
            assert_eq!(
                helped, owned,
                "{} {} ({}): the collaborator vs the owner",
                route.method, route.path, probe.label
            );
            compared.insert((route.method, route.path));
        }
    }
    assert_eq!(compared, the_controlled_surface());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_for_the_repo_reads_it_by_did_and_is_refused_by_path() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    let mut by_did = BTreeSet::new();
    let mut by_path = BTreeSet::new();
    for route in ROUTES.iter().filter(is_read_surface) {
        if !the_controlled_surface().contains(&(route.method, route.path)) {
            continue;
        }
        let lxm = route.lxm.unwrap();
        for probe in probes_of(route, &hidden.facts)
            .into_iter()
            .filter(|probe| probe.control)
        {
            for form in readable_forms(route) {
                let who = format!(
                    "{} {} ({}, {})",
                    route.method, route.path, probe.label, form.label
                );
                let own = Target::of(&hidden.did, hidden.name, form.name_suffix);
                let token = |target: &Target| Some(jwt(lxm, &owner(), &target.did, LIVE));
                let answer = send(&rig.router, &probe, &form, &own, token(&own)).await;
                if !route.path.contains("{name}") {
                    assert_eq!(answer.0, StatusCode::OK, "{who}: {}", answer.2);
                    by_did.insert((route.method, route.path));
                    continue;
                }
                assert_eq!(answer.0, StatusCode::UNAUTHORIZED, "{who}: {}", answer.2);
                let missing = Target::of(&ghost(), "ghost", form.name_suffix);
                let absent = send(&rig.router, &probe, &form, &missing, token(&missing)).await;
                assert_eq!(answer, absent, "{who} vs a missing repo");
                let elsewhere = Viewer::AnotherReposAudience.token(lxm, &own.did);
                let elsewhere = send(&rig.router, &probe, &form, &own, elsewhere).await;
                assert_eq!(elsewhere.0, answer.0, "{who} vs another repo's token");
                by_path.insert((route.method, route.path));
            }
        }
    }
    assert!(
        !by_did.is_empty() && !by_path.is_empty(),
        "{by_did:?} {by_path:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_for_another_audience_is_refused_by_path_even_on_a_public_repo() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let open = &rig.open;
    let mut compared = BTreeSet::new();
    for route in ROUTES.iter().filter(is_read_surface) {
        if !route.path.contains("{name}")
            || !the_controlled_surface().contains(&(route.method, route.path))
        {
            continue;
        }
        let lxm = route.lxm.unwrap();
        for probe in probes_of(route, &open.facts)
            .into_iter()
            .filter(|probe| probe.control)
        {
            let form = &forms_of(route)[0];
            let target = Target::of(&open.did, open.name, form.name_suffix);
            let stranger = Viewer::Stranger.token(lxm, &target.did);
            let plain = send(&rig.router, &probe, form, &target, stranger).await;
            assert_eq!(plain.0, StatusCode::OK, "{} {}", route.method, route.path);
            for viewer in [
                Viewer::WrongAudienceToken,
                Viewer::AnotherReposAudience,
                Viewer::StrangerWithRepoAudience,
            ] {
                let auth = viewer.token(lxm, &target.did);
                let answer = send(&rig.router, &probe, form, &target, auth).await;
                assert_eq!(
                    answer.0,
                    StatusCode::UNAUTHORIZED,
                    "{viewer:?} on {} {} ({})",
                    route.method,
                    route.path,
                    probe.label
                );
            }
            compared.insert((route.method, route.path));
        }
    }
    assert!(!compared.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spindles_clone_token_for_one_repo_opens_no_other_repo_naming_that_spindle() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    name_spindle(&rig.world, &hidden.did, Some(&ci()));
    let attic = RepoDid::new("did:plc:atticfixture").unwrap();
    let token = || Some(jwt(FETCH, &ci(), hidden.did.as_str(), LIVE));
    let mut compared = BTreeSet::new();
    let fetches = ROUTES
        .iter()
        .filter(is_read_surface)
        .filter(|route| route.lxm == Some(FETCH));
    for route in fetches {
        for probe in probes_of(route, &hidden.facts)
            .into_iter()
            .filter(|probe| probe.control)
        {
            for form in readable_forms(route) {
                let who = format!(
                    "{} {} ({}, {})",
                    route.method, route.path, probe.label, form.label
                );
                let own = Target::of(&hidden.did, hidden.name, form.name_suffix);
                let own = send(&rig.router, &probe, &form, &own, token()).await;
                let other = Target::of(&attic, "attic", form.name_suffix);
                let other = send(&rig.router, &probe, &form, &other, token()).await;
                if route.path.contains("{name}") {
                    assert_eq!(own.0, StatusCode::UNAUTHORIZED, "{who}: {}", own.2);
                    assert_eq!(other.0, StatusCode::UNAUTHORIZED, "{who}: {}", other.2);
                } else {
                    assert_eq!(own.0, StatusCode::OK, "{who}: {}", own.2);
                    assert_ne!(other.0, StatusCode::OK, "{who}");
                }
                compared.insert((route.method, route.path));
            }
        }
    }
    assert!(compared.len() >= 2, "{compared:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_indexer_with_a_live_lease_is_the_one_outsider_that_reads_the_private_repo() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    assert_eq!(
        control(&rig, &owner(), Some(&knot_audience()), &rig.hidden).await,
        the_controlled_surface()
    );
    lease_every_indexer(&rig);
    let mut reads = BTreeSet::new();
    for route in ROUTES.iter().filter(|route| route.kind == RouteKind::Read) {
        let lxm = route.lxm.unwrap();
        for probe in probes_of(route, &rig.hidden.facts)
            .into_iter()
            .filter(|probe| probe.control)
        {
            let form = &forms_of(route)[0];
            let target = Target::of(&rig.hidden.did, rig.hidden.name, "");
            let auth = Viewer::IndexerWithoutLease.token(lxm, &target.did);
            let answer = send(&rig.router, &probe, form, &target, auth).await;
            assert_eq!(
                answer.0,
                StatusCode::OK,
                "{} {}: {}",
                route.method,
                route.path,
                answer.2
            );
            reads.insert(route.path);
        }
    }
    assert_eq!(
        reads.len(),
        ROUTES
            .iter()
            .filter(|route| route.kind == RouteKind::Read)
            .count()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_warming_knot_answers_every_read_route_the_same_for_a_private_repo_and_a_missing_one() {
    let rig = rig(Mode::Warming, Depth::Bare).await;
    let mut tally = Tally::default();
    sweep(&rig, Phase::NoLease, Mode::Warming, &mut tally).await;
    assert_eq!(tally.routes, the_swept_surface());
    assert!(tally.compared > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebuilt_index_with_collaborators_still_unloaded_answers_like_a_missing_repo() {
    let rig = rig(Mode::CollaboratorsUnloaded, Depth::Bare).await;
    let mut tally = Tally::default();
    sweep(
        &rig,
        Phase::NoLease,
        Mode::CollaboratorsUnloaded,
        &mut tally,
    )
    .await;
    assert_eq!(tally.routes, the_swept_surface());
    rig.world
        .state
        .index
        .ensure_collaborators(&rig.hidden.did)
        .unwrap();
    let route = ROUTES
        .iter()
        .find(|route| route.path.ends_with("listRefs"))
        .unwrap();
    let probe = probes_of(route, &rig.hidden.facts).remove(0);
    let target = Target::of(&rig.hidden.did, "vault", "");
    let auth = Some(jwt(
        "org.tangled.git.listRefs",
        &owner(),
        &knot_audience(),
        LIVE,
    ));
    let answer = send(&rig.router, &probe, &forms_of(route)[0], &target, auth).await;
    assert_eq!(
        answer.0,
        StatusCode::OK,
        "once collaborators load the owner reads: {}",
        answer.2
    );
}

fn audience_of(nsid: &str, repo: &RepoDid) -> String {
    match nsid.rsplit('.').next().unwrap() {
        "createRecord" | "putRecord" | "deleteRecord" | "mintToken" | "mintLink" | "uploadBlob"
        | "setDefaultBranch" | "submitPatch" => repo.to_string(),
        _ => knot_audience(),
    }
}

fn write_probe(route: &RouteSpec, facts: &Facts) -> Probe {
    let record = json!({
        "$type": TICKET, "repo": "{did}", "title": "let me in", "body": "",
        "state": "open", "createdAt": "2026-09-11T00:00:00Z",
    });
    let body = match route.lxm.unwrap().rsplit('.').next().unwrap() {
        "createRecord" => json!({ "repo": "{did}", "collection": TICKET, "record": record }),
        "putRecord" => json!({
            "repo": "{did}", "collection": TICKET, "rkey": facts.ticket, "record": record,
            "swapRecord": facts.ticket_cid,
        }),
        "deleteRecord" => json!({
            "repo": "{did}", "collection": TICKET, "rkey": facts.ticket,
            "swapRecord": facts.ticket_cid,
        }),
        "createRepo" => json!({ "name": "fresh" }),
        "deleteRepo" => json!({ "repo": "{did}" }),
        "refreshLease" => json!({ "repo": "{did}" }),
        "reserveKey" => json!({ "repoDid": "{did}" }),
        "mintToken" => json!({
            "repo": "{did}", "aud": knot_audience(), "lxm": FETCH, "exp": 2_000,
        }),
        "mintLink" => json!({
            "repo": "{did}", "method": "org.tangled.git.getTree", "params": { "repo": "{did}" },
        }),
        "deleteBranch" => json!({ "repo": "{did}", "branch": "feature" }),
        "setDefaultBranch" => json!({ "repo": "{did}", "branch": "feature" }),
        "submitPatch" => json!({
            "repo": "{did}",
            "patch": {
                "ticket": facts.ticket,
                "base": { "oid": facts.first },
                "head": { "oid": facts.head },
                "sourceRepo": "{did}",
            },
        }),
        _ => serde_json::Value::Null,
    };
    let raw = route.lxm.unwrap().ends_with("uploadBlob");
    Probe {
        label: "write".to_string(),
        method: "POST",
        path: route.path.to_string(),
        query: Vec::new(),
        body: match (raw, body.is_null()) {
            (true, _) => PNG.to_vec(),
            (false, true) => Vec::new(),
            (false, false) => body.to_string().into_bytes(),
        },
        content_type: Some(if raw { "image/png" } else { "application/json" }),
        control: false,
    }
}

fn spindle_write_status(lxm: &str) -> StatusCode {
    match lxm.rsplit('.').next().unwrap() {
        "deleteRepo" | "receivePack" => StatusCode::OK,
        "createRepo" | "reserveKey" => StatusCode::FORBIDDEN,
        _ => StatusCode::NOT_FOUND,
    }
}

fn snapshot(world: &World, repos: &[&RepoDid]) -> Vec<String> {
    let mut seen: Vec<String> = repos
        .iter()
        .map(|did| sh_git(&world.layout.repo_path(did).unwrap(), &["for-each-ref"]))
        .collect();
    seen.push(sh_git(&world.state.meta_path, &["for-each-ref"]));
    let mut objects: Vec<String> = std::fs::read_dir(&world.lfs_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path().display().to_string())
        .collect();
    objects.sort();
    seen.extend(objects);
    seen
}

#[tokio::test(flavor = "multi_thread")]
async fn indexers_and_spindles_change_nothing_through_any_write_route_of_a_private_repo() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let world = &rig.world;
    assert_eq!(
        control(&rig, &owner(), Some(&knot_audience()), &rig.hidden).await,
        the_controlled_surface()
    );
    let now = world.state.now();
    lease_every_indexer(&rig);
    assert!(world.state.index.take_unsaved_leases(now).is_some());
    world.sent();
    let stranger_probe_target = Target::of(&rig.hidden.did, "vault", "");
    let form = &forms_of(&ROUTES[0])[0];
    let mut answered = 0;
    for (step, spindle) in [(0, None), (1, Some(ci())), (2, Some(wide()))] {
        name_spindle(world, &rig.hidden.did, spindle.as_ref());
        let before = snapshot(world, &[&rig.hidden.did, &rig.open.did]);
        for route in ROUTES.iter().filter(|route| route.kind == RouteKind::Write) {
            let lxm = route.lxm.unwrap();
            let probe = write_probe(route, &rig.hidden.facts);
            let token =
                |who: &AccountDid| Some(jwt(lxm, who, &audience_of(lxm, &rig.hidden.did), LIVE));
            let who = match step {
                1 => ci(),
                _ => wide(),
            };
            let answer = send(
                &rig.router,
                &probe,
                form,
                &stranger_probe_target,
                token(&who),
            )
            .await;
            let context = format!("step {step}, {who} on {lxm}: {answer:?}");
            if who == wide() {
                assert_eq!(answer.0, StatusCode::UNAUTHORIZED, "{context}");
                assert!(answer.2.contains("method binding mismatch"), "{context}");
            } else {
                let plain = send(
                    &rig.router,
                    &probe,
                    form,
                    &stranger_probe_target,
                    token(&common::stranger()),
                )
                .await;
                assert_eq!(answer, plain, "a spindle writes like a stranger: {context}");
                let pinned = spindle_write_status(lxm);
                assert_eq!(answer.0, pinned, "{context}");
                let succeeds = ["deleteRepo", "receivePack"]
                    .iter()
                    .any(|name| lxm.ends_with(name));
                assert!(succeeds || answer.0.is_client_error(), "{context}");
            }
            answered += 1;
        }
        assert_eq!(
            before,
            snapshot(world, &[&rig.hidden.did, &rig.open.did]),
            "step {step}"
        );
    }
    assert_eq!(
        world.state.index.take_unsaved_leases(now),
        None,
        "no write route refreshed a lease"
    );
    assert!(world.sent().is_empty());
    assert_eq!(
        answered,
        3 * ROUTES
            .iter()
            .filter(|route| route.kind == RouteKind::Write)
            .count()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_knot_admin_and_a_member_write_to_a_private_repo_like_a_stranger() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let world = &rig.world;
    world.add_member(&common::squid(), &common::fencer(), at(1_000));
    let target = Target::of(&rig.hidden.did, "vault", "");
    let form = &forms_of(&ROUTES[0])[0];
    let before = snapshot(world, &[&rig.hidden.did, &rig.open.did]);
    let mut answered = 0;
    let named = ROUTES.iter().filter(|route| {
        route.kind == RouteKind::Write
            && !matches!(
                route.lxm.unwrap().rsplit('.').next(),
                Some("createRepo" | "reserveKey")
            )
    });
    for route in named {
        let lxm = route.lxm.unwrap();
        let probe = write_probe(route, &rig.hidden.facts);
        let token =
            |who: &AccountDid| Some(jwt(lxm, who, &audience_of(lxm, &rig.hidden.did), LIVE));
        let plain = send(
            &rig.router,
            &probe,
            form,
            &target,
            token(&common::stranger()),
        )
        .await;
        for who in [common::fencer(), common::squid()] {
            let answer = send(&rig.router, &probe, form, &target, token(&who)).await;
            assert_eq!(answer, plain, "{who} on {lxm}");
            assert_eq!(answer.0, spindle_write_status(lxm), "{who} on {lxm}");
            answered += 1;
        }
    }
    assert!(answered > 0);
    assert_eq!(before, snapshot(world, &[&rig.hidden.did, &rig.open.did]));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_indexer_that_is_also_a_collaborator_cant_refresh_or_read_its_way_to_a_lease() {
    let world = World::declaring(indexers());
    let hidden = site(&world, "vault", Visibility::Private, Depth::Bare, true).await;
    world.add_collaborator(&hidden.did, &wide(), &owner(), at(1_000));
    world.add_collaborator(&hidden.did, &helper(), &owner(), at(1_000));
    let router = router_for(&world);
    let now = world.state.now();
    let form = &forms_of(&ROUTES[0])[0];
    let target = Target::of(&hidden.did, "vault", "");
    let refresh = ROUTES
        .iter()
        .find(|route| route.path.ends_with("refreshLease"))
        .unwrap();
    let probe = write_probe(refresh, &hidden.facts);
    let lxm = refresh.lxm.unwrap();

    let refused = send(
        &router,
        &probe,
        form,
        &target,
        Some(jwt(lxm, &wide(), &knot_audience(), LIVE)),
    )
    .await;
    assert_eq!(refused.0, StatusCode::UNAUTHORIZED, "{refused:?}");
    let list = ROUTES
        .iter()
        .find(|route| route.path.ends_with("listRefs"))
        .unwrap();
    let read = probes_of(list, &hidden.facts).remove(0);
    let denied = send(
        &router,
        &read,
        form,
        &target,
        Viewer::IndexerWithoutLease.token(list.lxm.unwrap(), &target.did),
    )
    .await;
    assert_eq!(denied.0, StatusCode::NOT_FOUND, "{denied:?}");
    assert_eq!(world.state.index.take_unsaved_leases(now), None);

    let refreshed = send(
        &router,
        &probe,
        form,
        &target,
        Some(jwt(lxm, &helper(), &knot_audience(), LIVE)),
    )
    .await;
    assert_eq!(refreshed.0, StatusCode::OK, "{refreshed:?}");
    assert!(
        world
            .state
            .index
            .lease_expiry(&hidden.did, &ServiceDid::from(wide()), now)
            .is_some()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn nonmembers_cannot_fork_or_import_a_private_repo_on_the_same_knot() {
    let rig = rig(Mode::Full, Depth::Bare).await;
    let world = &rig.world;
    for did in [&rig.hidden.did, &ghost()] {
        world.publish_plc_pds(
            &knot_types::Did::new_owned(did.as_str()).unwrap(),
            &world.state.knot_service_url,
        );
    }
    let knot = common::knot_service_did();
    world.add_member(&common::stranger(), &owner(), at(1_000));
    let create = nsid("org.tangled.repo.createRepo");
    let base = world.state.knot_service_url.as_str().trim_end_matches('/');

    for (actor_idx, actor) in [common::stranger(), common::fencer()]
        .into_iter()
        .enumerate()
    {
        for (idx, (hidden_src, ghost_src)) in [
            (
                json!({
                    "source": {
                        "$type": "org.tangled.repo.defs#sourceTangled",
                        "did": rig.hidden.did,
                    }
                }),
                json!({
                    "source": {
                        "$type": "org.tangled.repo.defs#sourceTangled",
                        "did": ghost(),
                    }
                }),
            ),
            (
                json!({
                    "source": {
                        "$type": "org.tangled.repo.defs#sourceExternal",
                        "uri": format!("{base}/{}/{}", owner(), rig.hidden.name),
                    }
                }),
                json!({
                    "source": {
                        "$type": "org.tangled.repo.defs#sourceExternal",
                        "uri": format!("{base}/{}/ghost", owner()),
                    }
                }),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let mut hidden_body = hidden_src;
            hidden_body["name"] = json!(format!("fork-h-{actor_idx}-{idx}"));
            let mut ghost_body = ghost_src;
            ghost_body["name"] = json!(format!("fork-g-{actor_idx}-{idx}"));
            for private in [false, true] {
                hidden_body["private"] = json!(private);
                ghost_body["private"] = json!(private);
                let (h_status, h_val) =
                    post_as(world, &create, &actor, &knot, hidden_body.clone()).await;
                let (g_status, g_val) =
                    post_as(world, &create, &actor, &knot, ghost_body.clone()).await;
                assert_eq!(
                    h_status,
                    StatusCode::NOT_FOUND,
                    "{actor} source {idx}: {h_val}"
                );
                assert_eq!(
                    (h_status, h_val),
                    (g_status, g_val),
                    "{actor} source {idx} vs missing repo"
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_can_fork_a_private_source_only_into_a_private_repo() {
    let rig = rig(Mode::Full, Depth::Bare).await;
    let world = &rig.world;
    world.publish_plc_pds(
        &knot_types::Did::new_owned(rig.hidden.did.as_str()).unwrap(),
        &world.state.knot_service_url,
    );
    let actor = helper();
    world.add_member(&actor, &owner(), at(1_000));
    let knot = common::knot_service_did();
    let create = nsid("org.tangled.repo.createRepo");
    let mut body = json!({
        "name": "private-fork",
        "source": {"$type": "org.tangled.repo.defs#sourceTangled", "did": rig.hidden.did},
    });
    let (status, value) = post_as(world, &create, &actor, &knot, body.clone()).await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "public destination: {value}"
    );
    body["private"] = json!(true);
    let before = world.state.imports.processed();
    let (status, value) = post_as(world, &create, &actor, &knot, body).await;
    assert_eq!(status, StatusCode::OK, "private destination: {value}");
    let did = RepoDid::new(value["did"].as_str().unwrap()).unwrap();

    let branch = knot_types::RefName::new("refs/heads/main").unwrap();
    let source = world.layout.open(&rig.hidden.did).unwrap();
    let tip = source.find_ref(&branch).unwrap().unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while world.state.imports.processed() == before {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the fork import finished");
    let fork = world.layout.open(&did).unwrap();
    assert_eq!(fork.find_ref(&branch).unwrap(), Some(tip));

    world.remove_collaborator(&rig.hidden.did, &actor, at(1_001));
    let list = ROUTES
        .iter()
        .find(|route| route.path.ends_with("listRefs"))
        .unwrap();
    let probe = probes_of(list, &rig.hidden.facts).remove(0);
    let form = &forms_of(list)[0];
    let lxm = list.lxm.unwrap();
    let fork = Target::of(&did, "private-fork", "");
    for (viewer, status) in [(actor, StatusCode::OK), (owner(), StatusCode::NOT_FOUND)] {
        let reply = send(
            &rig.router,
            &probe,
            form,
            &fork,
            Some(jwt(lxm, &viewer, &knot_audience(), LIVE)),
        )
        .await;
        assert_eq!(reply.0, status, "{viewer}: {reply:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn submitting_a_patch_from_a_private_source_repo_into_a_public_repo_answers_like_a_missing_source()
 {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let world = &rig.world;
    for did in [&rig.hidden.did, &ghost()] {
        world.publish_plc_pds(
            &knot_types::Did::new_owned(did.as_str()).unwrap(),
            &world.state.knot_service_url,
        );
    }
    let open_svc = ServiceDid::new(rig.open.did.as_str()).unwrap();
    let submit = nsid("org.tangled.review.submitPatch");
    let work = tempfile::tempdir().unwrap();
    let dir = work.path();
    sh_git(
        dir,
        &[
            "clone",
            "-q",
            world
                .layout
                .repo_path(&rig.hidden.did)
                .unwrap()
                .to_str()
                .unwrap(),
            ".",
        ],
    );
    commit_file(
        dir,
        "secret-patch.rs",
        b"pub const SECRET: u32 = 42;
",
        "private-only commit",
        "2026-06-02T12:30:00+02:00",
    );
    sh_git(
        dir,
        &["push", "-q", "origin", "HEAD:refs/heads/secret-branch"],
    );
    let secret_head = sh_git(dir, &["rev-parse", "HEAD"]).trim().to_string();
    let author = owner();
    let maintainers = [common::stranger(), helper(), common::fencer()];
    // pass the ticket authority check without changing who can read the source
    for actor in &maintainers {
        world.add_collaborator(&rig.open.did, actor, &author, at(1_000));
    }
    let before = sh_git(
        &world.layout.repo_path(&rig.open.did).unwrap(),
        &["for-each-ref"],
    );

    for actor in [author].into_iter().chain(maintainers) {
        let patch_from = |source: &RepoDid| {
            json!({
                "repo": rig.open.did,
                "patch": {
                    "ticket": rig.open.facts.ticket,
                    "base": { "oid": rig.open.facts.first },
                    "head": { "oid": secret_head },
                    "sourceRepo": source,
                },
            })
        };
        let (h_status, h_val) = post_as(
            world,
            &submit,
            &actor,
            &open_svc,
            patch_from(&rig.hidden.did),
        )
        .await;
        let (g_status, g_val) =
            post_as(world, &submit, &actor, &open_svc, patch_from(&ghost())).await;
        assert_eq!(h_status, StatusCode::NOT_FOUND, "{actor}: {h_val}");
        assert_eq!(
            (
                h_status,
                h_val.to_string().replace(rig.hidden.did.as_str(), "<repo>")
            ),
            (
                g_status,
                g_val.to_string().replace(ghost().as_str(), "<repo>")
            ),
            "{actor} vs missing source"
        );
    }
    assert_eq!(
        before,
        sh_git(
            &world.layout.repo_path(&rig.open.did).unwrap(),
            &["for-each-ref"]
        ),
        "no commit from the private repo was fetched into the public repo"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cross_repo_social_references_on_a_public_repo_treat_a_private_repo_like_a_missing_one() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let world = &rig.world;
    let open_svc = ServiceDid::new(rig.open.did.as_str()).unwrap();
    let create = nsid("com.atproto.repo.createRecord");

    for (collection, record_for) in [
        (
            COMMENT,
            (|did: &RepoDid, cid: &str, rkey: &str| {
                json!({
                    "$type": COMMENT,
                    "subject": {
                        "uri": format!("at://{did}/{TICKET}/{rkey}"),
                        "cid": cid,
                    },
                    "body": "probing private ticket",
                    "createdAt": "2026-09-11T00:00:00Z",
                })
            }) as fn(&RepoDid, &str, &str) -> serde_json::Value,
        ),
        (
            "org.tangled.feed.reaction",
            |did: &RepoDid, cid: &str, rkey: &str| {
                json!({
                    "$type": "org.tangled.feed.reaction",
                    "subject": {
                        "uri": format!("at://{did}/{TICKET}/{rkey}"),
                        "cid": cid,
                    },
                    "reaction": "👍",
                    "createdAt": "2026-09-11T00:00:00Z",
                })
            },
        ),
    ] {
        let payload = |target: &RepoDid| {
            json!({
                "repo": rig.open.did,
                "collection": collection,
                "record": record_for(
                    target,
                    &rig.hidden.facts.ticket_cid,
                    &rig.hidden.facts.ticket
                ),
            })
        };
        let hidden = post_as(
            world,
            &create,
            &common::stranger(),
            &open_svc,
            payload(&rig.hidden.did),
        )
        .await;
        let absent = post_as(
            world,
            &create,
            &common::stranger(),
            &open_svc,
            payload(&ghost()),
        )
        .await;
        assert_eq!(
            hidden.0,
            StatusCode::BAD_REQUEST,
            "{collection}: {hidden:?}"
        );
        assert_eq!(
            (
                hidden.0,
                hidden
                    .1
                    .to_string()
                    .replace(rig.hidden.did.as_str(), "<repo>")
            ),
            (
                absent.0,
                absent.1.to_string().replace(ghost().as_str(), "<repo>")
            ),
            "{collection} pointing at private vs missing repo"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lfs_and_attachment_pools_on_a_public_repo_cannot_read_a_private_repos_objects() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let world = &rig.world;
    let secret_lfs = b"private-only-lfs-payload-99999999";
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(secret_lfs);
    let secret_hex = digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let secret_oid = LfsOid::new(&secret_hex).unwrap();
    world
        .lfs
        .put(
            Pool::Lfs,
            &rig.hidden.did,
            &secret_oid,
            ClaimedSize::new(secret_lfs.len() as u64),
            &mut &secret_lfs[..],
        )
        .unwrap();
    let _ = secret_oid;

    let open_target = Target::of(&rig.open.did, rig.open.name, "");
    let form = &forms_of(&ROUTES[0])[0];
    let missing_oid = "f".repeat(64);

    for op in ["download", "upload"] {
        let batch_body = |oid: &str| {
            json!({
                "operation": op,
                "transfers": ["basic"],
                "objects": [{ "oid": oid, "size": secret_lfs.len() }],
                "hash_algo": "sha256",
            })
            .to_string()
            .into_bytes()
        };
        let probe_for = |oid: &str| Probe {
            label: op.to_string(),
            method: "POST",
            path: "/{did}/info/lfs/objects/batch".to_string(),
            query: Vec::new(),
            body: batch_body(oid),
            content_type: Some("application/vnd.git-lfs+json"),
            control: false,
        };
        let auth = || (op == "upload").then(|| jwt(PUSH, &owner(), &knot_audience(), LIVE));
        let private_oid = send(
            &rig.router,
            &probe_for(&secret_hex),
            form,
            &open_target,
            auth(),
        )
        .await;
        let absent_oid = send(
            &rig.router,
            &probe_for(&missing_oid),
            form,
            &open_target,
            auth(),
        )
        .await;
        assert_eq!(
            private_oid.2.replace(&secret_hex, "<oid>"),
            absent_oid.2.replace(&missing_oid, "<oid>"),
            "public repo batch {op} must not see private repo's lfs object"
        );
    }

    let get_lfs = Probe {
        label: "lfs-get".to_string(),
        method: "GET",
        path: format!("/{{did}}/info/lfs/objects/{secret_hex}"),
        query: Vec::new(),
        body: Vec::new(),
        content_type: None,
        control: false,
    };
    let lfs_ans = send(&rig.router, &get_lfs, form, &open_target, None).await;
    assert_eq!(lfs_ans.0, StatusCode::NOT_FOUND, "{lfs_ans:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_private_repo_leaves_no_public_tombstone_or_firehose_event() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let world = &rig.world;
    let delete = nsid("org.tangled.repo.deleteRepo");
    let cursor = world.state.firehose.subscribe();
    let before = *cursor.borrow();
    let (status, out) = post_as(
        world,
        &delete,
        &owner(),
        &common::knot_service_did(),
        json!({ "repo": rig.hidden.did }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert_eq!(
        *cursor.borrow(),
        before,
        "private delete advanced the public feed"
    );

    let status_route = ROUTES
        .iter()
        .find(|route| route.path.ends_with("getRepoStatus"))
        .unwrap();
    let probe = probes_of(status_route, &rig.hidden.facts).remove(0);
    let form = &forms_of(status_route)[0];
    let deleted = send(
        &rig.router,
        &probe,
        form,
        &Target::of(&rig.hidden.did, rig.hidden.name, ""),
        None,
    )
    .await;
    let missing = send(
        &rig.router,
        &probe,
        form,
        &Target::of(&ghost(), "ghost", ""),
        None,
    )
    .await;
    assert_eq!(deleted.0, StatusCode::BAD_REQUEST, "{deleted:?}");
    assert_eq!(
        deleted, missing,
        "deleted private repo must not leave a public tombstone"
    );

    let (status, out) = post_as(
        world,
        &delete,
        &owner(),
        &common::knot_service_did(),
        json!({ "repo": rig.open.did }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
    assert!(
        *cursor.borrow() > before,
        "public delete did not advance the public feed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_a_collaborator_or_expiring_a_lease_immediately_turns_every_read_into_the_missing_answer()
 {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let world = &rig.world;
    let form = &forms_of(&ROUTES[0])[0];
    let here = Target::of(&rig.hidden.did, rig.hidden.name, "");
    let missing = Target::of(&ghost(), "ghost", "");
    lease_every_indexer(&rig);

    for path_end in [
        "listRefs",
        "describeRepo",
        "/{did}/info/refs",
        "/{did}/info/lfs/objects/batch",
    ] {
        let route = ROUTES
            .iter()
            .find(|route| route.path.ends_with(path_end))
            .unwrap();
        let lxm = route.lxm.unwrap();
        let probe = probes_of(route, &rig.hidden.facts)
            .into_iter()
            .find(|probe| probe.control)
            .unwrap();
        for who in [helper(), wide()] {
            let ok = send(
                &rig.router,
                &probe,
                form,
                &here,
                Some(jwt(lxm, &who, &knot_audience(), LIVE)),
            )
            .await;
            assert_eq!(
                ok.0,
                StatusCode::OK,
                "{who} before revocation on {path_end}: {ok:?}"
            );
        }
    }

    world.remove_collaborator(&rig.hidden.did, &helper(), at(1_002));
    let expired = at(1_000 + 4 * 86_400);
    let _ = world.state.index.covered_pairs(expired);

    for path_end in [
        "listRefs",
        "describeRepo",
        "/{did}/info/refs",
        "/{did}/info/lfs/objects/batch",
    ] {
        let route = ROUTES
            .iter()
            .find(|route| route.path.ends_with(path_end))
            .unwrap();
        let lxm = route.lxm.unwrap();
        let probe = probes_of(route, &rig.hidden.facts)
            .into_iter()
            .find(|probe| probe.control)
            .unwrap();
        let h_ans = send(
            &rig.router,
            &probe,
            form,
            &here,
            Some(jwt(lxm, &helper(), &knot_audience(), LIVE)),
        )
        .await;
        let g_ans = send(
            &rig.router,
            &probe,
            form,
            &missing,
            Some(jwt(lxm, &helper(), &knot_audience(), LIVE)),
        )
        .await;
        assert_eq!(h_ans, g_ans, "removed collaborator on {path_end}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reserve_key_and_create_repo_with_did_answer_409_like_a_public_repo_did() {
    let rig = rig(Mode::Full, Depth::Bare).await;
    let world = &rig.world;
    world.add_member(&common::stranger(), &owner(), at(1_000));
    let knot = common::knot_service_did();
    let reserve = nsid("org.tangled.repo.reserveKey");
    let create = nsid("org.tangled.repo.createRepo");

    let (r_hidden, r_hbody) = post_as(
        world,
        &reserve,
        &common::stranger(),
        &knot,
        json!({ "repo": rig.hidden.did }),
    )
    .await;
    let (r_open, r_obody) = post_as(
        world,
        &reserve,
        &common::stranger(),
        &knot,
        json!({ "repo": rig.open.did }),
    )
    .await;
    assert_eq!(r_hidden, StatusCode::CONFLICT, "{r_hbody}");
    assert_eq!(
        (r_hidden, r_hbody),
        (r_open, r_obody),
        "reserveKey answers the same 409 for a private repo DID as for a public one"
    );

    let (c_hidden, c_hbody) = post_as(
        world,
        &create,
        &common::stranger(),
        &knot,
        json!({ "name": "probe-h", "did": rig.hidden.did }),
    )
    .await;
    let (c_open, c_obody) = post_as(
        world,
        &create,
        &common::stranger(),
        &knot,
        json!({ "name": "probe-o", "did": rig.open.did }),
    )
    .await;
    assert_eq!(c_hidden, StatusCode::CONFLICT, "{c_hbody}");
    assert_eq!(
        (c_hidden, c_hbody),
        (c_open, c_obody),
        "createRepo with did answers the same 409 for a private repo DID as for a public one"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lfs_object_downloads_on_a_private_repo_stay_out_of_shared_caches() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let form = &forms_of(&ROUTES[0])[0];
    let here = Target::of(&rig.hidden.did, rig.hidden.name, "");
    let get_lfs = Probe {
        label: "lfs-download".to_string(),
        method: "GET",
        path: format!("/{{did}}/info/lfs/objects/{}", rig.hidden.facts.object),
        query: Vec::new(),
        body: Vec::new(),
        content_type: None,
        control: false,
    };
    let auth = Some(jwt(FETCH, &owner(), &knot_audience(), LIVE));
    let answer = send(&rig.router, &get_lfs, form, &here, auth).await;
    assert_eq!(answer.0, StatusCode::OK, "{answer:?}");
    let cache_control = answer
        .1
        .iter()
        .find(|(name, _)| name == "cache-control")
        .map(|(_, val)| val.as_str())
        .unwrap_or_default();
    assert!(
        !cache_control.contains("public"),
        "private repo lfs download response is marked public cacheable: cache-control: {cache_control}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listed_indexer_without_a_lease_gets_the_missing_repo_answer_everywhere() {
    let rig = rig(Mode::Full, Depth::Bare).await;
    let form = &forms_of(&ROUTES[0])[0];
    let here = Target::of(&rig.hidden.did, rig.hidden.name, "");
    let missing = Target::of(&ghost(), "ghost", "");

    let describe = ROUTES
        .iter()
        .find(|route| route.path.ends_with("describeRepo"))
        .unwrap();
    let probe = probes_of(describe, &rig.hidden.facts).remove(0);
    let token = || {
        Some(jwt(
            describe.lxm.unwrap(),
            &narrow(),
            &knot_audience(),
            LIVE,
        ))
    };
    let h_xrpc = send(&rig.router, &probe, form, &here, token()).await;
    let g_xrpc = send(&rig.router, &probe, form, &missing, token()).await;

    let named_git = Probe {
        label: "named-info-refs".to_string(),
        method: "GET",
        path: "/{owner}/{name}/info/refs".to_string(),
        query: vec![("service".to_string(), "git-upload-pack".to_string())],
        body: Vec::new(),
        content_type: None,
        control: false,
    };
    let git_token = || Some(jwt(PUSH, &narrow(), &knot_audience(), LIVE));
    let h_git = send(&rig.router, &named_git, form, &here, git_token()).await;
    let g_git = send(&rig.router, &named_git, form, &missing, git_token()).await;

    assert_eq!(
        (h_xrpc, h_git),
        (g_xrpc, g_git),
        "unleased listed indexer gets 401 on private repo (including /{}/{}) vs 400/404 on missing",
        owner(),
        rig.hidden.name
    );

    let create_rec = ROUTES
        .iter()
        .find(|route| route.path.ends_with("createRecord"))
        .unwrap();
    let create_lxm = create_rec.lxm.unwrap();
    let create_probe = write_probe(create_rec, &rig.hidden.facts);
    let create_token = |aud: &RepoDid| {
        Some(jwt(
            create_lxm,
            &wide(),
            &audience_of(create_lxm, aud),
            LIVE,
        ))
    };
    let h_write = send(
        &rig.router,
        &create_probe,
        form,
        &here,
        create_token(&rig.hidden.did),
    )
    .await;
    let g_write = send(
        &rig.router,
        &create_probe,
        form,
        &missing,
        create_token(&ghost()),
    )
    .await;
    assert_eq!(
        h_write, g_write,
        "unleased listed indexer on createRecord gets {h_write:?} vs missing {g_write:?}"
    );
    lease_every_indexer(&rig);
    let leased_write = send(
        &rig.router,
        &create_probe,
        form,
        &here,
        create_token(&rig.hidden.did),
    )
    .await;
    assert_eq!(
        leased_write.0,
        StatusCode::UNAUTHORIZED,
        "leased listed indexer on createRecord must get 401: {leased_write:?}"
    );
}

async fn classified_indexer(rig: &Rig, who: &AccountDid, method: &str) -> AclViewer {
    let token = jwt(method, who, rig.hidden.did.as_str(), LIVE);
    let token = token.strip_prefix("Bearer ").unwrap();
    let proof = rig
        .world
        .state
        .atproto
        .verify_service_jwt_for_repo(
            &ServiceJwt::new(token).unwrap(),
            &nsid(method),
            &rig.hidden.did,
        )
        .await
        .unwrap();
    match Admitted::of(
        proof,
        &rig.world.state.index,
        &rig.world.state.indexers,
        &nsid(method),
    )
    .unwrap()
    {
        Admitted::Indexer(indexer) => AclViewer::listed_indexer(indexer),
        Admitted::Member(_) => panic!("expected a listed indexer"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disallowed_method_stays_disallowed_when_a_lease_arrives_after_classification() {
    let rig = rig(Mode::Full, Depth::Bare).await;
    let viewer = classified_indexer(&rig, &narrow(), FETCH).await;
    rig.world.state.index.refresh_lease(
        &rig.hidden.did,
        &ServiceDid::from(narrow()),
        rig.world.state.now(),
    );

    assert_eq!(
        read_grant(&rig.world.state.index, rig.hidden.did.clone(), &viewer),
        Resolved::Ready(None)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_ending_after_classification_cannot_leave_a_read_grant() {
    let rig = rig(Mode::Full, Depth::Bare).await;
    let indexer = ServiceDid::from(wide());
    rig.world
        .state
        .index
        .refresh_lease(&rig.hidden.did, &indexer, rig.world.state.now());
    let viewer = classified_indexer(&rig, &wide(), FETCH).await;
    rig.world.state.index.drop_lease(&rig.hidden.did, &indexer);

    assert_eq!(
        read_grant(&rig.world.state.index, rig.hidden.did.clone(), &viewer),
        Resolved::Ready(None)
    );
}

const GET_BLOB: &str = "com.atproto.sync.getBlob";

async fn blob_by_header(router: &Router, repo: &RepoDid, cid: &str) -> http::Response<Body> {
    let auth = jwt(GET_BLOB, &owner(), &knot_audience(), LIVE);
    let uri = format!("/xrpc/com.atproto.sync.getBlob?did={repo}&cid={cid}");
    let mut request = request("GET", &uri, Some(&auth), None, Body::empty());
    request.extensions_mut().insert(ConnectInfo(next_peer()));
    router.clone().oneshot(request).await.unwrap()
}

async fn fill_download_slots(rig: &Rig) -> Vec<http::Response<Body>> {
    let (hidden, cid) = (&rig.hidden.did, &rig.hidden.facts.blob);
    let mut holding = Vec::new();
    for _ in 0..8 {
        holding.push(blob_by_header(&rig.router, hidden, cid).await);
    }
    holding
}

#[tokio::test(flavor = "multi_thread")]
async fn streamed_blobs_hold_a_download_slot_until_their_body_is_dropped() {
    use http_body::Body as _;
    let rig = rig(Mode::Full, Depth::Rich).await;
    let (hidden, cid) = (&rig.hidden.did, &rig.hidden.facts.blob);
    let mut holding = fill_download_slots(&rig).await;
    let first = holding.last().unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(
        first.headers()[header::CONTENT_LENGTH],
        PNG.len().to_string()
    );
    assert!(
        first.body().size_hint().exact().is_none(),
        "getBlob buffered the whole attachment instead of streaming it"
    );

    let wait = std::time::Duration::from_millis(300);
    let busy = tokio::time::timeout(wait, blob_by_header(&rig.router, hidden, cid)).await;
    assert!(busy.is_err(), "a ninth download didn't wait for a slot");

    holding.pop();
    let freed = tokio::time::timeout(wait * 10, blob_by_header(&rig.router, hidden, cid)).await;
    let body = axum::body::to_bytes(freed.unwrap().into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), PNG);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blob_swept_while_its_download_waits_for_a_slot_is_missing_not_a_server_error() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let (hidden, cid) = (rig.hidden.did.clone(), rig.hidden.facts.blob.clone());
    let mut holding = fill_download_slots(&rig).await;
    let router = rig.router.clone();
    let waiting = {
        let (hidden, cid) = (hidden.clone(), cid.clone());
        tokio::spawn(async move { blob_by_header(&router, &hidden, &cid).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    let oid = LfsOid::from_digest(knot_types::Sha256Digest::hash(PNG));
    let (_, path) = rig
        .world
        .lfs
        .object_file(Pool::Attachments, &hidden, &oid)
        .unwrap()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    holding.pop();

    let response = waiting.await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

const LINK_HEADERS: &[&str] = &["cache-control", "referrer-policy", "x-content-type-options"];

fn query_of(uri: &str) -> &str {
    uri.split_once('?').map_or("", |(_, query)| query)
}

fn link_at(
    rig: &Rig,
    member: &AccountDid,
    repo: &RepoDid,
    method: &str,
    uri: &str,
    download: Option<&str>,
    now: u64,
) -> String {
    let world = &rig.world;
    let query = link::canonical(query_of(uri)).unwrap();
    let signer = world.state.secrets.signer(&world.state.knot_did).unwrap();
    knot_atproto::mint_link(
        &signer,
        &Link {
            knot: world.state.knot_did.as_str(),
            member: member.as_str(),
            repo: repo.as_str(),
            method,
            query: &query,
            download: download.map(|name| link::Download::new(name).unwrap()),
            now,
        },
    )
}

fn now(rig: &Rig) -> u64 {
    rig.world.state.now().get() as u64
}

fn minted(rig: &Rig, member: &AccountDid, repo: &RepoDid, method: &str, uri: &str) -> String {
    link_at(rig, member, repo, method, uri, None, now(rig))
}

async fn get_uri(router: &Router, uri: &str, auth: Option<String>, target: &Target) -> Answer {
    let mut request = request("GET", uri, auth.as_deref(), None, String::new());
    request.extensions_mut().insert(ConnectInfo(next_peer()));
    answer_from(router, request, &target.swaps(), NO_DATE).await
}

fn without_link_headers((status, headers, body): Answer) -> Answer {
    let headers = headers
        .into_iter()
        .filter(|(name, _)| !LINK_HEADERS.contains(&name.as_str()))
        .collect();
    (status, headers, body)
}

fn linkable_probe(nsid: &str, facts: &Facts) -> (&'static RouteSpec, Probe) {
    let route = ROUTES.iter().find(|route| route.lxm == Some(nsid)).unwrap();
    let probe = probes_of(route, facts)
        .into_iter()
        .find(|probe| probe.control)
        .unwrap();
    (route, probe)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_members_link_opens_every_linkable_route_of_a_private_repo_without_caching() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    let target = Target::of(&hidden.did, hidden.name, "");
    for nsid in LINKABLE {
        let (route, probe) = linkable_probe(nsid, &hidden.facts);
        let uri = probe.uri(&forms_of(route)[0], &target);
        let header = Some(jwt(nsid, &owner(), &knot_audience(), LIVE));
        get_uri(&rig.router, &uri, header.clone(), &target).await;
        let owned = get_uri(&rig.router, &uri, header, &target).await;
        assert_eq!(owned.0, StatusCode::OK, "{nsid}: {owned:?}");
        for member in [owner(), helper()] {
            let token = minted(&rig, &member, &hidden.did, nsid, &uri);
            let answer = get_uri(&rig.router, &format!("{uri}&token={token}"), None, &target).await;
            for header in [
                ("cache-control", "no-store"),
                ("referrer-policy", "no-referrer"),
                ("x-content-type-options", "nosniff"),
            ] {
                assert!(
                    answer
                        .1
                        .contains(&(header.0.to_owned(), header.1.to_owned())),
                    "{nsid}: {header:?} in {:?}",
                    answer.1
                );
            }
            assert_eq!(
                without_link_headers(answer),
                without_link_headers(owned.clone()),
                "{nsid} for {member}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_header_wins_over_a_link_riding_with_it() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    for nsid in LINKABLE {
        let (route, probe) = linkable_probe(nsid, &hidden.facts);
        let asks = async |did: &RepoDid, header: Option<String>, with_link: bool| {
            let name = if *did == hidden.did {
                hidden.name
            } else {
                "ghost"
            };
            let target = Target::of(did, name, "");
            let uri = probe.uri(&forms_of(route)[0], &target);
            let uri = match with_link {
                true => format!("{uri}&token={}", minted(&rig, &helper(), did, nsid, &uri)),
                false => uri,
            };
            let answer = get_uri(&rig.router, &uri, header, &target).await;
            without_link_headers(answer)
        };
        let headers = [
            (
                "a stranger",
                jwt(nsid, &common::stranger(), &knot_audience(), LIVE),
            ),
            ("a broken header", "Bearer not.a.jwt".to_owned()),
        ];
        for (who, header) in headers {
            let alone = asks(&hidden.did, Some(header.clone()), false).await;
            let with = asks(&hidden.did, Some(header.clone()), true).await;
            assert_eq!(with, alone, "{nsid}: {who} with a link riding along");
            let as_missing = asked_as_missing(
                &hidden.did,
                async |did| asks(did, Some(header.clone()), true).await,
                &format!("{nsid}: {who} with a link riding along"),
            )
            .await;
            assert_ne!(as_missing.0, StatusCode::OK, "{nsid}: {who}");
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Bad {
    Garbage,
    Expired,
    OtherMethod,
    OtherParams,
    OtherRepo,
    Removed,
    Stranger,
    OtherKey,
    AsAuthorization,
    SecondToken,
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_is_no_good_answers_a_private_repo_like_a_missing_one_on_every_linkable_route()
{
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    let other_key = SigningKey::from_bytes(&[5u8; 32].into()).unwrap();
    let now = now(&rig);
    for nsid in LINKABLE {
        let (route, probe) = linkable_probe(nsid, &hidden.facts);
        let other_method = match *nsid == "org.tangled.git.getTree" {
            true => "org.tangled.git.listTags",
            false => "org.tangled.git.getTree",
        };
        for bad in [
            Bad::Garbage,
            Bad::Expired,
            Bad::OtherMethod,
            Bad::OtherParams,
            Bad::OtherRepo,
            Bad::Removed,
            Bad::Stranger,
            Bad::OtherKey,
            Bad::AsAuthorization,
            Bad::SecondToken,
        ] {
            let ask = async |did: &RepoDid| {
                let name = if *did == hidden.did {
                    hidden.name
                } else {
                    "ghost"
                };
                let target = Target::of(did, name, "");
                let uri = probe.uri(&forms_of(route)[0], &target);
                let good = |member: &AccountDid| minted(&rig, member, did, nsid, &uri);
                let (uri, auth) = match bad {
                    Bad::Garbage => (format!("{uri}&token=not.a.token"), None),
                    Bad::Expired => {
                        let token = link_at(&rig, &helper(), did, nsid, &uri, None, now - 61);
                        (format!("{uri}&token={token}"), None)
                    }
                    Bad::OtherMethod => {
                        let token = minted(&rig, &helper(), did, other_method, &uri);
                        (format!("{uri}&token={token}"), None)
                    }
                    Bad::OtherParams => {
                        let token = minted(&rig, &helper(), did, nsid, &format!("{uri}&zz=1"));
                        (format!("{uri}&token={token}"), None)
                    }
                    Bad::OtherRepo => {
                        let attic = account("did:plc:atticfixture");
                        let token = minted(
                            &rig,
                            &neighbour(),
                            &RepoDid::new(attic.as_str()).unwrap(),
                            nsid,
                            &uri,
                        );
                        (format!("{uri}&token={token}"), None)
                    }
                    Bad::Removed => (format!("{uri}&token={}", good(&removed())), None),
                    Bad::Stranger => (format!("{uri}&token={}", good(&common::stranger())), None),
                    Bad::OtherKey => {
                        let query = link::canonical(query_of(&uri)).unwrap();
                        let token = link::mint(
                            &other_key,
                            &Link {
                                knot: rig.world.state.knot_did.as_str(),
                                member: helper().as_str(),
                                repo: did.as_str(),
                                method: nsid,
                                query: &query,
                                download: None,
                                now,
                            },
                        );
                        (format!("{uri}&token={token}"), None)
                    }
                    Bad::AsAuthorization => {
                        (uri.clone(), Some(format!("Bearer {}", good(&helper()))))
                    }
                    Bad::SecondToken => {
                        let token = good(&helper());
                        (format!("{uri}&token={token}&token={token}"), None)
                    }
                };
                get_uri(&rig.router, &uri, auth, &target).await
            };
            let answer = asked_as_missing(&hidden.did, ask, &format!("{nsid} with {bad:?}")).await;
            assert_ne!(answer.0, StatusCode::OK, "{nsid} with {bad:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_valid_link_opens_nothing_outside_the_linkable_routes() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    let target = Target::of(&hidden.did, hidden.name, "");
    let mut tried = BTreeSet::new();
    for route in ROUTES
        .iter()
        .filter(is_read_surface)
        .filter(|route| route.method == "GET" && !LINKABLE.contains(&route.lxm.unwrap()))
    {
        let nsid = route.lxm.unwrap();
        let probe = probes_of(route, &hidden.facts)
            .into_iter()
            .find(|probe| probe.control)
            .unwrap();
        let uri = probe.uri(&forms_of(route)[0], &target);
        let bare = get_uri(&rig.router, &uri, None, &target).await;
        let token = minted(&rig, &helper(), &hidden.did, nsid, &uri);
        let sep = if uri.contains('?') { '&' } else { '?' };
        let linked = get_uri(
            &rig.router,
            &format!("{uri}{sep}token={token}"),
            None,
            &target,
        )
        .await;
        assert_ne!(linked.0, StatusCode::OK, "{nsid}: {linked:?}");
        assert_eq!(
            without_link_headers(linked),
            without_link_headers(bare),
            "{nsid}"
        );
        tried.insert(nsid);
    }
    assert!(tried.contains("org.tangled.repo.getImportStatus"));
    assert!(
        tried
            .iter()
            .any(|nsid| nsid.contains("lfs") || nsid.contains("uploadPack"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_opens_the_query_it_was_minted_for_in_any_spelling_and_nothing_else() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    let target = Target::of(&hidden.did, hidden.name, "");
    let nsid = "org.tangled.git.listCommits";
    let (route, probe) = linkable_probe(nsid, &hidden.facts);
    let uri = probe.uri(&forms_of(route)[0], &target);
    let token = minted(&rig, &helper(), &hidden.did, nsid, &uri);
    let (path, query) = uri.split_once('?').unwrap();
    let respelled = query
        .replace("main", "%6Dain")
        .replace("limit=2", "limit=%32");
    let reordered: Vec<&str> = query.split('&').rev().collect();
    let owned = get_uri(
        &rig.router,
        &uri,
        Some(jwt(nsid, &owner(), &knot_audience(), LIVE)),
        &target,
    )
    .await;
    assert_eq!(owned.0, StatusCode::OK);
    for query in [respelled, reordered.join("&")] {
        let answer = get_uri(
            &rig.router,
            &format!("{path}?{query}&token={token}"),
            None,
            &target,
        )
        .await;
        assert_eq!(
            without_link_headers(answer),
            without_link_headers(owned.clone()),
            "{query}"
        );
    }
    let asked = async |junk: &str| {
        let here = |did: &RepoDid| {
            let name = if *did == hidden.did {
                hidden.name
            } else {
                "ghost"
            };
            Target::of(did, name, "")
        };
        asked_as_missing(
            &hidden.did,
            async |did: &RepoDid| {
                let target = here(did);
                let uri = probe.uri(&forms_of(route)[0], &target);
                let token = minted(&rig, &helper(), did, nsid, &uri);
                get_uri(
                    &rig.router,
                    &format!("{uri}{junk}&token={token}"),
                    None,
                    &target,
                )
                .await
            },
            &format!("junk {junk:?}"),
        )
        .await
    };
    for junk in ["&x=1;y=2", "&x=%zz", "&x=%ff", "&=x", "&&", "&x=1&x=2"] {
        let answer = asked(junk).await;
        assert_ne!(answer.0, StatusCode::OK, "{junk}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_valid_link_saves_the_answer_under_its_name_and_nothing_else_does() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    let target = Target::of(&hidden.did, hidden.name, "");
    let tricky = "say \"hi\"/ café.png";
    let names = [
        (
            "release notes.png",
            "attachment; filename=\"release notes.png\"",
        ),
        (
            tricky,
            "attachment; filename=\"say -hi-- caf-.png\"; \
             filename*=UTF-8''say%20-hi--%20caf%C3%A9.png",
        ),
    ];
    let disposition = |answer: &Answer| {
        answer
            .1
            .iter()
            .find(|(name, _)| name == "content-disposition")
            .map(|(_, value)| value.clone())
    };
    for nsid in [
        "org.tangled.git.getBlob",
        "org.tangled.git.getArchive",
        "com.atproto.sync.getBlob",
    ] {
        let (route, probe) = linkable_probe(nsid, &hidden.facts);
        let uri = probe.uri(&forms_of(route)[0], &target);
        let by_header = get_uri(
            &rig.router,
            &uri,
            Some(jwt(nsid, &owner(), &knot_audience(), LIVE)),
            &target,
        )
        .await;
        assert_eq!(by_header.0, StatusCode::OK, "{nsid}");
        for (name, expected) in names {
            let token = link_at(
                &rig,
                &helper(),
                &hidden.did,
                nsid,
                &uri,
                Some(name),
                now(&rig),
            );
            let linked = get_uri(&rig.router, &format!("{uri}&token={token}"), None, &target).await;
            assert_eq!(linked.0, StatusCode::OK, "{nsid} as {name:?}");
            assert_eq!(
                disposition(&linked).as_deref(),
                Some(expected),
                "{nsid} as {name:?}"
            );
            assert_ne!(
                disposition(&by_header).as_deref(),
                Some(expected),
                "{nsid} by header"
            );
        }
        let unnamed = minted(&rig, &helper(), &hidden.did, nsid, &uri);
        let linked = get_uri(
            &rig.router,
            &format!("{uri}&token={unnamed}"),
            None,
            &target,
        )
        .await;
        assert_eq!(
            disposition(&linked),
            disposition(&by_header),
            "{nsid} without a name"
        );
    }

    let nsid = "org.tangled.git.getBlob";
    let (route, probe) = linkable_probe(nsid, &hidden.facts);
    let missing = probe
        .uri(&forms_of(route)[0], &target)
        .replace("README.md", "nope.md");
    let token = link_at(
        &rig,
        &helper(),
        &hidden.did,
        nsid,
        &missing,
        Some("gone.md"),
        now(&rig),
    );
    let linked = get_uri(
        &rig.router,
        &format!("{missing}&token={token}"),
        None,
        &target,
    )
    .await;
    assert!(!linked.0.is_success(), "{linked:?}");
    assert_eq!(
        disposition(&linked),
        None,
        "an answer that isn't a download has no name"
    );
}

const MINT_LINK: &str = "org.tangled.repo.mintLink";

fn mint_link_request(did: &RepoDid, who: &AccountDid, body: serde_json::Value) -> Request<Body> {
    let auth = jwt(MINT_LINK, who, did.as_str(), LIVE);
    let body = body.to_string().replace("{did}", did.as_str());
    let mut request = request(
        "POST",
        &format!("/xrpc/{MINT_LINK}"),
        Some(&auth),
        Some("application/json"),
        body,
    );
    request.extensions_mut().insert(ConnectInfo(next_peer()));
    request
}

async fn mint_link_answer(
    rig: &Rig,
    did: &RepoDid,
    name: &str,
    who: &AccountDid,
    body: serde_json::Value,
) -> Answer {
    let request = mint_link_request(did, who, body);
    let target = Target::of(did, name, "");
    answer_from(&rig.router, request, &target.swaps(), NO_DATE).await
}

async fn mint_link_path(
    rig: &Rig,
    did: &RepoDid,
    who: &AccountDid,
    body: serde_json::Value,
) -> String {
    let (status, _, bytes) = oneshot(&rig.router, mint_link_request(did, who, body)).await;
    assert_eq!(status, StatusCode::OK, "{bytes:?}");
    let minted: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let url = minted["url"].as_str().unwrap();
    let (_, path) = url.split_once("/xrpc/").unwrap();
    format!("/xrpc/{path}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_git_link_reads_one_repo_and_never_writes() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let repo = &rig.hidden.did;
    let input = json!({"repo": repo, "method": "org.tangled.git.uploadPack", "params": {}});
    let (status, headers, body) = oneshot(
        &rig.router,
        mint_link_request(repo, &helper(), input.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[http::header::CACHE_CONTROL], "no-store");
    let minted: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let url = url::Url::parse(minted["url"].as_str().unwrap()).unwrap();
    assert!(url.query().is_none());
    assert!(url.fragment().is_none());
    assert_eq!(url.username(), "x-access-token");
    let auth = common::basic_auth(url.username(), url.password().unwrap());
    let addr = common::serve_pushes(&rig.world).await;
    let scratch = tempfile::tempdir().unwrap();
    // only the host changes, the credential still rides in the url
    let local = format!(
        "http://{}:{}@{addr}{}",
        url.username(),
        url.password().unwrap(),
        url.path()
    );
    let clone = |label: &str| {
        std::process::Command::new("git")
            .args(["-c", "credential.helper=", "clone", "-q", &local])
            .arg(scratch.path().join(label))
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(
        clone("member"),
        "plain git clone can read a minted git link"
    );
    let use_link = |method, path: String, body: &'static str| {
        let router = &rig.router;
        let auth = auth[http::header::AUTHORIZATION].clone();
        async move {
            let mut req = request(
                method,
                &path,
                auth.to_str().ok(),
                Some("application/json"),
                body,
            );
            req.extensions_mut().insert(ConnectInfo(next_peer()));
            oneshot(router, req).await.0
        }
    };
    let url = url.path();
    let info = format!("{url}/info/refs?service=git-upload-pack");
    assert_eq!(use_link("GET", info.clone(), "").await, StatusCode::OK);
    let bearer = format!(
        "Bearer {}",
        url::Url::parse(&local).unwrap().password().unwrap()
    );
    let mut req = request("GET", &info, Some(&bearer), None, "");
    req.extensions_mut().insert(ConnectInfo(next_peer()));
    assert_eq!(oneshot(&rig.router, req).await.0, StatusCode::OK);
    let lfs = format!("{url}/info/lfs/objects/batch");
    assert_eq!(
        use_link(
            "POST",
            lfs.clone(),
            r#"{"operation":"download","objects":[]}"#
        )
        .await,
        StatusCode::OK
    );
    assert_ne!(
        use_link("POST", lfs, r#"{"operation":"upload","objects":[]}"#).await,
        StatusCode::OK
    );
    assert_ne!(
        use_link(
            "GET",
            format!("{url}/info/refs?service=git-receive-pack"),
            ""
        )
        .await,
        StatusCode::OK
    );
    assert_ne!(
        use_link(
            "GET",
            format!("/{}/info/refs?service=git-upload-pack", rig.open.did),
            ""
        )
        .await,
        StatusCode::OK
    );
    let (denied, _, body) = oneshot(
        &rig.router,
        mint_link_request(repo, &common::stranger(), input),
    )
    .await;
    assert_eq!(
        denied,
        StatusCode::NOT_FOUND,
        "{}",
        String::from_utf8_lossy(&body)
    );
    rig.world.remove_collaborator(repo, &helper(), at(1_001));
    assert_ne!(use_link("GET", info, "").await, StatusCode::OK);
    assert!(!clone("removed"));
    rig.world
        .add_collaborator(repo, &helper(), &owner(), at(1_002));
    assert!(clone("restored"));
    rig.world.advance(std::time::Duration::from_secs(900));
    assert!(!clone("expired"));
}

fn tree_link() -> serde_json::Value {
    json!({ "repo": "{did}", "method": "org.tangled.git.getTree", "params": { "repo": "{did}" } })
}

fn name_of(rig: &Rig, did: &RepoDid) -> &'static str {
    match *did == rig.hidden.did {
        true => rig.hidden.name,
        false => "ghost",
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn minting_a_link_on_a_private_repo_is_for_those_who_could_read_it() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    for who in [
        common::stranger(),
        blocked(),
        removed(),
        neighbour(),
        undeclared(),
    ] {
        let answer = asked_as_missing(
            &hidden.did,
            async |did| mint_link_answer(&rig, did, name_of(&rig, did), &who, tree_link()).await,
            &format!("a mint by {who}"),
        )
        .await;
        assert_eq!(answer.0, StatusCode::NOT_FOUND, "{who}: {answer:?}");
    }
    for who in [owner(), helper()] {
        let answer = mint_link_answer(&rig, &hidden.did, hidden.name, &who, tree_link()).await;
        assert_eq!(answer.0, StatusCode::OK, "{who}: {answer:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_could_never_open_is_refused_alike_for_every_repo() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let many: serde_json::Map<String, serde_json::Value> =
        (0..33).map(|n| (format!("p{n}"), json!("x"))).collect();
    let long = "x".repeat(4096);
    let cases = [
        (
            "a write method",
            json!({ "method": "org.tangled.repo.mintToken" }),
        ),
        (
            "a method that isn't linkable",
            json!({ "method": "org.tangled.git.uploadPack" }),
        ),
        ("too many params", json!({ "params": many })),
        ("too long a query", json!({ "params": { "a": long } })),
        ("an empty name", json!({ "params": { "": "x" } })),
        ("a token", json!({ "params": { "token": "x" } })),
        ("a nested value", json!({ "params": { "a": { "b": 1 } } })),
        ("a float", json!({ "params": { "a": 1.5 } })),
        ("a null", json!({ "params": { "a": null } })),
        ("no params", json!({ "params": null })),
        ("an empty download", json!({ "download": "" })),
        ("a long download", json!({ "download": "n".repeat(256) })),
    ];
    for (what, change) in cases {
        let mut body = tree_link();
        for (name, value) in change.as_object().unwrap() {
            body[name] = value.clone();
        }
        let mut answers = Vec::new();
        for (did, name) in [
            (&rig.hidden.did, rig.hidden.name),
            (&rig.open.did, rig.open.name),
            (&ghost(), "ghost"),
        ] {
            let answer = mint_link_answer(&rig, did, name, &owner(), body.clone()).await;
            assert_eq!(answer.0, StatusCode::BAD_REQUEST, "{what}: {answer:?}");
            answers.push(answer);
        }
        assert!(
            answers.windows(2).all(|pair| pair[0] == pair[1]),
            "{what}: {answers:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_minted_link_opens_what_it_was_minted_for_until_its_member_is_removed() {
    let rig = rig(Mode::Full, Depth::Rich).await;
    let hidden = &rig.hidden;
    let target = Target::of(&hidden.did, hidden.name, "");
    let nsid = "org.tangled.git.getBlob";
    let (route, probe) = linkable_probe(nsid, &hidden.facts);
    let uri = probe.uri(&forms_of(route)[0], &target);
    let params: serde_json::Map<String, serde_json::Value> = probe
        .query
        .iter()
        .map(|(name, value)| (name.clone(), json!(value.replace("{did}", &target.did))))
        .collect();
    let body = json!({
        "repo": "{did}", "method": nsid, "params": params, "download": "release notes.md",
    });
    let url = mint_link_path(&rig, &hidden.did, &helper(), body).await;
    let header = Some(jwt(nsid, &helper(), &knot_audience(), LIVE));
    let owned = get_uri(&rig.router, &uri, header, &target).await;
    let opened = get_uri(&rig.router, &url, None, &target).await;
    assert_eq!(opened.0, StatusCode::OK, "{opened:?}");
    assert_eq!(
        without_link_headers(opened.clone()).2,
        owned.2,
        "the link reads what its member reads"
    );
    assert!(
        opened.1.contains(&(
            "content-disposition".to_owned(),
            "attachment; filename=\"release notes.md\"".to_owned()
        )),
        "{opened:?}"
    );
    let other_query = url.replacen('?', "?zz=1&", 1);
    let refused = get_uri(&rig.router, &other_query, None, &target).await;
    assert_eq!(refused.0, StatusCode::NOT_FOUND, "{refused:?}");

    rig.world
        .remove_collaborator(&hidden.did, &helper(), at(1_002));
    let after = get_uri(&rig.router, &url, None, &target).await;
    let garbage = url.rsplit_once("token=").unwrap().0.to_owned() + "token=not.a.token";
    assert_eq!(
        after,
        get_uri(&rig.router, &garbage, None, &target).await,
        "a removed member's link"
    );
    assert_eq!(after.0, StatusCode::NOT_FOUND, "{after:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_to_a_param_less_read_has_no_dangling_ampersand() {
    let rig = rig(Mode::Full, Depth::Bare).await;
    let body = json!({ "repo": "{did}", "method": "org.tangled.git.listRefs", "params": {} });
    let url = mint_link_path(&rig, &rig.hidden.did, &owner(), body).await;
    assert!(
        url.starts_with("/xrpc/org.tangled.git.listRefs?token="),
        "{url}"
    );
}

#[tokio::test]
async fn private_git_content_is_not_stored() {
    let world = World::new();
    let repo = site(&world, "cache", Visibility::Private, Depth::Bare, true).await;
    let audience = knot_audience();
    let mut failures = Vec::new();
    for (lxm, query) in [
        ("org.tangled.git.getBlob", "path=README.md"),
        ("org.tangled.git.getArchive", "prefix=cache-main"),
    ] {
        let uri = format!("/xrpc/{lxm}?repo={}&ref=main&{query}", repo.did);
        let get = || {
            let token = jwt(lxm, &owner(), &audience, LIVE);
            Request::get(uri.as_str()).header(header::AUTHORIZATION, token)
        };
        let mut check = |expected, status, headers: &http::HeaderMap| {
            assert_eq!(status, expected, "{lxm}");
            let cache = headers.get(header::CACHE_CONTROL);
            if !cache.is_some_and(|value| value == "no-store") {
                failures.push((lxm, status, cache.cloned()));
            }
        };
        let (status, headers, _) = oneshot(&world.router, get().body(Body::empty()).unwrap()).await;
        check(StatusCode::OK, status, &headers);

        let conditional = get()
            .header(header::IF_NONE_MATCH, &headers[header::ETAG])
            .body(Body::empty())
            .unwrap();
        let (status, headers, _) = oneshot(&world.router, conditional).await;
        check(StatusCode::NOT_MODIFIED, status, &headers);

        if lxm == "org.tangled.git.getArchive" {
            let range = get()
                .header(header::RANGE, "bytes=0-3")
                .body(Body::empty())
                .unwrap();
            let (status, headers, _) = oneshot(&world.router, range).await;
            check(StatusCode::PARTIAL_CONTENT, status, &headers);
        }
    }
    assert!(failures.is_empty(), "expected no-store: {failures:?}");
}

const FOSTER_SECRET: &str = "a foster secret";

fn operator() -> AccountDid {
    account("did:plc:operator")
}

async fn foster_answer(world: &World, request: Request<Body>, did: &RepoDid) -> Answer {
    answer_from(&world.router, request, &[(did.as_str(), "{did}")], NO_DATE).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foster_blob_upload_answers_a_private_repo_like_a_missing_one() {
    let world = World::fostering_administered_by(FOSTER_SECRET, operator());
    let hidden = site(&world, "hidden", Visibility::Private, Depth::Bare, true).await;
    let upload = |did: &RepoDid| {
        let mut request = Request::post(format!(
            "/xrpc/org.tangled.temp.server.uploadBlob?repoDid={did}"
        ))
        .header(header::CONTENT_TYPE, "image/png")
        .body(Body::from(PNG.to_vec()))
        .unwrap();
        request
            .headers_mut()
            .extend(common::basic_auth("admin", FOSTER_SECRET));
        request
    };
    let private = foster_answer(&world, upload(&hidden.did), &hidden.did).await;
    let missing = foster_answer(&world, upload(&ghost()), &ghost()).await;
    assert_eq!(private, missing, "uploadBlob on a native private repo");
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_knot_admin_who_cant_read_a_private_repo_cancels_its_handover_like_a_missing_one() {
    let world = World::fostering_administered_by(FOSTER_SECRET, operator());
    let hidden = site(&world, "hidden", Visibility::Private, Depth::Bare, true).await;
    let job = world
        .layout
        .repo_path(&hidden.did)
        .unwrap()
        .join("tangled.handover.json");
    std::fs::write(&job, b"{}").unwrap();
    let cancel = |did: &RepoDid| {
        let lxm = "org.tangled.temp.server.cancelHandover";
        let auth = jwt(lxm, &operator(), &knot_audience(), LIVE);
        let body = json!({ "repoDid": did }).to_string();
        request(
            "POST",
            &format!("/xrpc/{lxm}"),
            Some(&auth),
            Some("application/json"),
            body,
        )
    };
    let private = foster_answer(&world, cancel(&hidden.did), &hidden.did).await;
    let missing = foster_answer(&world, cancel(&ghost()), &ghost()).await;
    assert_eq!(private, missing, "cancelHandover on a private repo");
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
    assert!(
        job.is_file(),
        "the private repo's handover job is still there"
    );
}

async fn seed(world: &World, repo: &RepoDid, owner: &str, name: &str) -> (StatusCode, String) {
    let (status, body) = common::post_raw(
        world,
        "/xrpc/org.tangled.temp.server.seedRepo",
        common::basic_auth("admin", FOSTER_SECRET),
        json!({
            "repoDid": repo,
            "records": [],
            "manifest": {
                "$type": "org.tangled.repo.manifest",
                "declaration": { "owner": owner, "name": name },
            },
        }),
    )
    .await;
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foster_seed_never_takes_over_a_private_repo_or_its_name() {
    let world = World::fostering_administered_by(FOSTER_SECRET, operator());
    let neighbour = knot_types::OwnerDid::from(neighbour());
    let hidden = RepoDid::new("did:plc:vaultfixture").unwrap();
    world.layout.create(&hidden).unwrap();
    let name = knot_types::RepoName::new("vault").unwrap();
    world.register_for(&neighbour, &hidden, &name, Visibility::Private);
    let mine = site(&world, "mine", Visibility::Private, Depth::Bare, true).await;
    let fresh = RepoDid::new("did:plc:freshshadow").unwrap();

    for (repo, owner, name, expected) in [
        (&hidden, neighbour.as_str(), "vault", StatusCode::NOT_FOUND),
        (&fresh, neighbour.as_str(), "vault", StatusCode::NOT_FOUND),
        (&fresh, owner().as_str(), "mine", StatusCode::CONFLICT),
    ] {
        let (status, body) = seed(&world, repo, owner, name).await;
        assert_eq!(status, expected, "seeding {owner}/{name} as {repo}: {body}");
        if expected == StatusCode::NOT_FOUND {
            assert!(body.contains("RepoNotFound"), "{body}");
        }
    }
    let index = &world.state.index;
    let rkey = |name: &str| knot_types::RepoRkey::new(name).unwrap();
    let mine_owner = knot_types::OwnerDid::from(owner());
    assert_eq!(
        index.resolve_repo(&neighbour, &rkey("vault")),
        Resolved::Ready(Some(hidden.clone()))
    );
    assert_eq!(
        index.resolve_repo(&mine_owner, &rkey("mine")),
        Resolved::Ready(Some(mine.did.clone()))
    );
    assert_eq!(
        index.visibility_of(&hidden),
        Resolved::Ready(Some(Visibility::Private))
    );
    assert_eq!(index.is_fostered(&hidden), Resolved::Ready(false));
    assert_eq!(index.owner_of(&fresh), Resolved::Ready(None));
}
