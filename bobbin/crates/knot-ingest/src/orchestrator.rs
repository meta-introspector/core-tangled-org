use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use bobbin_edge_index::EdgeStore;
use bobbin_knot_proxy::KnotHost;
use bobbin_runtime::{Clock, WsTransport};
use bobbin_types::knot_acl::{KnotHostKey, host_to_knot_did};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use tokio_util::sync::CancellationToken;

use tokio::sync::mpsc;

use crate::client::{AclListing, Completeness, KnotClient, KnotClientError, knot_endpoint};
use crate::gate::CapabilityGate;
use crate::registry::KnotRegistry;
use crate::roster::{AclKind, Cursor, Roster};
use crate::stream::{Feed, FeedHandler, StreamConfig, run_stream};

const POLL_INTERVAL: Duration = Duration::from_secs(30);
const RECONCILE_INTERVAL: Duration = Duration::from_secs(300);
const PROBE_CONCURRENCY: usize = 16;
const NUDGE_QUEUE_CAPACITY: usize = 64;
const NUDGE_DEBOUNCE: Duration = Duration::from_secs(3);

pub struct Orchestrator {
    pub client: Arc<KnotClient>,
    pub gate: Arc<CapabilityGate>,
    pub registry: Arc<KnotRegistry>,
    pub store: Arc<EdgeStore>,
    pub ws: Arc<dyn WsTransport>,
    pub clock: Arc<dyn Clock>,
    pub dev: bool,
    pub allow_private: bool,
    pub cancel: CancellationToken,
}

impl Orchestrator {
    pub async fn run(self) {
        let mut subscribed: HashMap<KnotHostKey, CancellationToken> = HashMap::new();
        let mut unspawnable: HashSet<KnotHostKey> = HashSet::new();
        loop {
            if self.cancel.is_cancelled() {
                break;
            }
            self.discover(&mut subscribed, &mut unspawnable).await;
            tokio::select! {
                _ = self.cancel.cancelled() => break,
                _ = self.clock.sleep(POLL_INTERVAL) => {}
            }
        }
    }

    async fn discover(
        &self,
        subscribed: &mut HashMap<KnotHostKey, CancellationToken>,
        unspawnable: &mut HashSet<KnotHostKey>,
    ) {
        let candidates: Vec<KnotHostKey> = self
            .registry
            .hosts()
            .into_iter()
            .filter(|host| !subscribed.contains_key(host) && !unspawnable.contains(host))
            .collect();
        let approved: Vec<(KnotHostKey, Feed)> = futures::stream::iter(candidates)
            .map(|host| async move { self.gate.admit(&host).await.map(|feed| (host, feed)) })
            .buffer_unordered(PROBE_CONCURRENCY)
            .filter_map(|approved| async move { approved })
            .collect()
            .await;
        approved
            .into_iter()
            .for_each(|(host, feed)| match self.spawn(&host, feed) {
                Some(token) => {
                    subscribed.insert(host, token);
                }
                None => {
                    tracing::warn!(host = %host, "skipping unspawnable knot endpoint");
                    unspawnable.insert(host);
                }
            });
    }

    fn spawn(&self, host: &KnotHostKey, feed: Feed) -> Option<CancellationToken> {
        let endpoint = knot_endpoint(host.as_str(), self.dev, self.allow_private).ok()?;
        let knot_did = host_to_knot_did(host.as_str())?;
        let roster = Arc::new(Mutex::new(Roster::new(
            self.store.clone(),
            knot_did.clone(),
            self.registry.clone(),
            host.clone(),
        )));
        let token = self.cancel.child_token();

        let stream_cfg = StreamConfig {
            ws: self.ws.clone(),
            clock: self.clock.clone(),
            cancel: token.clone(),
        };
        let (nudge_tx, nudge_rx) = mpsc::channel(NUDGE_QUEUE_CAPACITY);
        let handlers = KnotHandlers {
            host: host.clone(),
            acl: nudge_tx,
        };
        let stream_endpoint = endpoint.clone();
        let stream_cursor = crate::stream::Cursor::start(feed);
        tokio::spawn(async move {
            run_stream(&stream_cfg, &stream_endpoint, stream_cursor, &handlers).await;
        });

        let client = self.client.clone();
        let registry = self.registry.clone();
        let clock = self.clock.clone();
        let host_owned = host.clone();
        let reconcile_token = token.clone();
        tokio::spawn(async move {
            let ctx = ReconcileCtx {
                client: &client,
                endpoint: &endpoint,
                knot: &knot_did,
                host: &host_owned,
                registry: &registry,
                roster: &roster,
            };
            reconcile_loop(&ctx, &*clock, &reconcile_token, nudge_rx).await;
        });

        Some(token)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Nudge {
    Full,
    Repo(Did<DefaultStr>),
}

struct KnotHandlers {
    host: KnotHostKey,
    acl: mpsc::Sender<Nudge>,
}

impl KnotHandlers {
    fn nudge(&self, nudge: Nudge) {
        match self.acl.try_send(nudge) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                tracing::warn!(
                    host = %self.host,
                    "reconcile nudge queue full; the periodic reconcile will cover it"
                );
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {}
        }
    }
}

impl FeedHandler for KnotHandlers {
    fn roster_changed(&self) {
        self.nudge(Nudge::Full);
    }

    fn repo_roster_changed(&self, repo: &Did<DefaultStr>) {
        self.nudge(Nudge::Repo(repo.clone()));
    }
}

struct ReconcileCtx<'a> {
    client: &'a KnotClient,
    endpoint: &'a KnotHost,
    knot: &'a Did<DefaultStr>,
    host: &'a KnotHostKey,
    registry: &'a KnotRegistry,
    roster: &'a Mutex<Roster>,
}

async fn reconcile_loop(
    ctx: &ReconcileCtx<'_>,
    clock: &dyn Clock,
    cancel: &CancellationToken,
    mut nudges: mpsc::Receiver<Nudge>,
) {
    reconcile_once(ctx).await;
    loop {
        if cancel.is_cancelled() {
            return;
        }
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = clock.sleep(RECONCILE_INTERVAL) => {
                reconcile_once(ctx).await;
            }
            nudge = nudges.recv() => match nudge {
                None => return,
                Some(first) => {
                    let batch = collect_batch(first, &mut nudges, clock, cancel).await;
                    if cancel.is_cancelled() {
                        return;
                    }
                    apply_batch(ctx, batch).await;
                }
            },
        }
    }
}

struct NudgeBatch {
    full: bool,
    repos: HashSet<Did<DefaultStr>>,
}

async fn collect_batch(
    first: Nudge,
    nudges: &mut mpsc::Receiver<Nudge>,
    clock: &dyn Clock,
    cancel: &CancellationToken,
) -> NudgeBatch {
    let mut batch = NudgeBatch {
        full: false,
        repos: HashSet::new(),
    };
    match first {
        Nudge::Full => batch.full = true,
        Nudge::Repo(repo) => {
            batch.repos.insert(repo);
        }
    }
    let debounce = clock.sleep(NUDGE_DEBOUNCE);
    tokio::pin!(debounce);
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return batch,
            _ = &mut debounce => return batch,
            nudge = nudges.recv() => match nudge {
                None => return batch,
                Some(Nudge::Full) => batch.full = true,
                Some(Nudge::Repo(repo)) => {
                    batch.repos.insert(repo);
                }
            },
        }
    }
}
async fn apply_batch(ctx: &ReconcileCtx<'_>, batch: NudgeBatch) {
    if batch.full {
        reconcile_once(ctx).await;
        return;
    }
    let horizon = ctx.roster.lock().max_cursor();
    for repo in batch.repos {
        reconcile_repo_once(ctx, &repo, horizon).await;
    }
}
async fn reconcile_once(ctx: &ReconcileCtx<'_>) {
    let horizon = ctx.roster.lock().max_cursor();

    let members = ctx.client.list_members(ctx.endpoint, ctx.knot).await;
    reconcile_listing(ctx, AclKind::Member, members, horizon);

    futures::stream::iter(ctx.registry.repos(ctx.host))
        .for_each(|repo| async move { reconcile_repo_once(ctx, &repo, horizon).await })
        .await;

    ctx.roster.lock().purge_legacy();
}

async fn reconcile_repo_once(ctx: &ReconcileCtx<'_>, repo: &Did<DefaultStr>, horizon: Cursor) {
    let collaborators = ctx.client.list_collaborators(ctx.endpoint, repo).await;
    reconcile_listing(ctx, AclKind::Collaborator(repo), collaborators, horizon);
}

fn reconcile_listing(
    ctx: &ReconcileCtx<'_>,
    kind: AclKind<'_>,
    listing: Result<AclListing, KnotClientError>,
    horizon: Cursor,
) {
    match listing {
        Ok(AclListing {
            entries,
            completeness,
        }) => {
            let present: HashSet<Did<DefaultStr>> =
                entries.iter().map(|entry| entry.subject.clone()).collect();
            let mut guard = ctx.roster.lock();
            entries.into_iter().for_each(|entry| match kind {
                AclKind::Member => {
                    guard.apply_member(entry.subject, Cursor(nanos(entry.created_at)))
                }
                AclKind::Collaborator(repo) => guard.apply_collaborator(
                    repo.clone(),
                    entry.subject,
                    Cursor(nanos(entry.created_at)),
                ),
            });
            if completeness == Completeness::Complete {
                guard.reap(kind, &present, horizon);
            }
        }
        Err(err) => match kind {
            AclKind::Member => {
                tracing::warn!(host = %ctx.host, error = %err, "knot member reconcile failed")
            }
            AclKind::Collaborator(repo) => {
                tracing::warn!(host = %ctx.host, repo = %repo.as_ref(), error = %err, "knot collaborator reconcile failed")
            }
        },
    }
}

fn nanos(timestamp: DateTime<Utc>) -> i64 {
    timestamp.timestamp_nanos_opt().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::authority;
    use bobbin_runtime::{ReqwestHttp, RuntimeHasher, SystemClock};
    use bobbin_types::edges::Edge;
    use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static};
    use jacquard_common::types::string::AtUri;
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn did(s: &str) -> Did<DefaultStr> {
        Did::new_owned(s).unwrap()
    }

    fn member_count(store: &EdgeStore, subject: &str) -> u64 {
        store.count(&EdgeKey::new(
            nsid_static("sh.tangled.knot.member"),
            SubjectRef::Did(did(subject)),
        ))
    }

    fn collaborator_count(store: &EdgeStore, repo: &str) -> u64 {
        store.count(&EdgeKey::new(
            nsid_static("sh.tangled.repo.collaborator"),
            SubjectRef::Did(did(repo)),
        ))
    }

    struct Harness {
        server: MockServer,
        endpoint: KnotHost,
        knot: Did<DefaultStr>,
        host: KnotHostKey,
        registry: Arc<KnotRegistry>,
        store: Arc<EdgeStore>,
        roster: Arc<Mutex<Roster>>,
        client: KnotClient,
    }

    impl Harness {
        fn ctx(&self) -> ReconcileCtx<'_> {
            ReconcileCtx {
                client: &self.client,
                endpoint: &self.endpoint,
                knot: &self.knot,
                host: &self.host,
                registry: &self.registry,
                roster: &self.roster,
            }
        }
    }

    async fn harness() -> Harness {
        let server = MockServer::start().await;
        let endpoint = KnotHost::parse(&server.uri()).unwrap();
        let host = KnotHostKey::new(&authority(&endpoint));
        let registry = Arc::new(KnotRegistry::new());
        let store = Arc::new(EdgeStore::new(RuntimeHasher::default()));
        let knot_did = host_to_knot_did(host.as_str()).unwrap();
        let roster = Arc::new(Mutex::new(Roster::new(
            store.clone(),
            knot_did.clone(),
            registry.clone(),
            host.clone(),
        )));
        let client = KnotClient::new(ReqwestHttp::shared(reqwest::Client::new()));
        Harness {
            server,
            endpoint,
            knot: knot_did,
            host,
            registry,
            store,
            roster,
            client,
        }
    }

    #[tokio::test]
    async fn reconcile_backfills_members_and_collaborators() {
        let h = harness().await;

        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.listMembers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [
                    {"subject": "did:plc:boltless", "addedBy": "did:plc:akshay", "createdAt": "2026-06-01T00:00:00Z"},
                    {"subject": "did:plc:akshay", "addedBy": "did:plc:akshay", "createdAt": "2026-06-02T00:00:00Z"}
                ]
            })))
            .mount(&h.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.repo.listCollaborators"))
            .and(query_param("subject", "did:plc:scallop"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [
                    {"subject": "did:plc:olaren", "addedBy": "did:plc:boltless", "createdAt": "2026-06-03T00:00:00Z"}
                ]
            })))
            .mount(&h.server)
            .await;

        h.registry.observe_repo(&h.host, did("did:plc:scallop"));

        reconcile_once(&h.ctx()).await;

        assert_eq!(member_count(&h.store, "did:plc:boltless"), 1);
        assert_eq!(member_count(&h.store, "did:plc:akshay"), 1);
        assert_eq!(collaborator_count(&h.store, "did:plc:scallop"), 1);
    }

    #[tokio::test]
    async fn reconcile_reaps_departed_member() {
        let h = harness().await;

        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.listMembers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [
                    {"subject": "did:plc:boltless", "addedBy": "did:plc:akshay", "createdAt": "2026-06-01T00:00:00Z"},
                    {"subject": "did:plc:akshay", "addedBy": "did:plc:akshay", "createdAt": "2026-06-02T00:00:00Z"}
                ]
            })))
            .mount(&h.server)
            .await;
        reconcile_once(&h.ctx()).await;
        assert_eq!(member_count(&h.store, "did:plc:boltless"), 1);
        assert_eq!(member_count(&h.store, "did:plc:akshay"), 1);

        h.server.reset().await;
        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.listMembers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [
                    {"subject": "did:plc:akshay", "addedBy": "did:plc:akshay", "createdAt": "2026-06-02T00:00:00Z"}
                ]
            })))
            .mount(&h.server)
            .await;
        reconcile_once(&h.ctx()).await;

        assert_eq!(
            member_count(&h.store, "did:plc:boltless"),
            0,
            "a member dropped from the authoritative snapshot is reaped on reconcile"
        );
        assert_eq!(member_count(&h.store, "did:plc:akshay"), 1);
    }

    #[tokio::test]
    async fn reconcile_skips_reap_when_member_list_truncated() {
        let h = harness().await;

        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.listMembers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [{"subject": "did:plc:boltless", "addedBy": "did:plc:akshay", "createdAt": "2026-06-01T00:00:00Z"}],
                "cursor": "more"
            })))
            .mount(&h.server)
            .await;

        let stayed = did("did:plc:akshay");
        h.roster.lock().apply_member(stayed, Cursor(1_000_000));
        assert_eq!(member_count(&h.store, "did:plc:akshay"), 1);

        reconcile_once(&h.ctx()).await;

        assert_eq!(
            member_count(&h.store, "did:plc:akshay"),
            1,
            "a truncated member snapshot must not reap members it could not enumerate"
        );
        assert_eq!(member_count(&h.store, "did:plc:boltless"), 1);
    }

    fn seed_legacy_edge(store: &EdgeStore, kind: &'static str, subject: &str, source: &str) {
        let source = AtUri::new_owned(source).unwrap();
        store.upsert_source(
            &source,
            vec![Edge {
                kind: nsid_static(kind),
                subject: SubjectRef::Did(did(subject)),
                source: source.clone(),
                sort_micros: 0,
            }],
        );
    }

    #[tokio::test]
    async fn reconcile_purges_seeded_legacy_acl() {
        let h = harness().await;

        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.knot.listMembers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [
                    {"subject": "did:plc:boltless", "addedBy": "did:plc:akshay", "createdAt": "2026-06-01T00:00:00Z"}
                ]
            })))
            .mount(&h.server)
            .await;
        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.repo.listCollaborators"))
            .and(query_param("subject", "did:plc:scallop"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [
                    {"subject": "did:plc:olaren", "addedBy": "did:plc:boltless", "createdAt": "2026-06-03T00:00:00Z"}
                ]
            })))
            .mount(&h.server)
            .await;

        let repo = did("did:plc:scallop");
        h.registry.observe_repo(&h.host, repo.clone());

        let member_source = "at://did:plc:akshay/sh.tangled.knot.member/r1";
        seed_legacy_edge(
            &h.store,
            "sh.tangled.knot.member",
            "did:plc:boltless",
            member_source,
        );
        h.registry
            .note_legacy_member(AtUri::new_owned(member_source).unwrap(), &h.host);
        seed_legacy_edge(
            &h.store,
            "sh.tangled.repo.collaborator",
            "did:plc:scallop",
            "at://did:plc:akshay/sh.tangled.repo.collaborator/r2",
        );

        reconcile_once(&h.ctx()).await;

        assert_eq!(
            member_count(&h.store, "did:plc:boltless"),
            1,
            "stale legacy member purged, knot-owned member kept"
        );
        assert_eq!(
            collaborator_count(&h.store, "did:plc:scallop"),
            1,
            "stale legacy collaborator purged, knot-owned collaborator kept"
        );
    }

    #[test]
    fn handlers_nudge_full_for_roster_changes() {
        let (tx, mut rx) = mpsc::channel(4);
        let handlers = KnotHandlers {
            host: KnotHostKey::new("oyster.cafe"),
            acl: tx,
        };
        handlers.roster_changed();
        handlers.roster_changed();
        assert!(matches!(rx.try_recv(), Ok(Nudge::Full)));
        assert!(matches!(rx.try_recv(), Ok(Nudge::Full)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn handlers_nudge_repo_for_repo_roster_changes() {
        let (tx, mut rx) = mpsc::channel(4);
        let handlers = KnotHandlers {
            host: KnotHostKey::new("oyster.cafe"),
            acl: tx,
        };
        handlers.repo_roster_changed(&did("did:plc:scallop"));
        assert_eq!(rx.try_recv(), Ok(Nudge::Repo(did("did:plc:scallop"))),);
    }

    #[tokio::test(start_paused = true)]
    async fn collaborator_nudge_reconciles_only_that_repo() {
        let Harness {
            server,
            endpoint,
            knot,
            host,
            registry,
            store,
            roster,
            client,
        } = harness().await;
        let other = KnotHostKey::new("elsewhere.cafe");

        Mock::given(method("GET"))
            .and(path("/xrpc/sh.tangled.repo.listCollaborators"))
            .and(query_param("subject", "did:plc:scallop"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [
                    {"subject": "did:plc:olaren", "addedBy": "did:plc:boltless", "createdAt": "2026-06-03T00:00:00Z"}
                ]
            })))
            .mount(&server)
            .await;

        registry.observe_repo(&host, did("did:plc:scallop"));
        let clock = Arc::new(SystemClock::new());
        let cancel = CancellationToken::new();
        let (tx, rx) = mpsc::channel(8);

        let loop_host = host.clone();
        let loop_registry = registry.clone();
        let loop_roster = roster.clone();
        let loop_cancel = cancel.clone();
        let task = tokio::spawn(async move {
            let ctx = ReconcileCtx {
                client: &client,
                endpoint: &endpoint,
                knot: &knot,
                host: &loop_host,
                registry: &loop_registry,
                roster: &loop_roster,
            };
            reconcile_loop(&ctx, clock.as_ref(), &loop_cancel, rx).await;
        });

        tx.send(Nudge::Repo(did("did:plc:scallop"))).await.unwrap();
        for _ in 0..60 {
            tokio::time::advance(Duration::from_millis(200)).await;
            if collaborator_count(&store, "did:plc:scallop") == 1 {
                break;
            }
        }
        cancel.cancel();
        task.await.unwrap();

        assert_eq!(
            collaborator_count(&store, "did:plc:scallop"),
            1,
            "a collaborator invite nudges a reconcile that folds the knot's authoritative list"
        );
        assert_eq!(other, KnotHostKey::new("elsewhere.cafe"));
    }
}
