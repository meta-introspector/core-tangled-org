use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use bobbin_edge_index::{CoverageWatch, EdgeStore, InviteIndex};
use bobbin_knot_proxy::KnotHost;
use bobbin_runtime::{Clock, WsTransport};
use bobbin_types::knot_acl::{KnotHostKey, host_to_knot_did};
use futures::StreamExt;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use tokio_util::sync::CancellationToken;

use tokio::sync::mpsc;

use crate::client::{
    AclEntry, Completeness, InviteEntry, KnotClient, KnotClientError, Listing, knot_endpoint,
};
use crate::firehose::{InviteOp, InviteTarget};
use crate::gate::CapabilityGate;
use crate::registry::KnotRegistry;
use crate::roster::{AclKind, Applied, Assertion, Roster, Scope, Source};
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
    pub invites: Arc<InviteIndex>,
    pub coverage: Arc<CoverageWatch>,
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
            let discovered = self.coverage.snapshot().is_ready();
            self.discover(&mut subscribed, &mut unspawnable).await;
            if discovered {
                self.invites.all_knots_discovered();
            }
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
        candidates
            .iter()
            .filter_map(|host| host_to_knot_did(host.as_str()))
            .for_each(|knot| self.invites.awaiting(knot));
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
            self.invites.clone(),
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
            roster: roster.clone(),
        };
        let stream_endpoint = endpoint.clone();
        let stream_cursor = crate::stream::Cursor::start(feed);
        tokio::spawn(async move {
            run_stream(&stream_cfg, &stream_endpoint, stream_cursor, &handlers).await;
        });

        let client = self.client.clone();
        let registry = self.registry.clone();
        let invites = self.invites.clone();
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
                invites: &invites,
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
    roster: Arc<Mutex<Roster>>,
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

    fn invite_op(&self, op: InviteOp) {
        let InviteOp {
            target,
            invitee,
            offer,
        } = op;
        let scope = match &target {
            InviteTarget::Knot => Scope::Knot,
            InviteTarget::Repo(repo) => Scope::Repo(repo),
        };
        let mut roster = self.roster.lock();
        match offer {
            Some(offer) => roster.apply(
                Assertion::Invite {
                    scope,
                    invited_by: offer.invited_by,
                },
                invitee,
                offer.offered_at,
                Source::Firehose,
            ),
            None => roster.retire(AclKind::invite(scope), invitee),
        }
    }
}

struct ReconcileCtx<'a> {
    client: &'a KnotClient,
    endpoint: &'a KnotHost,
    knot: &'a Did<DefaultStr>,
    host: &'a KnotHostKey,
    registry: &'a KnotRegistry,
    invites: &'a InviteIndex,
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
    let horizon = ctx.roster.lock().applied();
    futures::stream::iter(batch.repos)
        .for_each(|repo| async move {
            reconcile_repo_once(ctx, &repo, horizon).await;
        })
        .await;
}

async fn reconcile_once(ctx: &ReconcileCtx<'_>) {
    let horizon = ctx.roster.lock().applied();

    let members = ctx.client.list_members(ctx.endpoint, ctx.knot).await;
    reconcile_listing(ctx, Scope::Knot, members, horizon);

    let invited = ctx.client.list_member_invites(ctx.endpoint, ctx.knot).await;
    let offers = reconcile_listing(ctx, Scope::Knot, invited, horizon);

    let repo_offers = futures::stream::iter(ctx.registry.repos(ctx.host))
        .then(|repo| async move { reconcile_repo_once(ctx, &repo, horizon).await })
        .fold(
            Completeness::Complete,
            |all, one| async move { all.and(one) },
        )
        .await;

    if offers.and(repo_offers) == Completeness::Complete {
        ctx.invites.backfilled(ctx.knot);
    }

    ctx.roster.lock().purge_legacy();
}

async fn reconcile_repo_once(
    ctx: &ReconcileCtx<'_>,
    repo: &Did<DefaultStr>,
    horizon: Applied,
) -> Completeness {
    let collaborators = ctx.client.list_collaborators(ctx.endpoint, repo).await;
    reconcile_listing(ctx, Scope::Repo(repo), collaborators, horizon);

    let invited = ctx
        .client
        .list_collaborator_invites(ctx.endpoint, repo)
        .await;
    reconcile_listing(ctx, Scope::Repo(repo), invited, horizon)
}

trait Listed {
    fn kind(scope: Scope<'_>) -> AclKind<'_>;
    fn subject(&self) -> &Did<DefaultStr>;
    fn apply_to(self, roster: &mut Roster, scope: Scope<'_>, source: Source);
}

impl Listed for AclEntry {
    fn kind(scope: Scope<'_>) -> AclKind<'_> {
        AclKind::acl(scope)
    }

    fn subject(&self) -> &Did<DefaultStr> {
        &self.subject
    }

    fn apply_to(self, roster: &mut Roster, scope: Scope<'_>, source: Source) {
        roster.apply(Assertion::Acl(scope), self.subject, self.created_at, source);
    }
}

impl Listed for InviteEntry {
    fn kind(scope: Scope<'_>) -> AclKind<'_> {
        AclKind::invite(scope)
    }

    fn subject(&self) -> &Did<DefaultStr> {
        &self.subject
    }

    fn apply_to(self, roster: &mut Roster, scope: Scope<'_>, source: Source) {
        roster.apply(
            Assertion::Invite {
                scope,
                invited_by: self.added_by,
            },
            self.subject,
            self.created_at,
            source,
        );
    }
}

fn reconcile_listing<T: Listed>(
    ctx: &ReconcileCtx<'_>,
    scope: Scope<'_>,
    listing: Result<Listing<T>, KnotClientError>,
    horizon: Applied,
) -> Completeness {
    let kind = T::kind(scope);
    let Listing {
        entries,
        completeness,
    } = match listing {
        Ok(listing) => listing,
        Err(KnotClientError::NotFound) if kind.is_invite() => return Completeness::Complete,
        Err(err) => {
            warn_unreadable(ctx, kind, &err);
            return Completeness::Truncated;
        }
    };
    let present: HashSet<Did<DefaultStr>> = entries
        .iter()
        .map(|entry| entry.subject().clone())
        .collect();
    let mut guard = ctx.roster.lock();
    entries
        .into_iter()
        .for_each(|entry| entry.apply_to(&mut guard, scope, Source::Listing(horizon)));
    if completeness == Completeness::Complete {
        guard.reap(kind, &present, horizon);
    }
    completeness
}

fn warn_unreadable(ctx: &ReconcileCtx<'_>, kind: AclKind<'_>, err: &KnotClientError) {
    tracing::warn!(
        host = %ctx.host,
        repo = ?kind.scope.repo().map(|repo| repo.as_ref()),
        listing = kind.listing(),
        error = %err,
        "knot reconcile failed"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::authority;
    use bobbin_edge_index::Offer;
    use bobbin_runtime::{ReqwestHttp, RuntimeHasher, SystemClock, UnixMicros};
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
        invites: Arc<InviteIndex>,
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
                invites: &self.invites,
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
        let invites = Arc::new(InviteIndex::new());
        let knot_did = host_to_knot_did(host.as_str()).unwrap();
        let roster = Arc::new(Mutex::new(Roster::new(
            store.clone(),
            invites.clone(),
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
            invites,
            roster,
            client,
        }
    }

    const MEMBER_INVITES: &str = "sh.tangled.knot.listMemberInvites";

    async fn serve(h: &Harness, endpoint: &str, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path(format!("/xrpc/{endpoint}")))
            .respond_with(response)
            .mount(&h.server)
            .await;
    }

    fn offers(invitees: &[&str]) -> serde_json::Value {
        json!({
            "items": invitees
                .iter()
                .map(|invitee| json!({
                    "subject": invitee,
                    "addedBy": "did:plc:akshay",
                    "createdAt": "2026-06-04T00:00:00Z"
                }))
                .collect::<Vec<serde_json::Value>>()
        })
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
    async fn reconcile_backfills_outstanding_member_invites() {
        let h = harness().await;
        serve(
            &h,
            MEMBER_INVITES,
            ResponseTemplate::new(200).set_body_json(offers(&["did:plc:limpet", "did:plc:olaren"])),
        )
        .await;

        reconcile_once(&h.ctx()).await;

        assert_eq!(h.invites.outstanding(&did("did:plc:olaren")).len(), 1);
        let offer = h.invites.outstanding(&did("did:plc:limpet")).remove(0).1;
        assert_eq!(offer.invited_by, did("did:plc:akshay"));
        assert_eq!(offer.offered_at, UnixMicros::new(1_780_531_200_000_000));
    }

    #[tokio::test]
    async fn completed_backfill_stops_knot_being_pending() {
        let h = harness().await;
        h.invites.awaiting(h.knot.clone());
        h.invites.all_knots_discovered();
        assert_eq!(h.invites.pending(), vec![h.knot.clone()]);

        serve(
            &h,
            MEMBER_INVITES,
            ResponseTemplate::new(200).set_body_json(offers(&[])),
        )
        .await;
        reconcile_once(&h.ctx()).await;

        assert!(h.invites.pending().is_empty());
    }

    #[tokio::test]
    async fn knot_without_invite_listings_stops_being_pending() {
        let h = harness().await;
        h.invites.awaiting(h.knot.clone());
        h.invites.all_knots_discovered();

        serve(&h, MEMBER_INVITES, ResponseTemplate::new(404)).await;
        reconcile_once(&h.ctx()).await;

        assert!(
            h.invites.pending().is_empty(),
            "knots predating invite listings won't list offers or stream them, so bobbin has read all it can"
        );
    }

    #[tokio::test]
    async fn failed_backfill_leaves_only_its_own_knot_pending() {
        let h = harness().await;
        h.invites.awaiting(h.knot.clone());
        h.invites.awaiting(did("did:web:knot.nel.pet"));
        h.invites.backfilled(&did("did:web:knot.nel.pet"));
        h.invites.all_knots_discovered();

        serve(&h, MEMBER_INVITES, ResponseTemplate::new(500)).await;
        reconcile_once(&h.ctx()).await;

        assert_eq!(
            h.invites.pending(),
            vec![h.knot.clone()],
            "bobbin puts unreadable knots into pending, and answers anyway"
        );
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
        {
            let mut roster = h.roster.lock();
            let taken = roster.applied();
            roster.apply(
                Assertion::Acl(Scope::Knot),
                stayed,
                UnixMicros::new(1_000_000),
                Source::Listing(taken),
            );
        }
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

    fn test_handlers(roster: Arc<Mutex<Roster>>, acl: mpsc::Sender<Nudge>) -> KnotHandlers {
        KnotHandlers {
            host: KnotHostKey::new("oyster.cafe"),
            acl,
            roster,
        }
    }

    #[tokio::test]
    async fn handlers_nudge_full_for_roster_changes() {
        let h = harness().await;
        let (tx, mut rx) = mpsc::channel(4);
        let handlers = test_handlers(h.roster.clone(), tx);
        handlers.roster_changed();
        handlers.roster_changed();
        assert!(matches!(rx.try_recv(), Ok(Nudge::Full)));
        assert!(matches!(rx.try_recv(), Ok(Nudge::Full)));
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn handlers_nudge_repo_for_repo_roster_changes() {
        let h = harness().await;
        let (tx, mut rx) = mpsc::channel(4);
        let handlers = test_handlers(h.roster.clone(), tx);
        handlers.repo_roster_changed(&did("did:plc:scallop"));
        assert_eq!(rx.try_recv(), Ok(Nudge::Repo(did("did:plc:scallop"))),);
    }

    #[tokio::test]
    async fn handlers_apply_firehose_invite_straight_to_roster() {
        let h = harness().await;
        let (tx, _rx) = mpsc::channel(4);
        let handlers = test_handlers(h.roster.clone(), tx);
        let invitee = did("did:plc:limpet");

        handlers.invite_op(InviteOp {
            target: InviteTarget::Knot,
            invitee: invitee.clone(),
            offer: Some(Offer {
                invited_by: did("did:plc:akshay"),
                offered_at: UnixMicros::new(1_780_272_000_000_000),
            }),
        });
        assert_eq!(h.invites.outstanding(&invitee).len(), 1);

        handlers.invite_op(InviteOp {
            target: InviteTarget::Knot,
            invitee: invitee.clone(),
            offer: None,
        });
        assert!(
            h.invites.outstanding(&invitee).is_empty(),
            "firehose delete withdraws offer it created"
        );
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
            invites,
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
        let loop_invites = invites.clone();
        let loop_cancel = cancel.clone();
        let task = tokio::spawn(async move {
            let ctx = ReconcileCtx {
                client: &client,
                endpoint: &endpoint,
                knot: &knot,
                host: &loop_host,
                registry: &loop_registry,
                invites: &loop_invites,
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
