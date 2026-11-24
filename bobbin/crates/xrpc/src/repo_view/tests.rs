use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use bobbin_edge_index::{CoverageWatch, EdgeStore};
use bobbin_record_lru::{CacheCapacity, LruRecordStore};
use bobbin_resolver::RepoIdResolver;
use bobbin_runtime::{RuntimeHasher, SystemClock};
use bobbin_search::{DEFAULT_WRITER_HEAP_BYTES, SearchIndex};
use bobbin_slingshot_client::SlingshotClient;
use bobbin_testkit::{at, did, nsid};
use bobbin_types::{edges::Edge, record::RecordBody};
use jacquard_common::types::string::Cid;
use serde_json::{Value, json};
use tower::ServiceExt;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{path, query_param},
};

use super::*;
use crate::{default_directory, router};

const ENDPOINT: &str = "/xrpc/org.tangled.temp.repo.getRepoView";
const MINIDOC: &str = "/xrpc/blue.microcosm.identity.resolveMiniDoc";
const GET_RECORD: &str = "/xrpc/com.atproto.repo.getRecord";
const OWNER: &str = "did:plc:nel";
const HANDLE: &str = "nel.example.com";
const REPO: &str = "did:plc:reef";
const VIEWER: &str = "did:plc:squid";
const FORK_SOURCE: &str = "did:plc:shore";
const MANIFEST: &str = "org.tangled.repo.manifest";
const GIT_REFS: &str = "org.tangled.git.refs";
const TICKET: &str = "org.tangled.track.ticket";
const COLLABORATOR: &str = "org.tangled.graph.collaborator";
const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";

struct Harness {
    server: MockServer,
    state: AppState,
}

impl Harness {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let state = AppState::new(
            Arc::new(LruRecordStore::new(CacheCapacity::from_bytes(64 * 1024))),
            SlingshotClient::with_default_http(Url::parse(&server.uri()).unwrap()).unwrap(),
            Arc::new(EdgeStore::new(RuntimeHasher::default())),
            Arc::new(CoverageWatch::new()),
            Arc::new(
                SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap(),
            ),
            Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
            Arc::new(default_directory()),
        );
        Self { server, state }
    }

    async fn minidoc(&self, identifier: &str, identity: &str, handle: &str, pds: Option<&str>) {
        let mut body = json!({"did": identity, "handle": handle});
        if let Some(pds) = pds {
            body["pds"] = json!(pds);
        }
        Mock::given(path(MINIDOC))
            .and(query_param("identifier", identifier))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&self.server)
            .await;
    }

    async fn fail_record(&self, repo: &str, collection: &str) {
        Mock::given(path(GET_RECORD))
            .and(query_param("repo", repo))
            .and(query_param("collection", collection))
            .respond_with(ResponseTemplate::new(500))
            .mount(&self.server)
            .await;
    }

    fn claim(&self, repo: &str, owner: &str, name: &str) {
        self.state
            .claims
            .upsert_manifest(&manifest_uri(&did(repo)), &did(owner), name, Vec::new());
        self.state.claims.upsert_declaration(
            &at(&format!("at://{owner}/org.tangled.repo.declaration/{name}")),
            &did(repo),
        );
    }

    fn cache_record(&self, repo: &str, collection: &str, rkey: &str, value: Value) {
        let record = record(repo, collection, rkey, value);
        self.state.records.put(record.uri.clone(), Arc::new(record));
    }

    fn edge(&self, kind: &str, repo: &str, collection: &str, rkey: &str) -> AtUri {
        let source = at(&format!("at://{repo}/{collection}/{rkey}"));
        self.state.edges.add(Edge {
            kind: nsid(kind),
            subject: SubjectRef::Did(did(REPO)),
            source: source.clone(),
            sort_micros: 0,
        });
        source
    }

    async fn get(&self, query: &str) -> (StatusCode, Value) {
        let request = Request::get(format!("{ENDPOINT}?{query}"))
            .body(Body::empty())
            .unwrap();
        let response = router(self.state.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.headers()[CACHE_CONTROL], "private, no-store");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }
}

fn manifest(owner: &str, name: &str) -> Value {
    json!({
        "$type": MANIFEST,
        "declaration": {"owner": owner, "name": name},
        "createdAt": "2026-11-10T00:00:00Z"
    })
}

fn fork_manifest() -> Value {
    let mut repo = manifest(OWNER, "Shell-Cove");
    repo["source"] = json!({"$type": "org.tangled.repo.defs#sourceTangled", "did": FORK_SOURCE});
    repo
}

fn record(repo: &str, collection: &str, rkey: &str, value: Value) -> RecordBody {
    RecordBody {
        uri: at(&format!("at://{repo}/{collection}/{rkey}")),
        cid: Cid::new_owned(CID.as_bytes()).unwrap(),
        value: value.to_string().into(),
    }
}

#[tokio::test]
async fn public_view_batches_repo_chrome_and_matches_legacy_count_semantics() {
    let h = Harness::new().await;
    h.minidoc(HANDLE, OWNER, HANDLE, None).await;
    h.minidoc(
        REPO,
        REPO,
        "reef.example.com",
        Some("https://foster.example/"),
    )
    .await;
    h.minidoc(
        "did:plc:upstream",
        "did:plc:upstream",
        "upstream.example.com",
        None,
    )
    .await;
    h.claim(REPO, OWNER, "shell-cove");
    h.claim(FORK_SOURCE, "did:plc:upstream", "origin");
    h.cache_record(REPO, MANIFEST, "self", fork_manifest());
    h.cache_record(
        FORK_SOURCE,
        MANIFEST,
        "self",
        manifest("did:plc:upstream", "Origin"),
    );
    h.cache_record(
        REPO,
        GIT_REFS,
        "self",
        json!({"$type": GIT_REFS, "defaultBranch": "trunk", "refs": {"$bytes": ""}}),
    );

    let star = StarRecord::NSID;
    let sub = "org.tangled.feed.subscription";
    h.edge(star, VIEWER, star, "one");
    h.edge(star, VIEWER, star, "two");
    h.edge(star, OWNER, star, "one");
    h.edge(sub, VIEWER, sub, "one");
    h.edge(crate::SUBSCRIPTION_IGNORE_KIND, VIEWER, sub, "two");
    let collaborator = h.edge(COLLABORATOR, REPO, COLLABORATOR, VIEWER);
    for fork in ["did:plc:a", "did:plc:b", "did:plc:c", "did:plc:d"] {
        h.edge(REPO_SOURCE_EDGE_KIND, fork, MANIFEST, "self");
    }
    for (kind, key, status) in [
        (TICKET_ISSUE_KIND, "open-issue", TicketStateKind::Open),
        (TICKET_ISSUE_KIND, "closed-issue", TicketStateKind::Closed),
        (TICKET_PULL_KIND, "open-pull", TicketStateKind::Open),
        (TICKET_PULL_KIND, "other-pull", TicketStateKind::Open),
        (TICKET_PULL_KIND, "last-pull", TicketStateKind::Open),
        (TICKET_PULL_KIND, "merged-pull", TicketStateKind::Completed),
    ] {
        let uri = h.edge(kind, REPO, TICKET, key);
        h.state.edges.refresh_ticket_counts(&uri, status);
    }

    let (status, body) = h
        .get(&format!("owner={HANDLE}&name=Shell-Cove&viewer={VIEWER}"))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["owner"], json!({"did": OWNER, "handle": HANDLE}));
    assert_eq!(body["repo"]["uri"], format!("at://{REPO}/{MANIFEST}/self"));
    assert_eq!(body["repo"]["value"]["declaration"]["name"], "Shell-Cove");
    assert_eq!(body["repo"]["git"]["defaultBranch"], "trunk");
    assert_eq!(body["repo"]["git"]["isEmpty"], true);
    assert_eq!(
        body["counts"],
        json!({"stars": 2, "issues": 1, "pulls": 3, "forks": 4})
    );
    assert_eq!(
        body["source"],
        json!({"ownerHandle": "upstream.example.com", "name": "Origin"})
    );
    assert_eq!(body["repoPds"], "https://foster.example/");
    assert_eq!(body["public"], true);
    assert_eq!(body["complete"], true);
    assert!(matches!(
        body["viewer"]["starRkey"].as_str(),
        Some("one" | "two")
    ));
    assert_eq!(body["viewer"]["subscriptionRkey"], "two");
    assert_eq!(body["viewer"]["role"], "collaborator");

    let (_, anonymous) = h.get(&format!("owner={OWNER}&name=shell-cove")).await;
    assert!(anonymous.get("viewer").is_none());
    assert_eq!(anonymous["repo"], body["repo"]);
    let (_, owner) = h
        .get(&format!("owner={HANDLE}&name=shell-cove&viewer={OWNER}"))
        .await;
    assert_eq!(owner["viewer"]["role"], "owner");

    h.state.edges.remove_source(&collaborator);
    let (_, removed) = h
        .get(&format!("owner={HANDLE}&name=shell-cove&viewer={VIEWER}"))
        .await;
    assert_eq!(removed["viewer"]["role"], "none");
}

#[tokio::test]
async fn canonical_only_resolves_a_real_repo_without_starting_enrichment() {
    let h = Harness::new().await;
    h.minidoc(OWNER, OWNER, HANDLE, None).await;
    h.claim(REPO, OWNER, "shell-cove");
    h.cache_record(REPO, MANIFEST, "self", manifest(OWNER, "Shell-Cove"));
    Mock::given(path(MINIDOC))
        .and(query_param("identifier", REPO))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&h.server)
        .await;
    Mock::given(path(GET_RECORD))
        .and(query_param("collection", GIT_REFS))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&h.server)
        .await;
    let (status, redirect) = h
        .get(&format!("owner={OWNER}&name=shell-cove&canonicalOnly=true"))
        .await;
    assert_eq!(status, StatusCode::OK, "{redirect}");
    assert_eq!(redirect, json!({"redirect": HANDLE}));
    let (status, missing) = h
        .get(&format!("owner={OWNER}&name=missing&canonicalOnly=true"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["error"], "RecordNotFound");
}

#[tokio::test]
async fn failures_are_distinct_from_authoritative_absences() {
    let h = Harness::new().await;
    h.minidoc(OWNER, OWNER, HANDLE, None).await;
    h.claim(REPO, OWNER, "shell-cove");
    h.claim("did:plc:broken", OWNER, "broken");
    h.cache_record(REPO, MANIFEST, "self", fork_manifest());
    let (status, missing) = h.get(&format!("owner={OWNER}&name=shell-cove")).await;
    assert_eq!(status, StatusCode::OK, "{missing}");
    assert_eq!(missing["complete"], true);
    assert!(missing.get("source").is_none());
    assert!(missing.get("repoPds").is_none());
    assert!(missing["repo"].get("git").is_none());
    assert_eq!(
        missing["counts"],
        json!({"stars": 0, "issues": 0, "pulls": 0, "forks": 0})
    );
    h.claim(FORK_SOURCE, OWNER, "origin");
    h.fail_record(FORK_SOURCE, MANIFEST).await;
    let (status, partial) = h.get(&format!("owner={OWNER}&name=shell-cove")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(partial["complete"], false);
    assert_eq!(partial["counts"], missing["counts"]);
    assert!(partial.get("source").is_none());
    assert_eq!(partial["repo"], missing["repo"]);

    h.fail_record(REPO, GIT_REFS).await;
    let (status, broken) = h.get(&format!("owner={OWNER}&name=shell-cove")).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(broken["error"], "UpstreamFailed");
    h.fail_record("did:plc:broken", MANIFEST).await;
    let (status, broken) = h
        .get(&format!("owner={OWNER}&name=broken&canonicalOnly=true"))
        .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(broken["error"], "UpstreamFailed");
}

#[tokio::test]
async fn fork_source_keeps_owner_did_only_on_authoritative_absence() {
    let h = Harness::new().await;
    h.claim(FORK_SOURCE, OWNER, "origin");
    h.cache_record(FORK_SOURCE, MANIFEST, "self", manifest(OWNER, "Origin"));
    let fork = serde_json::from_value(fork_manifest()).unwrap();
    let source = fork_source(&h.state, &fork).await.unwrap().unwrap();
    assert_eq!(source.owner_handle.as_str(), OWNER);
    assert_eq!(source.name, "Origin");

    Mock::given(path(MINIDOC))
        .and(query_param("identifier", OWNER))
        .respond_with(ResponseTemplate::new(500))
        .mount(&h.server)
        .await;
    assert!(matches!(
        fork_source(&h.state, &fork).await,
        Err(XrpcError::UpstreamUnavailable(_))
    ));
}

#[tokio::test]
async fn final_visibility_rechecks_access_and_latches_private_counts() {
    let h = Harness::new().await;
    h.claim(REPO, OWNER, "shell-cove");
    let owner = did(OWNER);
    let repo = did(REPO);
    let stars = EdgeKey::new(nsid_static(StarRecord::NSID), SubjectRef::Did(repo.clone()));
    let anonymous = RepoAccess::resolve(&h.state, &owner, "shell-cove", None).unwrap();
    let mut authorized = RepoAccess::resolve(&h.state, &owner, "shell-cove", Some(&owner)).unwrap();

    assert!(authorized.record_actor().is_none());
    let private = &h.state.private;
    private.note_space(Url::parse("https://knot.example/").unwrap(), &repo, None);
    private.put_record(
        &repo,
        record(REPO, MANIFEST, "self", manifest(OWNER, "Shell-Cove")),
    );
    assert!(matches!(
        anonymous.finish(None, &owner, &stars),
        Err(XrpcError::NotFound)
    ));
    repo_counts(&mut authorized, &stars).unwrap();
    private.drop_space(&repo);
    let visibility = authorized
        .finish(Some(&did(VIEWER)), &owner, &stars)
        .unwrap();
    assert!(!visibility.public);
    assert!(visibility.viewer.is_none());
}

#[tokio::test]
async fn private_view_uses_verified_actor_and_never_treats_bad_counts_as_zero() {
    let h = Harness::new().await;
    h.minidoc(OWNER, OWNER, HANDLE, None).await;
    let private = &h.state.private;
    private.note_space(
        Url::parse("https://knot.example/").unwrap(),
        &did(REPO),
        None,
    );
    private.put_record(
        &did(REPO),
        record(REPO, MANIFEST, "self", manifest(OWNER, "Shell-Cove")),
    );
    private.put_record(
        &did(REPO),
        record(REPO, COLLABORATOR, VIEWER, json!({"$type": COLLABORATOR})),
    );
    let (status, hidden) = h
        .get(&format!(
            "owner={OWNER}&name=shell-cove&viewer={OWNER}&canonicalOnly=true"
        ))
        .await;
    let (_, unknown) = h.get(&format!("owner={OWNER}&name=unknown")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{hidden}");
    assert_eq!(hidden, unknown);
    h.claim(REPO, OWNER, "shell-cove");
    assert_eq!(
        h.get(&format!("owner={OWNER}&name=shell-cove&viewer={VIEWER}"))
            .await,
        (status, hidden)
    );

    for (key, state, pull) in [
        ("one", "open", false),
        ("two", "closed", false),
        ("three", "open", true),
    ] {
        let mut ticket = json!({
            "$type": TICKET,
            "title": {"$type": "org.tangled.markup.markdown#inline", "text": key},
            "state": state,
            "createdAt": "2026-11-10T00:00:00Z"
        });
        if pull {
            ticket["targetBranch"] = json!("main");
        }
        private.put_record(&did(REPO), record(REPO, TICKET, key, ticket));
    }
    let query = |viewer: &str| {
        serde_json::from_value(json!({"owner": OWNER, "name": "shell-cove", "viewer": viewer}))
            .unwrap()
    };
    let authorized = load_repo_view(&h.state, Some(&did(VIEWER)), query(VIEWER))
        .await
        .unwrap();
    let authorized = serde_json::to_value(authorized).unwrap();
    assert_eq!(
        authorized["counts"],
        json!({"stars": 0, "issues": 1, "pulls": 1, "forks": 0})
    );
    assert_eq!(authorized["public"], false);
    assert_eq!(authorized["viewer"]["role"], "collaborator");
    assert_eq!(authorized["complete"], true);

    let other = load_repo_view(&h.state, Some(&did(OWNER)), query(VIEWER))
        .await
        .unwrap();
    assert!(serde_json::to_value(other).unwrap().get("viewer").is_none());

    private.put_record(
        &did(REPO),
        record(REPO, TICKET, "bad", json!({"$type": TICKET})),
    );
    let damaged = load_repo_view(&h.state, Some(&did(OWNER)), query(OWNER)).await;
    assert!(matches!(damaged, Err(XrpcError::InvalidRecord(_))));
}
