#![allow(clippy::obfuscated_if_else)]

use std::future::Future;
use std::sync::Arc;

use bobbin_resolver::{NormalizeRepoRefs, normalize_record_fields};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::{FromRequestParts, Query, RawQuery, Request, State, rejection::QueryRejection},
    http::{
        HeaderMap, HeaderName, HeaderValue, Method, StatusCode,
        header::{
            ACCEPT_RANGES, AUTHORIZATION, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_ENCODING,
            CONTENT_LENGTH, CONTENT_RANGE, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG,
            IF_MODIFIED_SINCE, IF_NONE_MATCH, IF_RANGE, LAST_MODIFIED, LOCATION, ORIGIN, RANGE,
            RETRY_AFTER, X_CONTENT_TYPE_OPTIONS,
        },
        request::Parts,
    },
    middleware::{self, Next},
    response::{IntoResponse, Json, Response},
    routing::{MethodRouter, get},
};
pub use bobbin_codesearch::{CodeSearch, CodeSearchError};
use bobbin_edge_index::{
    AvatarIndex, ClaimIndex, Coverage, CoverageWatch, CursorParseError, EdgeItem, EdgePage,
    EdgeStore, InviteIndex, InviteScope, Offer, PageCursor, PageLimit, PageOffset, PageStart,
    PageToken, ParsedCid, Rejection, Settlement, Settlements, SortDir, StateKind, StreamHealth,
    StreamHealthSnapshot, TicketStateKind, TotalCount, Watch,
};
use bobbin_knot_proxy::{FillConfig, KnotProxyError, MirrorProxy, ProxyResponse, TicketAuthors};
use bobbin_languages::LanguageIndex;
use bobbin_record_lru::RecordStore;
use bobbin_resolver::{HydrantClient, IdentityResolveError, IdentityResolver, RepoIdResolver};
use bobbin_runtime::visibility::{Scope as VisibilityScope, Visibility};
use bobbin_runtime::{Clock, ReqwestHttp, UnixMicros};
use bobbin_search::{ActorIndex, ActorIndexError, SearchReader};
use bobbin_slingshot_client::{SlingshotClient, SlingshotError};
use bobbin_space_sync::{
    NotifyRegistration, PrivateFork, PrivateHit, PrivateReader, ServedScope, ServiceSigner,
    track_served, track_updating,
};
use bobbin_types::edges::{
    REPO_SOURCE_EDGE_KIND, SUBSCRIPTION_IGNORE_KIND, normalize_legacy_titles,
};
use bobbin_types::edges::{TICKET_ISSUE_KIND, TICKET_PULL_KIND, ticket_editor};
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static, owner_did_from_aturi};
use bobbin_types::org_tangled::actor::profile::{Profile, ProfileGetRecordOutput, ProfileRecord};
use bobbin_types::org_tangled::feed::comment::{
    Comment as FeedComment, CommentRecord as FeedCommentRecord,
};
use bobbin_types::org_tangled::feed::reaction::{Reaction, ReactionRecord};
use bobbin_types::org_tangled::feed::star::{Star, StarRecord};
use bobbin_types::org_tangled::feed::subscription::SubscriptionRecord;
use bobbin_types::org_tangled::git::refs::{Refs, RefsRecord};
use bobbin_types::org_tangled::graph::collaborator::{Collaborator, CollaboratorRecord};
use bobbin_types::org_tangled::graph::follow::{Follow, FollowRecord};
use bobbin_types::org_tangled::graph::vouch::{Vouch, VouchRecord};
use bobbin_types::org_tangled::key::ssh_key::{SshKey, SshKeyGetRecordOutput, SshKeyRecord};
use bobbin_types::org_tangled::label::definition::{
    Definition as LabelDefinition, DefinitionRecord as LabelDefinitionRecord,
};
use bobbin_types::org_tangled::repo::artifact::{Artifact, ArtifactRecord, ArtifactSubject};
use bobbin_types::org_tangled::repo::manifest::{
    Manifest, ManifestGetRecordOutput, ManifestRecord,
};
use bobbin_types::org_tangled::review::patch::{Patch, PatchRecord};
use bobbin_types::org_tangled::snippet::string::{
    SnippetString, SnippetStringGetRecordOutput, SnippetStringRecord,
};
use bobbin_types::org_tangled::track::ticket::{Ticket, TicketGetRecordOutput, TicketRecord};
use bobbin_types::record::RecordBody;

use futures::Stream;
use futures::stream::{self, StreamExt, TryStreamExt};
use jacquard_axum::service_auth::{self, ServiceAuthConfig};
use jacquard_common::types::datetime::Datetime;
use jacquard_common::types::did::Did;
use jacquard_common::types::handle::Handle;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::{AtUri, Cid};
use jacquard_common::xrpc::XrpcResp;
use jacquard_common::{DefaultStr, IntoStatic};
use jacquard_identity::JacquardResolver;
use serde::{Deserialize, Deserializer, Serialize};
use std::convert::Infallible;
use std::time::Duration;
use thiserror::Error;
use tokio::time::Instant;
use url::form_urlencoded;

use tower::{Layer as _, ServiceExt as _};
use tower_http::classify::ServerErrorsFailureClass;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::trace::{OnFailure, OnResponse, TraceLayer};
use tracing::{Level, Span};

mod actor;
mod auth;
mod authors;
mod backpressure;
mod change_ids;
mod client_address;
mod codesearch;
mod commit_stats;
mod copy;
mod enrich;
mod feed;
mod filter;
mod labels;
mod notices;
mod pocket;
mod profile_activity;
mod recordpath;
mod repo;
mod repo_view;
mod search;
mod seen;
mod view;
mod viewer;

use auth::{OptionalAuth, Private, Verified};
pub use backpressure::{
    AwaitLimiter, AwaitPermit, HeavyLimiter, HeavyPermit, MaxAwaiting, MaxInFlight,
    PerRequestAnonBytes, PressureVerdict, ReservedFloor,
};
use client_address::X_FORWARDED_FOR;
pub use client_address::{ClientAddress, SocketPeer};
use filter::{
    CountFilter, IssueFilter, ListFilter, NoFilter, PullFilter, StateViewQuery, VouchNetworkFilter,
};
pub use labels::Moderation;
pub use pocket::PocketProxy;
pub use seen::Edges;
use trusted_proxies::TrustedProxies;

const DEFAULT_LIMIT: u32 = 50;
const ACTOR_TYPEAHEAD_DEFAULT_LIMIT: u32 = 10;
const ACTOR_TYPEAHEAD_MAX_LIMIT: u32 = 100;
const ACTOR_TYPEAHEAD_MAX_QUERY_BYTES: usize = 253;
const FETCH_CONCURRENCY: usize = 8;
const TANGLED_NSID_PREFIX: &str = "sh.tangled.";
const ORG_TANGLED_NSID_PREFIX: &str = "org.tangled.";
const MAX_OUTSTANDING_OFFERS: usize = 128;

pub type Directory = JacquardResolver<ReqwestHttp>;

#[derive(Clone, Debug, Default)]
pub enum Cors {
    #[default]
    Off,
    Any,
    Origins(Vec<HeaderValue>),
}

#[derive(Debug, Error)]
#[error("{0}")]
pub struct CorsOriginError(String);

impl Cors {
    pub fn parse_env(raw: &str) -> Result<Self, CorsOriginError> {
        Self::from_origins(
            raw.split(',')
                .map(str::trim)
                .filter(|entry| !entry.is_empty()),
        )
    }

    fn from_origins<'a>(
        origins: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, CorsOriginError> {
        let origins: Vec<&str> = origins.into_iter().collect();
        match origins.as_slice() {
            [] => Ok(Self::Off),
            ["*"] => Ok(Self::Any),
            _ if origins.contains(&"*") => Err(CorsOriginError(
                "CORS wildcard `*` cannot be combined with exact origins".into(),
            )),
            _ => origins
                .into_iter()
                .map(|origin| {
                    let url = url::Url::parse(origin).map_err(|e| {
                        CorsOriginError(format!("invalid CORS origin `{origin}`: {e}"))
                    })?;
                    if !matches!(url.scheme(), "http" | "https")
                        || url.origin().ascii_serialization() != origin
                    {
                        return Err(CorsOriginError(format!(
                            "CORS origin must be an exact http(s) origin: `{origin}`"
                        )));
                    }
                    origin
                        .parse()
                        .map_err(|e| CorsOriginError(format!("invalid CORS header: {e}")))
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Self::Origins),
        }
    }
}

impl<'de> Deserialize<'de> for Cors {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let origins = Vec::<String>::deserialize(deserializer)?;
        Self::from_origins(origins.iter().map(String::as_str)).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ViewerOrigins(Vec<HeaderValue>);

impl ViewerOrigins {
    pub fn parse_env(raw: &str) -> Result<Self, CorsOriginError> {
        Cors::parse_env(raw).and_then(Self::exact)
    }

    fn exact(cors: Cors) -> Result<Self, CorsOriginError> {
        match cors {
            Cors::Off => Ok(Self::default()),
            Cors::Origins(origins) => Ok(Self(origins)),
            Cors::Any => Err(CorsOriginError(
                "viewer origins have to be exact origins, not `*`".into(),
            )),
        }
    }

    fn contains(&self, origin: &HeaderValue) -> bool {
        self.0.contains(origin)
    }

    /// the request's origin, when it's one of these and the only one
    fn of<'a>(&self, headers: &'a HeaderMap) -> Option<&'a HeaderValue> {
        let mut origins = headers.get_all(ORIGIN).iter();
        let origin = origins.next().filter(|origin| self.contains(origin))?;
        origins.next().is_none().then_some(origin)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<'de> Deserialize<'de> for ViewerOrigins {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Cors::deserialize(deserializer)
            .and_then(|cors| Self::exact(cors).map_err(serde::de::Error::custom))
    }
}

pub fn default_directory() -> Directory {
    JacquardResolver::new(ReqwestHttp::new(reqwest::Client::new()), Default::default())
}

#[derive(Clone)]
pub struct AppState {
    pub records: Arc<dyn RecordStore>,
    pub slingshot: SlingshotClient,
    pub edges: Edges,
    pub coverage: Arc<CoverageWatch>,
    pub mirror: Option<Arc<MirrorProxy>>,
    pub search: Arc<dyn SearchReader>,
    /// Zoekt-backed code search. `None` when unconfigured, and the endpoint answers 501.
    pub codesearch: Option<Arc<CodeSearch>>,
    pub pocket: Option<Arc<PocketProxy>>,
    pub actors: Arc<ActorIndex>,
    pub resolver: Arc<RepoIdResolver>,
    pub identity: Arc<IdentityResolver>,
    pub directory: Arc<Directory>,
    pub limiter: Option<Arc<HeavyLimiter>>,
    pub awaiting: Arc<AwaitLimiter>,
    await_timeout: Duration,
    update_wait: Duration,
    pub client_address: Arc<ClientAddress>,
    pub settlements: Arc<Settlements>,
    pub invites: Arc<InviteIndex>,
    pub claims: Arc<ClaimIndex>,
    pub ticket_authors: Arc<TicketAuthors>,
    pub languages: Arc<LanguageIndex>,
    pub avatars: Arc<AvatarIndex>,
    /// the ingest stream's liveness, absent when nothing publishes it
    pub stream_health: Option<Arc<StreamHealth>>,
    pub moderation: Option<Moderation>,
    pub hydrant: Option<HydrantClient>,
    private: Private,
    pub signer: Option<Arc<ServiceSigner>>,
    viewer_ttl: Duration,
    clock: Arc<dyn Clock>,
    mirror_notices: Option<notices::MirrorNotices>,
    cors: Cors,
    viewer_origins: ViewerOrigins,
    service_auth_config: service_auth::ServiceAuthConfig<Arc<Directory>>,
    enrich_router: Arc<std::sync::OnceLock<Router>>,
    trending_cache: Arc<tokio::sync::Mutex<Option<(Instant, actor::TrendingCandidates)>>>,
    commit_stats_cache: Arc<commit_stats::CommitStatsCache>,
    change_ids: Arc<change_ids::ChangeIdCache>,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        records: Arc<dyn RecordStore>,
        slingshot: SlingshotClient,
        edges: Arc<EdgeStore>,
        coverage: Arc<CoverageWatch>,
        search: Arc<dyn SearchReader>,
        resolver: Arc<RepoIdResolver>,
        directory: Arc<Directory>,
    ) -> Self {
        let identity = Arc::new(IdentityResolver::with_slingshot(
            slingshot.clone(),
            Arc::new(bobbin_runtime::SystemClock::new()),
            bobbin_runtime::RuntimeHasher::default(),
        ));
        let avatars = Arc::new(AvatarIndex::new(&edges));
        Self {
            records,
            slingshot,
            edges: Edges::new(edges),
            coverage,
            mirror: None,
            search,
            codesearch: None,
            pocket: None,
            actors: Arc::new(ActorIndex::new()),
            resolver,
            identity,
            directory: directory.clone(),
            limiter: None,
            awaiting: Arc::new(AwaitLimiter::new(MaxAwaiting::default())),
            await_timeout: AWAIT_RECORD_TIMEOUT,
            update_wait: SPACE_UPDATE_WAIT,
            client_address: Arc::new(ClientAddress::default()),
            settlements: Arc::new(Settlements::new()),
            invites: Arc::new(InviteIndex::new()),
            claims: Arc::new(ClaimIndex::new()),
            ticket_authors: TicketAuthors::new(
                None,
                Arc::new(bobbin_runtime::SystemClock::new()),
                bobbin_runtime::RuntimeHasher::default(),
                FillConfig::default(),
            ),
            languages: Arc::new(LanguageIndex::new()),
            avatars,
            stream_health: None,
            moderation: None,
            hydrant: None,
            private: Private::default(),
            signer: None,
            viewer_ttl: viewer::DEFAULT_TTL,
            clock: Arc::new(bobbin_runtime::SystemClock::new()),
            mirror_notices: None,
            cors: Cors::Off,
            viewer_origins: ViewerOrigins::default(),
            service_auth_config: ServiceAuthConfig::new(
                Did::new_static("did:web:localhost").unwrap(),
                directory,
            ),
            enrich_router: Arc::new(std::sync::OnceLock::new()),
            trending_cache: Arc::new(tokio::sync::Mutex::new(None)),
            commit_stats_cache: Arc::new(commit_stats::CommitStatsCache::default()),
            change_ids: Arc::new(change_ids::ChangeIdCache::default()),
        }
    }

    fn seen_by(mut self, viewer: Option<&Verified>) -> Self {
        self.edges = self.edges.seen_by(viewer);
        self
    }

    pub(crate) fn anonymous(&self) -> Self {
        self.clone().seen_by(None)
    }

    pub fn with_actors(mut self, actors: Arc<ActorIndex>) -> Self {
        self.actors = actors;
        self
    }
    pub fn with_limiter(mut self, limiter: Option<Arc<HeavyLimiter>>) -> Self {
        self.limiter = limiter;
        self
    }

    pub fn with_max_awaiting(mut self, max: MaxAwaiting) -> Self {
        self.awaiting = Arc::new(AwaitLimiter::new(max));
        self
    }

    pub fn with_await_timeout(mut self, timeout: Duration) -> Self {
        self.await_timeout = timeout;
        self
    }

    pub fn with_update_wait(mut self, wait: Duration) -> Self {
        self.update_wait = wait;
        self
    }

    pub fn with_mirror(mut self, mirror: Option<Arc<MirrorProxy>>) -> Self {
        self.mirror = mirror;
        self
    }

    pub fn with_codesearch(mut self, codesearch: Option<Arc<CodeSearch>>) -> Self {
        self.codesearch = codesearch;
        self
    }

    pub fn with_pocket(mut self, pocket: Option<Arc<PocketProxy>>) -> Self {
        self.pocket = pocket;
        self
    }

    pub fn with_identity(mut self, identity: Arc<IdentityResolver>) -> Self {
        self.identity = identity;
        self
    }

    pub fn with_proxies(mut self, proxies: TrustedProxies) -> Self {
        self.client_address = Arc::new(ClientAddress::new(proxies));
        self
    }

    pub fn with_settlements(mut self, settlements: Arc<Settlements>) -> Self {
        self.settlements = settlements;
        self
    }

    pub fn with_invites(mut self, invites: Arc<InviteIndex>) -> Self {
        self.invites = invites;
        self
    }

    pub fn with_claims(mut self, claims: Arc<ClaimIndex>) -> Self {
        self.claims = claims;
        self
    }

    pub fn with_ticket_authors(mut self, authors: Arc<TicketAuthors>) -> Self {
        self.ticket_authors = authors;
        self
    }

    pub fn with_languages(mut self, languages: Arc<LanguageIndex>) -> Self {
        self.languages = languages;
        self
    }

    pub fn with_avatars(mut self, avatars: Arc<AvatarIndex>) -> Self {
        self.avatars = avatars;
        self
    }

    pub fn with_moderation(mut self, moderation: Option<Moderation>) -> Self {
        self.moderation = moderation;
        self
    }

    pub fn with_hydrant(mut self, hydrant: Option<HydrantClient>) -> Self {
        self.hydrant = hydrant;
        self
    }

    pub fn with_stream_health(mut self, stream_health: Arc<StreamHealth>) -> Self {
        self.stream_health = Some(stream_health);
        self
    }

    pub fn with_cors(mut self, cors: Cors) -> Self {
        self.cors = cors;
        self
    }

    pub fn with_viewer_origins(mut self, origins: ViewerOrigins) -> Self {
        self.viewer_origins = origins;
        self
    }

    pub fn with_service_did(mut self, did: Did) -> Self {
        self.service_auth_config = ServiceAuthConfig::new(did, self.directory.clone());
        self
    }

    pub fn with_private(mut self, private: PrivateReader) -> Self {
        self.private = Private::new(private);
        self.edges = self.edges.with_private(self.private.clone());
        self
    }

    pub fn with_signer(mut self, signer: Option<Arc<ServiceSigner>>) -> Self {
        self.signer = signer;
        self
    }

    pub fn with_viewer_ttl(mut self, ttl: Duration) -> Self {
        self.viewer_ttl = ttl;
        self
    }

    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    pub fn with_mirror_notices(
        mut self,
        mirror: Did,
        registration: Arc<NotifyRegistration>,
        notices: bobbin_space_sync::Notices,
    ) -> Self {
        self.mirror_notices = Some(notices::MirrorNotices {
            mirror,
            registration,
            notices,
        });
        self
    }

    /// for internal xrpc dispatch [`enrich`]
    pub fn self_router(&self) -> Router {
        self.enrich_router
            .get_or_init(|| router(self.anonymous()))
            .clone()
    }

    pub(crate) fn heavy_permit(&self) -> Result<Option<HeavyPermit>, XrpcError> {
        self.limiter.as_ref().map(|l| l.try_enter()).transpose()
    }
}

pub fn router(state: AppState) -> Router {
    router_and_served(state).0
}

// one stock layer can't answer `*` to most origins and credentials to a few
async fn cors_or_not(cors: Option<CorsLayer>, request: Request, next: Next) -> Response {
    match cors {
        Some(cors) => {
            let Ok(response) = cors.layer(next).oneshot(request).await;
            response
        }
        None => next.run(request).await,
    }
}

fn cors_layer(origins: AllowOrigin) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([
            AUTHORIZATION,
            CONTENT_TYPE,
            HeaderName::from_static("atproto-proxy"),
            HeaderName::from_static("atproto-accept-labelers"),
            HeaderName::from_static("range"),
            HeaderName::from_static("if-range"),
            HeaderName::from_static("if-none-match"),
            HeaderName::from_static("if-modified-since"),
        ])
        .expose_headers([
            CONTENT_TYPE,
            RETRY_AFTER,
            HeaderName::from_static("ratelimit-limit"),
            HeaderName::from_static("ratelimit-remaining"),
            HeaderName::from_static("ratelimit-reset"),
        ])
        .max_age(Duration::from_secs(86400))
}

/// the served list is built from the same routes as the router, which stops it from going stale
pub fn router_and_served(state: AppState) -> (Router, Vec<String>) {
    let cors = match &state.cors {
        Cors::Off => None,
        Cors::Any => Some(AllowOrigin::any()),
        Cors::Origins(origins) => Some(AllowOrigin::list(origins.clone())),
    }
    .map(cors_layer);
    let viewer_cors = (!state.viewer_origins.is_empty()).then(|| {
        cors_layer(AllowOrigin::list(state.viewer_origins.0.clone())).allow_credentials(true)
    });
    let routes = Routes::default()
        .route("/xrpc/org.tangled.repo.getRepo", get(get_repo))
        .route("/xrpc/org.tangled.repo.getRepos", get(get_repos))
        .route(
            "/xrpc/org.tangled.repo.getRepoByRepoDid",
            get(get_repo_by_repo_did),
        )
        .route(
            "/xrpc/org.tangled.repo.getReposByRepoDids",
            get(get_repos_by_repo_dids),
        )
        .route(
            "/xrpc/org.tangled.repo.getRepoByName",
            get(get_repo_by_name),
        )
        .route(
            "/xrpc/org.tangled.temp.repo.getRepoByName",
            get(repo::get_repo_by_name),
        )
        .route(
            "/xrpc/org.tangled.temp.identity.resolveActor",
            get(repo::resolve_actor),
        )
        .route(
            "/xrpc/org.tangled.temp.repo.getRepoView",
            get(repo_view::get_repo_view)
                .layer(axum::middleware::map_response(repo_view::no_store)),
        )
        .route("/xrpc/org.tangled.actor.getProfile", get(get_profile))
        .route("/xrpc/org.tangled.actor.getProfiles", get(get_profiles))
        .route(
            "/xrpc/org.tangled.actor.getProfileActivity",
            get(profile_activity::get_profile_activity),
        )
        .route(
            "/xrpc/org.tangled.actor.getTrending",
            get(actor::get_trending),
        )
        .route("/xrpc/org.tangled.track.getTicket", get(get_ticket))
        .route("/xrpc/org.tangled.track.getTickets", get(get_tickets))
        .route(
            "/xrpc/org.tangled.track.getTicketView",
            get(repo::get_ticket_view),
        )
        .route(
            "/xrpc/org.tangled.temp.review.listPatches",
            get(list_patches),
        )
        .route("/xrpc/org.tangled.feed.listStars", get(list_stars))
        .route("/xrpc/org.tangled.feed.countStars", get(count_stars))
        .route("/xrpc/org.tangled.feed.getStar", get(get_star))
        .route("/xrpc/org.tangled.graph.listFollows", get(list_follows))
        .route("/xrpc/org.tangled.graph.countFollows", get(count_follows))
        .route("/xrpc/org.tangled.graph.getFollow", get(get_follow))
        .route("/xrpc/org.tangled.repo.listIssues", get(list_issues))
        .route("/xrpc/org.tangled.repo.countIssues", get(count_issues))
        .route("/xrpc/org.tangled.repo.listPulls", get(list_pulls))
        .route("/xrpc/org.tangled.repo.countPulls", get(count_pulls))
        .route(
            "/xrpc/org.tangled.feed.listComments",
            get(feed::list_comments),
        )
        .route(
            "/xrpc/org.tangled.feed.countComments",
            get(count_feed_comments),
        )
        .route("/xrpc/org.tangled.feed.listReactions", get(list_reactions))
        .route(
            "/xrpc/org.tangled.feed.countReactions",
            get(count_reactions),
        )
        .route(
            "/xrpc/org.tangled.repo.listCollaborators",
            get(list_collaborators),
        )
        .route(
            "/xrpc/org.tangled.repo.countCollaborators",
            get(count_collaborators),
        )
        .route("/xrpc/org.tangled.repo.listRepos", get(list_repos))
        .route("/xrpc/org.tangled.repo.countRepos", get(count_repos))
        .route("/xrpc/org.tangled.repo.countForks", get(count_forks))
        .route("/xrpc/org.tangled.repo.listForks", get(list_forks))
        .route(
            "/xrpc/org.tangled.publicKey.getPublicKey",
            get(get_public_key),
        )
        .route(
            "/xrpc/org.tangled.publicKey.listKeys",
            get(list_public_keys),
        )
        .route(
            "/xrpc/org.tangled.publicKey.countKeys",
            get(count_public_keys),
        )
        .route(
            "/xrpc/org.tangled.feed.getTimeline",
            get(feed::get_timeline),
        )
        .route(
            "/xrpc/org.tangled.graph.listNetworkVouches",
            get(list_network_vouches),
        )
        .route("/xrpc/org.tangled.feed.listStarsBy", get(list_stars_by))
        .route("/xrpc/org.tangled.feed.countStarsBy", get(count_stars_by))
        .route(
            "/xrpc/org.tangled.feed.listReactionsBy",
            get(list_reactions_by),
        )
        .route(
            "/xrpc/org.tangled.feed.countReactionsBy",
            get(count_reactions_by),
        )
        .route(
            "/xrpc/org.tangled.graph.listFollowsBy",
            get(list_follows_by),
        )
        .route(
            "/xrpc/org.tangled.graph.countFollowsBy",
            get(count_follows_by),
        )
        // TODO: bring this back once we have collaborator invite acceptance flow
        // .route(
        //     "/xrpc/org.tangled.repo.listCollaboratorInvitesBy",
        //     get(list_collaborator_invites_by),
        // )
        .route(
            "/xrpc/org.tangled.repo.listArtifactsBy",
            get(list_artifacts_by),
        )
        .route(
            "/xrpc/org.tangled.repo.countArtifactsBy",
            get(count_artifacts_by),
        )
        .route(
            "/xrpc/org.tangled.repo.listCollaboratorsBy",
            get(list_collaborators_by),
        )
        .route(
            "/xrpc/org.tangled.repo.countCollaboratorsBy",
            get(count_collaborators_by),
        )
        .route(
            "/xrpc/org.tangled.feed.listCommentsBy",
            get(list_feed_comments_by),
        )
        .route(
            "/xrpc/org.tangled.feed.countCommentsBy",
            get(count_feed_comments_by),
        )
        .route(
            "/xrpc/org.tangled.label.listDefinitions",
            get(list_label_definitions),
        )
        .route(
            "/xrpc/org.tangled.label.countDefinitions",
            get(count_label_definitions),
        )
        .route("/xrpc/org.tangled.repo.listArtifacts", get(list_artifacts))
        .route(
            "/xrpc/org.tangled.repo.countArtifacts",
            get(count_artifacts),
        )
        .route("/xrpc/org.tangled.string.getString", get(get_string))
        .route("/xrpc/org.tangled.string.listStrings", get(list_strings))
        .route("/xrpc/org.tangled.string.countStrings", get(count_strings))
        .route("/xrpc/org.tangled.search.query", get(search::search_query))
        .route(
            "/xrpc/org.tangled.temp.search.searchCode",
            get(codesearch::search_code),
        )
        .route(
            "/xrpc/org.tangled.query.enrichResponse",
            axum::routing::post(enrich::enrich),
        )
        .route(
            "/xrpc/org.tangled.actor.searchActorsTypeahead",
            get(search_actors_typeahead),
        )
        .route("/_ready", get(get_ready))
        .route("/xrpc/org.tangled.bobbin.getCoverage", get(get_coverage))
        .route("/xrpc/org.tangled.bobbin.awaitRecord", get(await_record))
        .route(
            "/xrpc/org.tangled.temp.notification.listRecipients",
            get(list_recipients),
        )
        .route(
            "/xrpc/org.tangled.feed.subscription.getForActor",
            get(get_subscription_for_actor),
        )
        .route(
            "/xrpc/blue.microcosm.identity.resolveMiniDoc",
            get(resolve_mini_doc),
        )
        .route(
            &format!("/xrpc/{UNMARK_LIAR_ACCOUNT}"),
            axum::routing::post(unmark_liar_account),
        )
        .route("/.well-known/did.json", get(did_document))
        .merge(mirror_routes())
        .merge(pocket::routes())
        .merge(notices::routes())
        .merge(viewer::browser_routes());
    let servers = viewer::server_routes();
    let mut served = routes.nsids();
    served.extend(servers.nsids());
    let trace = TraceLayer::new_for_http()
        .make_span_with(|request: &Request| {
            tracing::info_span!(
                target: "tower_http::trace::make_span",
                "request",
                method = %request.method(),
                uri = %request.uri(),
                version = ?request.version(),
                tangled.visibility = tracing::field::Empty,
            )
        })
        .on_request(())
        .on_response(LatencyFreeTrace)
        .on_failure(LatencyFreeTrace);
    let router = routes
        .router
        .layer(middleware::from_fn_with_state(
            state.clone(),
            wait_for_private,
        ))
        .layer(middleware::from_fn(no_store_served))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            private_for_viewer,
        ))
        .layer(middleware::from_fn(track_visibility))
        .layer(trace.clone());
    let router = match (cors, viewer_cors) {
        (cors, Some(viewer_cors)) => {
            let origins = state.viewer_origins.clone();
            router.layer(middleware::from_fn(move |request: Request, next: Next| {
                let cors = match origins.of(request.headers()).is_some() {
                    true => Some(viewer_cors.clone()),
                    false => cors.clone(),
                };
                cors_or_not(cors, request, next)
            }))
        }
        (Some(cors), None) => router.layer(cors),
        (None, None) => router,
    };
    // outside the cors layer because a browser page must never read a viewer token
    let router = router.merge(
        servers
            .router
            .layer(middleware::from_fn(track_visibility))
            .layer(trace),
    );
    #[cfg(test)]
    let router = router.route(
        "/__test/viewers",
        axum::routing::get(vouch_pagination_tests::viewers),
    );
    (router.with_state(state), served)
}

#[derive(Default)]
pub(crate) struct Routes {
    router: Router<AppState>,
    paths: Vec<String>,
}

impl Routes {
    pub(crate) fn route(mut self, path: &str, method_router: MethodRouter<AppState>) -> Self {
        self.paths.push(path.to_owned());
        self.router = self.router.route(path, method_router);
        self
    }

    fn merge(mut self, other: Routes) -> Self {
        self.paths.extend(other.paths);
        self.router = self.router.merge(other.router);
        self
    }

    fn nsids(&self) -> Vec<String> {
        self.paths
            .iter()
            .filter_map(|path| Some(path.strip_prefix("/xrpc/")?.to_owned()))
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
struct LatencyFreeTrace;

async fn did_document(State(state): State<AppState>) -> Response {
    match service_did_document(
        state.service_auth_config.service_did().as_str(),
        state.signer.as_deref(),
    ) {
        Some(doc) => ([(CONTENT_TYPE, "application/did+json")], Json(doc)).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn service_did_document(did: &str, signer: Option<&ServiceSigner>) -> Option<serde_json::Value> {
    use serde_json::{Value, json};

    let signed = signer.map(ServiceSigner::did_document);
    let Some(authority) = did.strip_prefix("did:web:").filter(|s| !s.contains(':')) else {
        return signed;
    };
    let Ok(endpoint) = url::Url::parse(&format!("https://{}", authority.replace("%3A", ":")))
    else {
        return signed;
    };
    let mut doc = signed.unwrap_or_else(|| {
        json!({
            "@context": ["https://www.w3.org/ns/did/v1"],
            "id": did,
        })
    });
    let service = json!({
        "id": "#tangled_bobbin",
        "type": "TangledBobbin",
        "serviceEndpoint": endpoint.origin().ascii_serialization(),
    });
    match doc.get_mut("service") {
        Some(Value::Array(services)) => services.push(service),
        _ => doc["service"] = json!([service]),
    }
    Some(doc)
}

#[cfg(test)]
mod did_document_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_service_did_document_does_not_require_a_signer() {
        let did = "did:web:api.example.com%3A8443";
        let doc = service_did_document(did, None).unwrap();
        assert_eq!(doc["id"], did);
        assert_eq!(
            doc["service"],
            json!([{
                "id": "#tangled_bobbin",
                "type": "TangledBobbin",
                "serviceEndpoint": "https://api.example.com:8443",
            }]),
        );
        assert!(service_did_document("did:plc:local", None).is_none());
        assert!(service_did_document("did:web:api.example.com:path", None).is_none());
    }
}

impl<B> OnResponse<B> for LatencyFreeTrace {
    fn on_response(self, response: &Response<B>, _latency: Duration, _span: &Span) {
        tracing::event!(
            target: "tower_http::trace::on_response",
            Level::INFO,
            status = response.status().as_u16(),
            "request completed",
        );
    }
}

impl OnFailure<ServerErrorsFailureClass> for LatencyFreeTrace {
    fn on_failure(&mut self, error: ServerErrorsFailureClass, _latency: Duration, _span: &Span) {
        tracing::event!(
            target: "tower_http::trace::on_failure",
            Level::WARN,
            error = %error,
            "request failed",
        );
    }
}

const MIRROR_PROXIED_NSIDS: &[&str] = &[
    "sh.tangled.git.temp2.getBlame",
    "sh.tangled.git.temp2.getBlob",
    "sh.tangled.git.temp2.getDiff",
    "sh.tangled.git.temp2.getInterdiff",
    "sh.tangled.git.temp2.mergeCheck",
    "org.tangled.temp.git.formatPatch",
    "org.tangled.temp.git.getBlob",
    "org.tangled.temp.git.getBranch",
    "org.tangled.temp.git.getEntry",
    "org.tangled.temp.git.getMergeBase",
    "org.tangled.temp.git.getRef",
    "org.tangled.temp.git.getTag",
    "org.tangled.temp.git.getTree",
    "org.tangled.temp.git.listBranches",
    "org.tangled.temp.git.listCommits",
    "org.tangled.temp.git.listCommitsByRef",
    // TODO: remove legacy endpoint support
    "sh.tangled.git.temp.formatPatch",
    "sh.tangled.git.temp.listLanguages",
];

const MIRROR_WRITE_NSIDS: &[&str] = &[
    "sh.tangled.git.mergeCommit",
    "org.tangled.temp.git.mergeCommit",
    "org.tangled.temp.git.deleteBranch",
    "org.tangled.temp.git.syncFork",
];

const PASSTHROUGH_HEADERS: &[&HeaderName] = &[
    &CONTENT_TYPE,
    &CONTENT_LENGTH,
    &CONTENT_ENCODING,
    &ETAG,
    &CACHE_CONTROL,
    &RETRY_AFTER,
    &LAST_MODIFIED,
    &CONTENT_DISPOSITION,
    &ACCEPT_RANGES,
    &CONTENT_RANGE,
    &X_CONTENT_TYPE_OPTIONS,
    &CONTENT_SECURITY_POLICY,
];

const RANGE_OR_CONDITIONAL_HEADERS: &[&HeaderName] =
    &[&RANGE, &IF_RANGE, &IF_NONE_MATCH, &IF_MODIFIED_SINCE];

type ProxyParams = Vec<(String, String)>;

fn mirror_routes() -> Routes {
    let reads = register_proxied(
        Routes::default(),
        MIRROR_PROXIED_NSIDS,
        proxy_mirror_handler,
    );
    let reads = register_proxied(reads, &[LIST_TAGS], list_tags_with_artifacts);
    let reads = reads.route(&format!("/xrpc/{GET_ARCHIVE}"), get(redirect_archive));
    register_mirror_writes(reads)
}

fn register_mirror_writes(router: Routes) -> Routes {
    MIRROR_WRITE_NSIDS.iter().fold(router, |router, &nsid_lit| {
        let nsid = nsid_static(nsid_lit);
        router.route(
            &format!("/xrpc/{nsid_lit}"),
            axum::routing::post(
                move |State(state): State<AppState>, headers: HeaderMap, body: Bytes| {
                    proxy_mirror_write_handler(state, headers, body, nsid.clone())
                },
            ),
        )
    })
}

fn register_proxied<H, Fut>(router: Routes, nsids: &[&'static str], handler: H) -> Routes
where
    H: Fn(AppState, HeaderMap, SocketPeer, ProxyParams, Nsid<DefaultStr>, bool) -> Fut
        + Clone
        + Send
        + Sync
        + 'static,
    Fut: Future<Output = Result<Response, XrpcError>> + Send + 'static,
{
    nsids.iter().fold(router, |router, &nsid_lit| {
        let handler = handler.clone();
        let nsid = nsid_static(nsid_lit);
        router.route(
            &format!("/xrpc/{nsid_lit}"),
            get(
                move |State(state): State<AppState>,
                      OptionalAuth(auth): OptionalAuth,
                      headers: HeaderMap,
                      socket: SocketPeer,
                      Query(params): Query<ProxyParams>| {
                    // the check is here because a handler could forget it. a refused viewer is
                    // forwarded with no token, and the mirror answers like the repo doesn't exist
                    let verified = auth_did(&auth);
                    let private =
                        !refuses_any_repo(&state, repo_params(&params), verified.as_ref())
                            && admits_any_repo(&state, repo_params(&params), verified.as_ref());
                    if all_repos_claimed(&state.claims, &params) {
                        Visibility::Public.resolve();
                    }
                    let state = state.seen_by(verified.as_ref());
                    handler(state, headers, socket, params, nsid.clone(), private)
                },
            ),
        )
    })
}

pub(crate) struct Seen(AppState);

impl FromRequestParts<AppState> for Seen {
    type Rejection = XrpcError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let OptionalAuth(auth) = OptionalAuth::from_request_parts(parts, state).await?;
        Ok(Self(state.clone().seen_by(auth_did(&auth).as_ref())))
    }
}

#[derive(Clone, Debug)]
pub enum SubjectQuery {
    Did(Did<DefaultStr>),
    Uri(AtUri<DefaultStr>),
}

impl<'de> Deserialize<'de> for SubjectQuery {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        if let Ok(did) = Did::<DefaultStr>::new_owned(&raw) {
            return Ok(Self::Did(did));
        }
        AtUri::<DefaultStr>::new_owned(&raw)
            .map(Self::Uri)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExpectedNsid {
    canon: Nsid<DefaultStr>,
}

impl ExpectedNsid {
    pub fn new(canon: Nsid<DefaultStr>) -> Self {
        Self { canon }
    }

    pub fn from_static(s: &'static str) -> Self {
        Self::new(nsid_static(s))
    }

    pub fn as_nsid(&self) -> &Nsid<DefaultStr> {
        &self.canon
    }

    pub fn as_str(&self) -> &str {
        self.canon.as_ref()
    }

    fn accepts(&self, other: &str) -> bool {
        other == self.canon.as_ref()
    }
}

#[derive(Debug, Deserialize)]
struct GetRepoQuery {
    repo: AtUri<DefaultStr>,
}

#[derive(Debug, Deserialize)]
struct GetRepoByRepoDidQuery {
    #[serde(rename = "repoDid")]
    repo_did: Did<DefaultStr>,
}

#[derive(Debug, Deserialize)]
struct GetRepoByNameQuery {
    owner: Did<DefaultStr>,
    name: String,
}

#[derive(Debug, Deserialize)]
struct GetProfileQuery {
    actor: AtUri<DefaultStr>,
}

#[derive(Debug, Deserialize)]
struct GetTicketQuery {
    uri: AtUri<DefaultStr>,
}

#[derive(Debug, Deserialize)]
struct GetStringQuery {
    uri: AtUri<DefaultStr>,
}

#[derive(Debug, Deserialize)]
struct GetPublicKeyQuery {
    #[serde(rename = "publicKey")]
    public_key: AtUri<DefaultStr>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Order {
    Asc,
    #[default]
    Desc,
}

impl From<Order> for SortDir {
    fn from(o: Order) -> Self {
        match o {
            Order::Asc => SortDir::Asc,
            Order::Desc => SortDir::Desc,
        }
    }
}

#[derive(Debug, Deserialize)]
struct TypedListQuery<F> {
    subject: SubjectQuery,
    cursor: Option<String>,
    offset: Option<PageOffset>,
    limit: Option<u32>,
    #[serde(default)]
    order: Order,
    #[serde(flatten)]
    filter: F,
}

impl<F> TypedListQuery<F> {
    fn dir(&self) -> SortDir {
        self.order.into()
    }

    fn first_page(&self) -> bool {
        self.cursor.is_none() && self.offset.is_none_or(|offset| offset == PageOffset::ZERO)
    }
}

#[derive(Debug, Deserialize)]
struct CountQuery {
    subject: SubjectQuery,
}

#[derive(Debug, Deserialize)]
struct TypedCountQuery<F> {
    subject: SubjectQuery,
    #[serde(flatten)]
    filter: F,
}

#[derive(Debug, Deserialize)]
struct GetEdgeQuery {
    actor: Did<DefaultStr>,
    subject: SubjectQuery,
}

#[derive(Debug, Deserialize)]
struct ActorTypeaheadParams {
    q: String,
    limit: Option<u32>,
}

pub struct XrpcQuery<T>(pub T);

impl<S, T> FromRequestParts<S> for XrpcQuery<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned + Send + 'static,
{
    type Rejection = XrpcError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        Query::<T>::from_request_parts(parts, state)
            .await
            .map(|Query(t)| Self(t))
            .map_err(|rej: QueryRejection| XrpcError::InvalidParams(rej.body_text()))
    }
}

#[derive(Debug, Error)]
pub enum XrpcError {
    #[error("invalid request: {0}")]
    InvalidParams(String),
    #[error("{0}")]
    InvalidQuery(String),
    #[error("authentication required: {0}")]
    AuthRequired(String),
    // /// A service-auth token failed verification. Typed so the jwt-level checks speak jacquard's
    // /// vocabulary; adopting `jacquard-axum` later replaces the producer, not this variant.
    // #[error(transparent)]
    // Auth(#[from] jacquard_common::service_auth::ServiceAuthError),
    #[error("record not found")]
    NotFound,
    #[error("record not found")]
    Refused,
    #[error("upstream unavailable: {0}")]
    UpstreamUnavailable(String),
    #[error("upstream gone: {0}")]
    UpstreamGone(String),
    #[error("invalid record: {0}")]
    InvalidRecord(String),
    #[error("internal: {0}")]
    Internal(String),
    #[error("overloaded, shedding under memory pressure")]
    Overloaded,
    #[error("invite index is still warming, so it can't list offers yet")]
    Warming,
    #[error("record has not been ingested yet")]
    NotSettled,
    #[error("this repository is updating, try again")]
    SpaceUpdating,
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),
}

impl XrpcError {
    pub fn overloaded() -> Self {
        Self::Overloaded
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
    message: String,
}

impl IntoResponse for XrpcError {
    fn into_response(self) -> Response {
        let (status, error) = match &self {
            Self::InvalidParams(_) => (StatusCode::BAD_REQUEST, "InvalidRequest"),
            Self::InvalidQuery(_) => (StatusCode::BAD_REQUEST, "InvalidQuery"),
            Self::AuthRequired(_) => (StatusCode::UNAUTHORIZED, "AuthenticationRequired"),
            Self::NotFound | Self::Refused => (StatusCode::NOT_FOUND, "RecordNotFound"),
            Self::UpstreamUnavailable(_) => (StatusCode::BAD_GATEWAY, "UpstreamFailed"),
            Self::UpstreamGone(_) => (StatusCode::BAD_GATEWAY, "UpstreamGone"),
            Self::InvalidRecord(_) => (StatusCode::BAD_GATEWAY, "InvalidRecord"),
            Self::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "InternalError"),
            Self::Overloaded => (StatusCode::SERVICE_UNAVAILABLE, "Overloaded"),
            Self::Warming => (StatusCode::SERVICE_UNAVAILABLE, "Warming"),
            Self::NotSettled => (StatusCode::GATEWAY_TIMEOUT, "NotSettled"),
            Self::SpaceUpdating => (StatusCode::SERVICE_UNAVAILABLE, "SpaceUpdating"),
            Self::NotImplemented(_) => (StatusCode::NOT_IMPLEMENTED, "MethodNotImplemented"),
        };
        let body = ErrorBody {
            error,
            message: self.to_string(),
        };
        (status, Json(body)).into_response()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CoverageEnvelope {
    ready: bool,
    events_processed: u64,
    last_cursor: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<StreamEnvelope>,
}

impl From<Coverage> for CoverageEnvelope {
    fn from(c: Coverage) -> Self {
        Self {
            ready: c.is_ready(),
            events_processed: c.events_processed(),
            last_cursor: c.last_cursor().raw(),
            stream: None,
        }
    }
}

/// a wedged ingest shows up as a state that never moved on
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StreamEnvelope {
    state: &'static str,
    state_since: String,
    last_error: Option<Box<str>>,
}

impl From<StreamHealthSnapshot> for StreamEnvelope {
    fn from(snapshot: StreamHealthSnapshot) -> Self {
        Self {
            state: snapshot.state.as_str(),
            state_since: rfc3339_millis(snapshot.state_since_unix_micros),
            last_error: snapshot.last_error,
        }
    }
}

fn rfc3339_millis(stamp: UnixMicros) -> String {
    i64::try_from(stamp.raw())
        .ok()
        .and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_micros)
        .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default()
}

struct Deduped<T>(T);

impl<T: Serialize> Serialize for Deduped<T> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serde_json::to_value(&self.0)
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecordView<V> {
    uri: AtUri<DefaultStr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cid: Option<Cid<DefaultStr>>,
    value: V,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NetworkVouchItem<V> {
    actor: Did<DefaultStr>,
    #[serde(flatten)]
    view: RecordView<V>,
}

// a follow record has no subject field, only the rkey says who, so lists spell it out
#[derive(Serialize)]
struct FollowListItem {
    subject: Did<DefaultStr>,
    #[serde(flatten)]
    view: RecordView<Follow<DefaultStr>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CollaboratorListItem {
    subject: Did<DefaultStr>,
    added_by: Did<DefaultStr>,
    created_at: Datetime,
    effective_since: Datetime,
    #[serde(skip_serializing_if = "Option::is_none")]
    uri: Option<AtUri<DefaultStr>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cid: Option<Cid<DefaultStr>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatefulItem<V> {
    #[serde(flatten)]
    view: RecordView<V>,
    state: &'static str,
    comment_count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<Did<DefaultStr>>,
}

pub(crate) fn authority_did(source: &AtUri<DefaultStr>) -> Option<Did<DefaultStr>> {
    match source.authority() {
        AtIdentifier::Did(d) => Some(d.clone().into_static()),
        AtIdentifier::Handle(_) => None,
    }
}

async fn enrich_ticket_view(
    state: &AppState,
    view: RecordView<Ticket<DefaultStr>>,
) -> StatefulItem<Ticket<DefaultStr>> {
    let comment_count = state.edges.count(&EdgeKey::new(
        nsid_static("org.tangled.feed.comment"),
        SubjectRef::Uri(view.uri.clone()),
    ));
    let kind = TicketStateKind::from_ticket(view.value.state.as_ref()).unwrap_or_default();
    let author = authors::ticket_author(state, &view.uri, ticket_editor(&view.value)).await;
    StatefulItem {
        view,
        state: kind.wire(),
        comment_count,
        author,
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CountResponse {
    count: u64,
    distinct_authors: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EdgeUriResponse {
    uri: AtUri<DefaultStr>,
}

#[derive(Serialize)]
struct ActorTypeaheadResponse {
    actors: Vec<ActorTypeaheadView>,
}

#[derive(Serialize)]
struct ActorTypeaheadView {
    uri: AtUri<DefaultStr>,
    did: Did<DefaultStr>,
    handle: Handle<DefaultStr>,
}

fn map_slingshot(err: SlingshotError) -> XrpcError {
    use SlingshotError as E;
    match err {
        E::NotFound => XrpcError::NotFound,
        e @ (E::Decode(_)
        | E::MissingField(_)
        | E::InvalidAtUri(_)
        | E::InvalidCid(_)
        | E::UriMismatch { .. }) => XrpcError::InvalidRecord(e.to_string()),
        e @ (E::Network(_)
        | E::Build(_)
        | E::Upstream(_)
        | E::BodyTooLarge { .. }
        | E::BadScheme(_)) => XrpcError::UpstreamUnavailable(e.to_string()),
    }
}

fn parse_uri(raw: &str) -> Result<AtUri<DefaultStr>, XrpcError> {
    AtUri::<DefaultStr>::new_owned(raw).map_err(|e| XrpcError::InvalidParams(format!("uri: {e}")))
}

pub enum SubjectShape {
    BareDid,
    Collection(&'static str),
    BareDidOrOneOfCollections(&'static [&'static str]),
    OneOfCollections(&'static [&'static str]),
    AnyAtUri,
    BareDidOrAnyAtUri,
}

pub trait HasSubject {
    const SHAPE: SubjectShape;
}

pub trait MirrorOf {
    type Record: XrpcResp;
    const EDGE_KIND: &'static str;
    const SHAPE: SubjectShape;
}

macro_rules! edge_kinds {
    ($($collection:literal => $record:ty, $shape:expr $(, mirror $by:ident)? ;)*) => {
        $(
            impl HasSubject for $record {
                const SHAPE: SubjectShape = $shape;
            }
        )*
        $($(
            pub struct $by;
            impl MirrorOf for $by {
                type Record = $record;
                const EDGE_KIND: &'static str = concat!($collection, ".by");
                const SHAPE: SubjectShape = SubjectShape::BareDid;
            }
        )?)*

        pub(crate) fn subject_shape(collection: &Nsid<DefaultStr>) -> Option<(&'static str, SubjectShape)> {
            Some(match collection.as_ref() {
                $($collection => ($collection, <$record as HasSubject>::SHAPE),)*
                TICKET_ISSUE_KIND => (TICKET_ISSUE_KIND, <TicketRecord as HasSubject>::SHAPE),
                TICKET_PULL_KIND => (TICKET_PULL_KIND, <TicketRecord as HasSubject>::SHAPE),
                _ => return None,
            })
        }

        pub(crate) fn mirror_kind(collection: &Nsid<DefaultStr>) -> Option<&'static str> {
            Some(match collection.as_ref() {
                $($($collection => <$by as MirrorOf>::EDGE_KIND,)?)*
                _ => return None,
            })
        }
    };
}

edge_kinds! {
    "org.tangled.feed.star" => StarRecord, SubjectShape::BareDidOrOneOfCollections(&["org.tangled.snippet.string"]), mirror StarBy;
    "org.tangled.feed.comment" => FeedCommentRecord, SubjectShape::OneOfCollections(&["org.tangled.track.ticket", "org.tangled.review.patch", "org.tangled.snippet.string"]), mirror FeedCommentBy;
    "org.tangled.feed.reaction" => ReactionRecord, SubjectShape::AnyAtUri, mirror ReactionBy;
    "org.tangled.graph.follow" => FollowRecord, SubjectShape::BareDid, mirror FollowBy;
    "org.tangled.graph.vouch" => VouchRecord, SubjectShape::BareDid, mirror VouchBy;
    "org.tangled.label.definition" => LabelDefinitionRecord, SubjectShape::BareDid;
    "org.tangled.key.sshKey" => SshKeyRecord, SubjectShape::BareDid;
    "org.tangled.repo.manifest" => ManifestRecord, SubjectShape::BareDid;
    "org.tangled.repo.artifact" => ArtifactRecord, SubjectShape::BareDid, mirror ArtifactBy;
    "org.tangled.graph.collaborator" => CollaboratorRecord, SubjectShape::BareDid, mirror CollaboratorBy;
    "org.tangled.snippet.string" => SnippetStringRecord, SubjectShape::BareDid;
    "org.tangled.feed.subscription" => SubscriptionRecord, SubjectShape::BareDidOrAnyAtUri;
    "org.tangled.review.patch" => PatchRecord, SubjectShape::Collection("org.tangled.track.ticket");
}

// tickets index under two kinds split by `targetBranch`, so they sit outside `edge_kinds!`
impl HasSubject for TicketRecord {
    const SHAPE: SubjectShape = SubjectShape::BareDid;
}

const FORK_SUBJECT_SHAPE: SubjectShape = SubjectShape::BareDid;

fn parse_subject(raw: &SubjectQuery, shape: SubjectShape) -> Result<SubjectRef, XrpcError> {
    let uri = match raw {
        SubjectQuery::Did(did) => {
            return match shape {
                SubjectShape::BareDid
                | SubjectShape::BareDidOrOneOfCollections(_)
                | SubjectShape::BareDidOrAnyAtUri => Ok(SubjectRef::Did(did.clone())),
                SubjectShape::Collection(expected) => Err(XrpcError::InvalidParams(format!(
                    "subject must be at://<did>/{expected}/<rkey>, got bare did"
                ))),
                SubjectShape::OneOfCollections(allowed) => Err(XrpcError::InvalidParams(format!(
                    "subject must be at://<did>/<nsid>/<rkey> with nsid in [{}], got bare did",
                    allowed.join(", "),
                ))),
                SubjectShape::AnyAtUri => Err(XrpcError::InvalidParams(
                    "subject must be at-uri form, got bare did".into(),
                )),
            };
        }
        SubjectQuery::Uri(uri) => uri,
    };
    if matches!(uri.authority(), AtIdentifier::Handle(_)) {
        return Err(XrpcError::InvalidParams(
            "subject authority must be a did, not a handle".into(),
        ));
    }
    let Some(collection) = uri.collection() else {
        return Err(XrpcError::InvalidParams(
            "subject must be a bare did or full at://<did>/<nsid>/<rkey>".into(),
        ));
    };
    let c = collection.as_ref();
    match shape {
        SubjectShape::BareDid => Err(XrpcError::InvalidParams(format!(
            "subject must be a bare did, got at-uri with collection {c}"
        ))),
        SubjectShape::Collection(expected) if c == expected => {
            require_rkey(uri, expected)?;
            Ok(SubjectRef::Uri(uri.clone()))
        }
        SubjectShape::Collection(expected) => Err(XrpcError::InvalidParams(format!(
            "subject must be at://<did>/{expected}/<rkey>, got collection {c}"
        ))),
        SubjectShape::OneOfCollections(allowed) if allowed.contains(&c) => {
            require_rkey(uri, c)?;
            Ok(SubjectRef::Uri(uri.clone()))
        }
        SubjectShape::OneOfCollections(allowed) => Err(XrpcError::InvalidParams(format!(
            "subject must be at://<did>/<nsid>/<rkey> with nsid in [{}], got collection {c}",
            allowed.join(", "),
        ))),
        SubjectShape::BareDidOrOneOfCollections(allowed) if allowed.contains(&c) => {
            require_rkey(uri, c)?;
            Ok(SubjectRef::Uri(uri.clone()))
        }
        SubjectShape::BareDidOrOneOfCollections(allowed) => Err(XrpcError::InvalidParams(format!(
            "subject must be a bare did or at://<did>/<nsid>/<rkey> with nsid in [{}], got collection {c}",
            allowed.join(", "),
        ))),
        SubjectShape::AnyAtUri | SubjectShape::BareDidOrAnyAtUri => {
            Ok(SubjectRef::Uri(uri.clone()))
        }
    }
}

fn require_rkey(uri: &AtUri<DefaultStr>, expected: &str) -> Result<(), XrpcError> {
    uri.rkey().map(|_| ()).ok_or_else(|| {
        XrpcError::InvalidParams(format!(
            "subject must be at://<did>/{expected}/<rkey>; missing rkey"
        ))
    })
}

pub(crate) fn parse_cursor(raw: Option<&str>) -> Result<PageCursor, XrpcError> {
    PageCursor::from_token(raw)
        .map_err(|e: CursorParseError| XrpcError::InvalidParams(format!("cursor: {e}")))
}

// cursor and offset are mutually exclusive, offset pages return a cursor for follow-up
pub(crate) fn parse_start(
    cursor: Option<&str>,
    offset: Option<PageOffset>,
) -> Result<PageStart, XrpcError> {
    match (cursor, offset) {
        (Some(_), Some(_)) => Err(XrpcError::InvalidParams(
            "cursor and offset are mutually exclusive".into(),
        )),
        (Some(c), None) => Ok(PageStart::Cursor(parse_cursor(Some(c))?)),
        (None, Some(o)) => Ok(PageStart::Offset(o)),
        (None, None) => Ok(PageStart::Cursor(PageCursor::Start)),
    }
}

pub(crate) fn parse_limit(raw: Option<u32>) -> Result<PageLimit, XrpcError> {
    PageLimit::new(raw.unwrap_or(DEFAULT_LIMIT))
        .map_err(|e| XrpcError::InvalidParams(format!("limit: {e}")))
}

async fn resolve_for_view(
    state: &AppState,
    expected_nsid: &Nsid<DefaultStr>,
    uri: AtUri<DefaultStr>,
) -> Result<Arc<RecordBody>, XrpcError> {
    let raw = uri.as_ref().to_owned();
    resolve(state, ExpectedNsid::new(expected_nsid.clone()), uri)
        .await
        .map(|(body, _did)| body)
        .map_err(|e| match e {
            XrpcError::NotFound => XrpcError::UpstreamGone(raw),
            other => other,
        })
}

async fn resolve(
    state: &AppState,
    expected: ExpectedNsid,
    uri: AtUri<DefaultStr>,
) -> Result<(Arc<RecordBody>, Did<DefaultStr>), XrpcError> {
    let collection = uri
        .collection()
        .ok_or_else(|| XrpcError::InvalidParams("uri missing collection".into()))?;
    if !expected.accepts(collection.as_ref()) {
        return Err(XrpcError::InvalidParams(format!(
            "collection mismatch: expected {}, got {}",
            expected.as_str(),
            collection.as_ref()
        )));
    }
    let rkey = uri
        .rkey()
        .ok_or_else(|| XrpcError::InvalidParams("uri missing rkey".into()))?;
    let did_ref = match uri.authority() {
        AtIdentifier::Did(d) => d,
        AtIdentifier::Handle(_) => {
            return Err(XrpcError::InvalidParams(
                "uri authority must be a did, not a handle".into(),
            ));
        }
    };
    let did: Did<DefaultStr> = did_ref.clone().into_static();

    match state.private.resolve(
        &did,
        state.edges.viewer().as_ref(),
        &collection.clone().into_static(),
        &rkey.clone().into_static(),
    ) {
        Some(PrivateHit::Serve(body)) => return Ok((body, did)),
        Some(PrivateHit::Missing) => return Err(XrpcError::NotFound),
        // answer here so slingshot never sees a private uri, and a refusal keeps its edge
        Some(PrivateHit::Deny) => return Err(XrpcError::Refused),
        None => {}
    }
    public_record(state, &expected, uri)
        .await
        .map(|body| (body, did))
}

async fn public_record(
    state: &AppState,
    expected: &ExpectedNsid,
    uri: AtUri<DefaultStr>,
) -> Result<Arc<RecordBody>, XrpcError> {
    // unclaimed repos don't exist as far as xrpc is concerned
    if expected.as_str() == ManifestRecord::NSID && !state.claims.is_claimed(&uri) {
        return Err(XrpcError::NotFound);
    }
    if let Some(hit) = state.records.get(&uri) {
        return Ok(hit);
    }
    let (AtIdentifier::Did(did), Some(collection), Some(rkey)) =
        (uri.authority(), uri.collection(), uri.rkey())
    else {
        return Err(XrpcError::InvalidParams(
            "uri must name a record by did".into(),
        ));
    };
    let body = state
        .slingshot
        .get_record(&did, &collection, &rkey)
        .await
        .map_err(map_slingshot)?;
    verify_type_tag(&body, expected)?;
    state.records.put(uri, body.clone());
    Ok(body)
}

#[derive(Deserialize)]
struct TypeTag<'a> {
    #[serde(rename = "$type", borrow)]
    ty: &'a str,
}

fn verify_type_tag(body: &RecordBody, expected: &ExpectedNsid) -> Result<(), XrpcError> {
    let bytes = body.value.as_ref();
    let ty: std::borrow::Cow<'_, str> = match serde_json::from_slice::<TypeTag>(bytes) {
        Ok(t) => std::borrow::Cow::Borrowed(t.ty),
        Err(_) => {
            let value: serde_json::Value = serde_json::from_slice(bytes)
                .map_err(|e| XrpcError::InvalidRecord(format!("$type peek: {e}")))?;
            value
                .as_object()
                .and_then(|m| m.get("$type"))
                .and_then(|v| v.as_str())
                .map(|s| std::borrow::Cow::Owned(s.to_owned()))
                .ok_or_else(|| XrpcError::InvalidRecord("$type peek: missing $type field".into()))?
        }
    };
    if !expected.accepts(ty.as_ref()) {
        return Err(XrpcError::InvalidRecord(format!(
            "$type mismatch: expected {}, got {}",
            expected.as_str(),
            ty
        )));
    }
    Ok(())
}

fn deserialize_record<V>(bytes: &[u8]) -> Result<V, XrpcError>
where
    V: serde::de::DeserializeOwned,
{
    serde_json::from_slice::<V>(bytes).or_else(|canon_err| {
        normalize_record_fields(bytes)
            .into_iter()
            .chain(normalize_legacy_titles(bytes))
            .find_map(|normalized| serde_json::from_slice::<V>(&normalized).ok())
            .ok_or_else(|| XrpcError::InvalidRecord(canon_err.to_string()))
    })
}

async fn fetch_from_uri<R, V>(
    state: &AppState,
    uri: AtUri<DefaultStr>,
) -> Result<(Arc<RecordBody>, V), XrpcError>
where
    R: XrpcResp,
    V: serde::de::DeserializeOwned + NormalizeRepoRefs,
{
    let raw = uri.as_str().to_owned();
    let nsid = nsid_static(R::NSID);
    let (body, _did) = resolve(state, ExpectedNsid::new(nsid.clone()), uri).await?;
    let value: V = deserialize_record(&body.value)?;
    let value = value
        .normalize(&state.resolver)
        .await
        .ok_or(XrpcError::UpstreamGone(raw))?;
    Ok((body, value))
}

pub(crate) async fn fetch<R, V>(
    state: &AppState,
    uri: &AtUri<DefaultStr>,
) -> Result<(Arc<RecordBody>, V), XrpcError>
where
    R: XrpcResp,
    V: serde::de::DeserializeOwned + NormalizeRepoRefs,
{
    fetch_from_uri::<R, V>(state, uri.clone()).await
}

async fn get_repo(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<GetRepoQuery>,
) -> Result<Json<Deduped<RepoOutput>>, XrpcError> {
    get_manifest(&state, q.repo).await
}

async fn get_repo_by_repo_did(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<GetRepoByRepoDidQuery>,
) -> Result<Json<Deduped<RepoOutput>>, XrpcError> {
    get_manifest(&state, view::manifest_uri(&q.repo_did)).await
}

async fn get_repo_by_name(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<GetRepoByNameQuery>,
) -> Result<Json<Deduped<RepoOutput>>, XrpcError> {
    let repo_did =
        repo_did(&state.claims, &state.edges, &q.owner, &q.name).ok_or(XrpcError::NotFound)?;
    get_manifest(&state, view::manifest_uri(&repo_did)).await
}

fn auth_did(auth: &Option<auth::Viewer>) -> Option<Verified> {
    auth.as_ref().map(auth::Viewer::verified)
}

fn repo_did(
    claims: &ClaimIndex,
    edges: &Edges,
    owner: &Did<DefaultStr>,
    name: &str,
) -> Option<Did<DefaultStr>> {
    let name = name.to_ascii_lowercase();
    claims
        .repo_by_name(owner, &name)
        .or_else(|| edges.private_repo_by_name(owner, &name))
}

#[derive(Serialize)]
struct RepoOutput {
    #[serde(flatten)]
    record: ManifestGetRecordOutput<DefaultStr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    knot: Option<String>,
    #[serde(rename = "defaultBranch", skip_serializing_if = "Option::is_none")]
    default_branch: Option<String>,
}

async fn get_manifest(
    state: &AppState,
    uri: AtUri<DefaultStr>,
) -> Result<Json<Deduped<RepoOutput>>, XrpcError> {
    // gate knot and refs on claimed or permitted so refused and made up repos both skip upstream
    let admitted = owner_did_from_aturi(&uri).and_then(|did| {
        let admitted = repo::admit(state, &did).ok()?;
        (admitted.private() || state.claims.is_claimed(&uri)).then_some((did, admitted))
    });
    let (fetched, knot, default_branch) = tokio::join!(
        fetch_from_uri::<ManifestRecord, Manifest<DefaultStr>>(state, uri),
        async {
            let (_, admitted) = admitted.as_ref()?;
            admitted.knot(&state.identity).await.ok().flatten()
        },
        async {
            let (did, _) = admitted.as_ref()?;
            let refs = view::refs_uri(did);
            let (_, value) = fetch_from_uri::<RefsRecord, Refs<DefaultStr>>(state, refs)
                .await
                .ok()?;
            Some(value.default_branch.to_string())
        }
    );
    let (body, value) = fetched?;
    Visibility::Public.resolve();
    Ok(Json(Deduped(RepoOutput {
        record: ManifestGetRecordOutput {
            cid: Some(body.cid.clone()),
            uri: body.uri.clone(),
            value,
        },
        knot,
        default_branch,
    })))
}

async fn get_profile(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<GetProfileQuery>,
) -> Result<Json<Deduped<ProfileGetRecordOutput<DefaultStr>>>, XrpcError> {
    let (body, value) =
        fetch::<ProfileRecord, Profile<DefaultStr>>(&state.anonymous(), &q.actor).await?;
    Ok(Json(Deduped(ProfileGetRecordOutput {
        cid: Some(body.cid.clone()),
        uri: body.uri.clone(),
        value,
    })))
}

async fn get_ticket(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<GetTicketQuery>,
) -> Result<Json<Deduped<TicketGetRecordOutput<DefaultStr>>>, XrpcError> {
    let (body, value) = fetch::<TicketRecord, Ticket<DefaultStr>>(&state, &q.uri).await?;
    Ok(Json(Deduped(TicketGetRecordOutput {
        cid: Some(body.cid.clone()),
        uri: body.uri.clone(),
        value,
    })))
}

async fn get_string(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<GetStringQuery>,
) -> Result<Json<Deduped<SnippetStringGetRecordOutput<DefaultStr>>>, XrpcError> {
    let (body, value) =
        fetch::<SnippetStringRecord, SnippetString<DefaultStr>>(&state, &q.uri).await?;
    Ok(Json(Deduped(SnippetStringGetRecordOutput {
        cid: Some(body.cid.clone()),
        uri: body.uri.clone(),
        value,
    })))
}

async fn get_public_key(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<GetPublicKeyQuery>,
) -> Result<Json<Deduped<SshKeyGetRecordOutput<DefaultStr>>>, XrpcError> {
    let (body, value) =
        fetch::<SshKeyRecord, SshKey<DefaultStr>>(&state.anonymous(), &q.public_key).await?;
    Ok(Json(Deduped(SshKeyGetRecordOutput {
        cid: Some(body.cid.clone()),
        uri: body.uri.clone(),
        value,
    })))
}

async fn get_repos(Seen(state): Seen, RawQuery(query): RawQuery) -> Result<Response, XrpcError> {
    let uris = collect_repeated(query.as_deref(), BULK_REPOS_KEY);
    bulk_fetch::<ManifestRecord, Manifest<DefaultStr>>(&state, uris).await
}

async fn get_repos_by_repo_dids(
    Seen(state): Seen,
    RawQuery(query): RawQuery,
) -> Result<Response, XrpcError> {
    let dids = collect_repeated(query.as_deref(), BULK_REPO_DIDS_KEY);
    if dids.is_empty() {
        return Err(XrpcError::InvalidParams("at least one did required".into()));
    }
    if dids.len() > BULK_LIMIT {
        return Err(XrpcError::InvalidParams(format!(
            "at most {BULK_LIMIT} dids per request"
        )));
    }
    let dids = dids
        .iter()
        .map(|s| {
            Did::<DefaultStr>::new_owned(s)
                .map_err(|_| XrpcError::InvalidParams(format!("invalid did: {s}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let uris = dids.iter().map(view::manifest_uri).collect();
    bulk_stream::<ManifestRecord, Manifest<DefaultStr>>(&state, uris)
}

async fn get_profiles(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
) -> Result<Response, XrpcError> {
    let uris = collect_repeated(query.as_deref(), BULK_PROFILES_KEY);
    bulk_fetch::<ProfileRecord, Profile<DefaultStr>>(&state.anonymous(), uris).await
}

async fn get_tickets(Seen(state): Seen, RawQuery(query): RawQuery) -> Result<Response, XrpcError> {
    let uris = collect_repeated(query.as_deref(), BULK_TICKETS_KEY);
    bulk_fetch::<TicketRecord, Ticket<DefaultStr>>(&state, uris).await
}

const BULK_REPOS_KEY: &str = "repos";
const BULK_REPO_DIDS_KEY: &str = "dids";
const BULK_PROFILES_KEY: &str = "actors";
const BULK_TICKETS_KEY: &str = "uris";
const BULK_LIMIT: usize = 50;

fn collect_repeated(query: Option<&str>, key: &str) -> Vec<String> {
    let Some(q) = query else {
        return Vec::new();
    };
    form_urlencoded::parse(q.as_bytes())
        .filter_map(|(k, v)| (k == key).then(|| v.into_owned()))
        .collect()
}

async fn hydrate_record_view<V>(
    state: &AppState,
    nsid: &Nsid<DefaultStr>,
    uri: AtUri<DefaultStr>,
) -> Result<Option<RecordView<V>>, XrpcError>
where
    V: serde::de::DeserializeOwned + NormalizeRepoRefs,
{
    let body = resolve_for_view(state, nsid, uri).await?;
    let value: V = deserialize_record::<V>(&body.value)?;
    let Some(value) = value.normalize(&state.resolver).await else {
        return Ok(None);
    };
    Ok(Some(RecordView {
        uri: body.uri.clone(),
        cid: Some(body.cid.clone()),
        value,
    }))
}

fn datetime_of(at: UnixMicros) -> Option<Datetime> {
    let micros = i64::try_from(at.raw()).ok()?;
    chrono::DateTime::from_timestamp_micros(micros).map(|dt| Datetime::new(dt.fixed_offset()))
}

#[derive(Clone, Copy)]
enum HitProvenance {
    ClientSupplied,
    Indexed,
}

fn is_index_evictable(err: &XrpcError) -> bool {
    matches!(
        err,
        XrpcError::NotFound
            | XrpcError::UpstreamGone(_)
            | XrpcError::InvalidRecord(_)
            | XrpcError::InvalidParams(_)
    )
}

fn drop_unhydratable<V>(
    provenance: HitProvenance,
    nsid: &Nsid<DefaultStr>,
    uri: &AtUri<DefaultStr>,
    result: Result<Option<V>, XrpcError>,
) -> Result<Option<V>, XrpcError> {
    match result {
        Ok(view) => Ok(view),
        Err(err @ (XrpcError::NotFound | XrpcError::UpstreamGone(_))) => {
            tracing::debug!(
                uri = %uri,
                nsid = %nsid.as_ref(),
                error = %err,
                "dropping gone hit during hydration",
            );
            Ok(None)
        }
        Err(XrpcError::Refused) => Ok(None),
        Err(err @ XrpcError::UpstreamUnavailable(_)) => {
            tracing::warn!(
                uri = %uri,
                nsid = %nsid.as_ref(),
                error = %err,
                "dropping hit, upstream unavailable during hydration",
            );
            Ok(None)
        }
        Err(err @ XrpcError::InvalidRecord(_)) => {
            tracing::warn!(
                uri = %uri,
                nsid = %nsid.as_ref(),
                error = %err,
                "dropping invalid hit during hydration",
            );
            Ok(None)
        }
        Err(err @ XrpcError::InvalidParams(_)) => match provenance {
            HitProvenance::ClientSupplied => Err(err),
            HitProvenance::Indexed => {
                tracing::warn!(
                    uri = %uri,
                    nsid = %nsid.as_ref(),
                    error = %err,
                    "dropping malformed indexed hit during hydration",
                );
                Ok(None)
            }
        },
        Err(
            err @ (XrpcError::Internal(_)
            | XrpcError::InvalidQuery(_)
            | XrpcError::Overloaded
            | XrpcError::Warming
            | XrpcError::NotSettled
            | XrpcError::SpaceUpdating
            | XrpcError::AuthRequired(_)
            | XrpcError::NotImplemented(_)),
        ) => Err(err),
    }
}

fn hydrate_stream<T, Fut, V>(
    items: impl IntoIterator<Item = T>,
    produce: impl FnMut(T) -> Fut,
) -> impl Stream<Item = Result<V, XrpcError>>
where
    Fut: Future<Output = Result<Option<V>, XrpcError>>,
{
    // the items are polled after the handler returns, in the scope it ran in
    let scope = ServedScope::current();
    stream::iter(items)
        .map(produce)
        .map(move |item| scope.clone().carry(item))
        .buffered(FETCH_CONCURRENCY)
        .try_filter_map(|view| async move { Ok(view) })
}

fn hydrate_keyed_record_stream<K, V>(
    state: &AppState,
    nsid: Nsid<DefaultStr>,
    items: Vec<(K, EdgeItem)>,
    provenance: HitProvenance,
) -> impl Stream<Item = Result<(K, RecordView<V>), XrpcError>> + Send + 'static
where
    K: Send + 'static,
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
{
    // the records resolve after no-store is decided, and only an answer marked here lets them in
    if let Some(viewer) = &state.edges.viewer() {
        for did in items
            .iter()
            .filter_map(|(_, item)| owner_did_from_aturi(&item.uri))
        {
            state.private.permits(&did, Some(viewer));
        }
    }
    let owned = state.clone();
    hydrate_stream(items, move |(key, item)| {
        let owned = owned.clone();
        let nsid = nsid.clone();
        async move {
            let EdgeItem { uri, .. } = item;
            let result = hydrate_record_view::<V>(&owned, &nsid, uri.clone()).await;
            if matches!(provenance, HitProvenance::Indexed)
                && let Err(err) = &result
                && is_index_evictable(err)
            {
                owned.edges.forget(&uri);
            }
            drop_unhydratable(provenance, &nsid, &uri, result)
                .map(|view| view.map(|view| (key, view)))
        }
    })
}

fn hydrate_record_stream<V>(
    state: &AppState,
    nsid: Nsid<DefaultStr>,
    items: Vec<EdgeItem>,
    provenance: HitProvenance,
) -> impl Stream<Item = Result<RecordView<V>, XrpcError>> + Send + 'static
where
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
{
    hydrate_keyed_record_stream(
        state,
        nsid,
        items.into_iter().map(|item| ((), item)).collect(),
        provenance,
    )
    .map_ok(|(_, view)| view)
}

enum PagePhase {
    Head,
    Body { first: bool },
    Done,
}

struct PageState<S> {
    items: std::pin::Pin<Box<S>>,
    phase: PagePhase,
    array_key: &'static str,
    tail: Vec<u8>,
    permit: Option<HeavyPermit>,
}

pub(crate) fn paged_tail(cursor: Option<String>, total: Option<TotalCount>) -> Vec<u8> {
    let encoded =
        cursor.map(|value| serde_json::to_string(&value).unwrap_or_else(|_| "\"\"".to_owned()));
    match (encoded, total) {
        (Some(cursor), Some(total)) => {
            format!("],\"cursor\":{cursor},\"total\":{}}}", total.get()).into_bytes()
        }
        (Some(cursor), None) => format!("],\"cursor\":{cursor}}}").into_bytes(),
        (None, Some(total)) => format!("],\"total\":{}}}", total.get()).into_bytes(),
        (None, None) => unpaged_tail(),
    }
}

fn unpaged_tail() -> Vec<u8> {
    b"]}".to_vec()
}

pub(crate) fn json_stream<V, S>(
    array_key: &'static str,
    items: S,
    tail: Vec<u8>,
    permit: Option<HeavyPermit>,
) -> Response
where
    V: Serialize + Send + 'static,
    S: Stream<Item = Result<V, XrpcError>> + Send + 'static,
{
    let init = PageState {
        items: Box::pin(items),
        phase: PagePhase::Head,
        array_key,
        tail,
        permit,
    };
    let chunks = stream::unfold(init, |mut st| async move {
        match st.phase {
            PagePhase::Head => {
                let head = format!("{{\"{}\":[", st.array_key).into_bytes();
                st.phase = PagePhase::Body { first: true };
                Some((Ok::<Vec<u8>, Infallible>(head), st))
            }
            PagePhase::Body { first } => match st.items.next().await {
                Some(Ok(view)) => match serde_json::to_vec(&Deduped(&view)) {
                    Ok(encoded) => {
                        let mut chunk = Vec::with_capacity(encoded.len() + 1);
                        if !first {
                            chunk.push(b',');
                        }
                        chunk.extend_from_slice(&encoded);
                        st.phase = PagePhase::Body { first: false };
                        Some((Ok(chunk), st))
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "skipping hit, serialize failed mid-stream");
                        Some((Ok(Vec::new()), st))
                    }
                },
                Some(Err(e)) => {
                    tracing::warn!(error = %e, "ending page early, hydration failed mid-stream");
                    let tail = std::mem::take(&mut st.tail);
                    st.phase = PagePhase::Done;
                    Some((Ok(tail), st))
                }
                None => {
                    let tail = std::mem::take(&mut st.tail);
                    st.phase = PagePhase::Done;
                    Some((Ok(tail), st))
                }
            },
            PagePhase::Done => {
                drop(st.permit.take());
                None
            }
        }
    });
    (
        [(CONTENT_TYPE, "application/json")],
        Body::from_stream(VisibilityScope::carry_stream(chunks)),
    )
        .into_response()
}

async fn bulk_fetch<R, V>(state: &AppState, uris: Vec<String>) -> Result<Response, XrpcError>
where
    R: XrpcResp,
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
{
    if uris.is_empty() {
        return Err(XrpcError::InvalidParams("at least one uri required".into()));
    }
    if uris.len() > BULK_LIMIT {
        return Err(XrpcError::InvalidParams(format!(
            "at most {BULK_LIMIT} uris per request"
        )));
    }
    let parsed: Vec<AtUri<DefaultStr>> = uris
        .iter()
        .map(|s| parse_uri(s))
        .collect::<Result<_, _>>()?;
    let nsid = nsid_static(R::NSID);
    if let Some(bad) = parsed
        .iter()
        .find(|uri| uri.collection().is_none_or(|c| c.as_ref() != nsid.as_ref()))
    {
        return Err(XrpcError::InvalidParams(format!(
            "uri collection must be {}, got {}",
            nsid.as_ref(),
            bad.as_ref()
        )));
    }
    bulk_stream::<R, V>(state, parsed)
}

fn bulk_stream<R, V>(
    state: &AppState,
    parsed: Vec<AtUri<DefaultStr>>,
) -> Result<Response, XrpcError>
where
    R: XrpcResp,
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
{
    let nsid = nsid_static(R::NSID);
    let permit = state.heavy_permit()?;
    let items = parsed
        .into_iter()
        .map(|uri| EdgeItem {
            uri,
            sort_micros: 0,
            sort_source: 0,
        })
        .collect();
    let views = hydrate_record_stream::<V>(state, nsid, items, HitProvenance::ClientSupplied);
    Ok(json_stream::<RecordView<V>, _>(
        "items",
        views,
        unpaged_tail(),
        permit,
    ))
}

fn record_edge_page<R, F>(
    state: &AppState,
    q: &TypedListQuery<F>,
) -> Result<(EdgePage, Nsid<DefaultStr>), XrpcError>
where
    R: XrpcResp + HasSubject,
    F: ListFilter,
{
    record_edge_page_of::<R, F>(state, q, R::NSID)
}

/// `kind` is the edge kind to page, hydrated as `R`
fn record_edge_page_of<R, F>(
    state: &AppState,
    q: &TypedListQuery<F>,
    kind: &'static str,
) -> Result<(EdgePage, Nsid<DefaultStr>), XrpcError>
where
    R: XrpcResp + HasSubject,
    F: ListFilter,
{
    let subject = parse_subject(&q.subject, R::SHAPE)?;
    let start = parse_start(q.cursor.as_deref(), q.offset)?;
    let limit = parse_limit(q.limit)?;
    let dir = q.dir();
    let key = EdgeKey::new(nsid_static(kind), subject);
    let nsid = nsid_static(R::NSID);
    let page = match (q.filter.is_identity(), q.filter.state_view()) {
        (true, _) => state.edges.list(&key, start, limit, dir),
        (_, Some(StateViewQuery { kind })) => {
            state.edges.page_ticket_state(&key, kind, start, limit, dir)
        }
        (_, None) => {
            return Err(XrpcError::Internal(
                "non-identity filter did not resolve to a state view".into(),
            ));
        }
    };
    Ok((page, nsid))
}

fn record_list_response<V>(
    state: &AppState,
    page: EdgePage,
    nsid: Nsid<DefaultStr>,
) -> Result<Response, XrpcError>
where
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
{
    record_list_response_with_tail::<V>(
        state,
        page.items,
        nsid,
        paged_tail(page.next.map(PageToken::encode_token), page.total),
    )
}

fn record_list_response_with_tail<V>(
    state: &AppState,
    items: Vec<EdgeItem>,
    nsid: Nsid<DefaultStr>,
    tail: Vec<u8>,
) -> Result<Response, XrpcError>
where
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
{
    let permit = state.heavy_permit()?;
    let views = hydrate_record_stream::<V>(state, nsid, items, HitProvenance::Indexed);
    Ok(json_stream::<RecordView<V>, _>(
        "items", views, tail, permit,
    ))
}

fn rkey_did(uri: &AtUri<DefaultStr>) -> Option<Did<DefaultStr>> {
    uri.rkey()
        .and_then(|rkey| Did::new_owned(rkey.as_ref()).ok())
}

// old follows have tid rkeys, so a followers list uses the subject it was asked for
fn follow_list_response(
    state: &AppState,
    page: EdgePage,
    nsid: Nsid<DefaultStr>,
    subject: Option<Did<DefaultStr>>,
) -> Result<Response, XrpcError> {
    let permit = state.heavy_permit()?;
    let public = state.anonymous();
    let items = hydrate_record_stream(&public, nsid, page.items, HitProvenance::Indexed)
        .try_filter_map(move |view| {
            let subject = subject.clone().or_else(|| rkey_did(&view.uri));
            async move { Ok(subject.map(|subject| FollowListItem { subject, view })) }
        });
    Ok(json_stream::<FollowListItem, _>(
        "items",
        items,
        paged_tail(page.next.map(PageToken::encode_token), page.total),
        permit,
    ))
}

fn collaborator_list_item(
    view: RecordView<Collaborator<DefaultStr>>,
) -> Result<Option<CollaboratorListItem>, XrpcError> {
    let RecordView { uri, cid, value } = view;
    // the repo owns the record and keys it on the collaborator's did
    let Some(added_by) = authority_did(&uri) else {
        return Ok(None);
    };
    let Some(subject) = rkey_did(&uri) else {
        return Ok(None);
    };
    Ok(Some(CollaboratorListItem {
        subject,
        added_by,
        created_at: value.created_at.clone(),
        effective_since: value.created_at,
        uri: Some(uri),
        cid,
    }))
}

fn collaborator_list_response(
    state: &AppState,
    page: EdgePage,
    nsid: Nsid<DefaultStr>,
) -> Result<Response, XrpcError> {
    let permit = state.heavy_permit()?;
    let views = hydrate_record_stream::<Collaborator<DefaultStr>>(
        state,
        nsid,
        page.items,
        HitProvenance::Indexed,
    )
    .try_filter_map(|view| async move { collaborator_list_item(view) });
    Ok(json_stream::<CollaboratorListItem, _>(
        "items",
        views,
        paged_tail(page.next.map(PageToken::encode_token), page.total),
        permit,
    ))
}

async fn list_records<R, V, F>(
    state: &AppState,
    q: TypedListQuery<F>,
) -> Result<Response, XrpcError>
where
    R: XrpcResp + HasSubject,
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
    F: ListFilter,
{
    let (page, nsid) = record_edge_page::<R, F>(state, &q)?;
    record_list_response::<V>(state, page, nsid)
}

async fn list_records_by_distinct_author<R, V>(
    state: &AppState,
    q: TypedListQuery<NoFilter>,
) -> Result<Response, XrpcError>
where
    R: XrpcResp + HasSubject,
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
{
    let (page, nsid) = distinct_author_page::<R>(state, &q)?;
    record_list_response::<V>(state, page, nsid)
}

fn distinct_author_page<R: XrpcResp + HasSubject>(
    state: &AppState,
    q: &TypedListQuery<NoFilter>,
) -> Result<(EdgePage, Nsid<DefaultStr>), XrpcError> {
    let subject = parse_subject(&q.subject, R::SHAPE)?;
    let start = parse_start(q.cursor.as_deref(), q.offset)?;
    let limit = parse_limit(q.limit)?;
    let nsid = nsid_static(R::NSID);
    let key = EdgeKey::new(nsid.clone(), subject);
    let page = state
        .edges
        .list_distinct_authors(&key, start, limit, q.dir());
    Ok((page, nsid))
}

fn count_for<R: XrpcResp + HasSubject>(
    state: &AppState,
    q: CountQuery,
) -> Result<CountResponse, XrpcError> {
    let subject = parse_subject(&q.subject, R::SHAPE)?;
    let key = EdgeKey::new(nsid_static(R::NSID), subject);
    Ok(CountResponse {
        count: state.edges.count(&key),
        distinct_authors: state.edges.count_distinct_authors(&key),
    })
}

fn count_typed_of<R, F>(
    state: &AppState,
    q: TypedCountQuery<F>,
    kind: &'static str,
) -> Result<CountResponse, XrpcError>
where
    R: XrpcResp + HasSubject,
    F: CountFilter,
{
    let subject = parse_subject(&q.subject, R::SHAPE)?;
    let key = EdgeKey::new(nsid_static(kind), subject);
    let counted = q.filter.count(state, &key);
    Ok(CountResponse {
        count: counted.count.get(),
        distinct_authors: counted.distinct_authors.get(),
    })
}

// does `actor` have an edge of this kind pointing at `subject`, returns its own uri
fn get_for<R: XrpcResp + HasSubject>(
    state: &AppState,
    q: GetEdgeQuery,
) -> Result<EdgeUriResponse, XrpcError> {
    let subject = parse_subject(&q.subject, R::SHAPE)?;
    let key = EdgeKey::new(nsid_static(R::NSID), subject);
    let uri = state
        .edges
        .viewer_source(&key, &q.actor)
        .ok_or(XrpcError::NotFound)?;
    Ok(EdgeUriResponse { uri })
}

fn mirror_edge_page<M, F>(
    state: &AppState,
    q: &TypedListQuery<F>,
) -> Result<(EdgePage, Nsid<DefaultStr>), XrpcError>
where
    M: MirrorOf,
    F: ListFilter,
{
    let subject = parse_subject(&q.subject, M::SHAPE)?;
    let start = parse_start(q.cursor.as_deref(), q.offset)?;
    let limit = parse_limit(q.limit)?;
    let dir = q.dir();
    let edge_nsid = nsid_static(M::EDGE_KIND);
    let page = match (q.filter.is_identity(), q.filter.state_view()) {
        (true, _) => {
            let key = EdgeKey::new(edge_nsid, subject);
            state.edges.list(&key, start, limit, dir)
        }
        (_, Some(StateViewQuery { kind })) => {
            let key = EdgeKey::new(edge_nsid, subject);
            state.edges.page_ticket_state(&key, kind, start, limit, dir)
        }
        (_, None) => {
            return Err(XrpcError::Internal(
                "non-identity filter did not resolve to a state view".into(),
            ));
        }
    };
    let record_nsid = nsid_static(<M::Record as XrpcResp>::NSID);
    Ok((page, record_nsid))
}

async fn list_mirror<M, V, F>(state: &AppState, q: TypedListQuery<F>) -> Result<Response, XrpcError>
where
    M: MirrorOf,
    V: serde::de::DeserializeOwned + Serialize + NormalizeRepoRefs + Send + 'static,
    F: ListFilter,
{
    let (page, record_nsid) = mirror_edge_page::<M, F>(state, &q)?;
    let permit = state.heavy_permit()?;
    let views = hydrate_record_stream::<V>(
        &state.anonymous(),
        record_nsid,
        page.items,
        HitProvenance::Indexed,
    );
    Ok(json_stream::<RecordView<V>, _>(
        "items",
        views,
        paged_tail(page.next.map(PageToken::encode_token), page.total),
        permit,
    ))
}

fn count_mirror<M: MirrorOf>(state: &AppState, q: CountQuery) -> Result<CountResponse, XrpcError> {
    let subject = parse_subject(&q.subject, M::SHAPE)?;
    let key = EdgeKey::new(nsid_static(M::EDGE_KIND), subject);
    Ok(CountResponse {
        count: state.edges.count(&key),
        distinct_authors: state.edges.count_distinct_authors(&key),
    })
}

async fn list_stars(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_records_by_distinct_author::<StarRecord, Star<DefaultStr>>(&state, q).await
}

async fn count_stars(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<StarRecord>(&state, q).map(Json)
}

async fn get_star(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<GetEdgeQuery>,
) -> Result<Json<EdgeUriResponse>, XrpcError> {
    get_for::<StarRecord>(&state, q).map(Json)
}

#[derive(Serialize)]
struct SubscriptionForActorResponse {
    uri: AtUri<DefaultStr>,
    ignore: bool,
}

async fn get_subscription_for_actor(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<GetEdgeQuery>,
) -> Result<Json<SubscriptionForActorResponse>, XrpcError> {
    let subject = parse_subject(&q.subject, SubscriptionRecord::SHAPE)?;
    subscription_for_actor(&state.edges, &subject, &q.actor)
        .map(Json)
        .ok_or(XrpcError::NotFound)
}

fn subscription_for_actor(
    edges: &Edges,
    subject: &SubjectRef,
    actor: &Did<DefaultStr>,
) -> Option<SubscriptionForActorResponse> {
    let find = |kind: &'static str| {
        let key = EdgeKey::new(nsid_static(kind), subject.clone());
        edges.viewer_source(&key, actor)
    };
    // a mute is a subscription record too, so comparing uris compares tid rkeys and the newer one wins
    let (uri, ignore) = match (
        find(SubscriptionRecord::NSID),
        find(SUBSCRIPTION_IGNORE_KIND),
    ) {
        (Some(sub), Some(mute)) if mute.as_str() > sub.as_str() => (mute, true),
        (Some(sub), _) => (sub, false),
        (None, Some(mute)) => (mute, true),
        (None, None) => return None,
    };
    Some(SubscriptionForActorResponse { uri, ignore })
}

async fn list_follows(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    let subject = parse_subject(&q.subject, FollowRecord::SHAPE)?;
    let (page, nsid) = distinct_author_page::<FollowRecord>(&state, &q)?;
    follow_list_response(&state, page, nsid, subject.as_did().cloned())
}

async fn count_follows(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<FollowRecord>(&state, q).map(Json)
}

async fn get_follow(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<GetEdgeQuery>,
) -> Result<Json<EdgeUriResponse>, XrpcError> {
    get_for::<FollowRecord>(&state, q).map(Json)
}

async fn list_issues(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<TypedListQuery<IssueFilter>>,
) -> Result<Response, XrpcError> {
    let state = state.seen_by(auth_did(&auth).as_ref());
    list_tickets(&state, &q, TICKET_ISSUE_KIND)
}

async fn count_issues(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<TypedCountQuery<IssueFilter>>,
) -> Result<Json<CountResponse>, XrpcError> {
    let state = state.seen_by(auth_did(&auth).as_ref());
    count_typed_of::<TicketRecord, _>(&state, q, TICKET_ISSUE_KIND).map(Json)
}

async fn list_pulls(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<TypedListQuery<PullFilter>>,
) -> Result<Response, XrpcError> {
    let state = state.seen_by(auth_did(&auth).as_ref());
    list_tickets(&state, &q, TICKET_PULL_KIND)
}

async fn count_pulls(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<TypedCountQuery<PullFilter>>,
) -> Result<Json<CountResponse>, XrpcError> {
    let state = state.seen_by(auth_did(&auth).as_ref());
    count_typed_of::<TicketRecord, _>(&state, q, TICKET_PULL_KIND).map(Json)
}

fn list_tickets<F: ListFilter>(
    state: &AppState,
    q: &TypedListQuery<F>,
    kind: &'static str,
) -> Result<Response, XrpcError> {
    let (page, nsid) = record_edge_page_of::<TicketRecord, _>(state, q, kind)?;
    let permit = state.heavy_permit()?;
    let owned = state.clone();
    let scope = ServedScope::current();
    let items = hydrate_record_stream::<Ticket<DefaultStr>>(
        state,
        nsid,
        page.items,
        HitProvenance::Indexed,
    )
    .then(move |view| {
        let owned = owned.clone();
        scope.clone().carry(async move {
            match view {
                Ok(v) => Ok(enrich_ticket_view(&owned, v).await),
                Err(e) => Err(e),
            }
        })
    });
    Ok(json_stream::<StatefulItem<Ticket<DefaultStr>>, _>(
        "items",
        items,
        paged_tail(page.next.map(PageToken::encode_token), page.total),
        permit,
    ))
}

#[allow(dead_code)]
async fn list_feed_comments(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_records::<FeedCommentRecord, FeedComment<DefaultStr>, _>(&state, q).await
}

// todo: distinctAuthors arent really distinct because right now authors are just the repo
async fn count_feed_comments(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<FeedCommentRecord>(&state, q).map(Json)
}

async fn list_reactions(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_records::<ReactionRecord, Reaction<DefaultStr>, _>(&state, q).await
}

async fn count_reactions(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<ReactionRecord>(&state, q).map(Json)
}

#[derive(Debug, Deserialize)]
struct PatchListQuery {
    ticket: AtUri<DefaultStr>,
    cursor: Option<String>,
    offset: Option<PageOffset>,
    limit: Option<u32>,
    #[serde(default)]
    order: Order,
}

async fn list_patches(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<PatchListQuery>,
) -> Result<Response, XrpcError> {
    let q = TypedListQuery {
        subject: SubjectQuery::Uri(q.ticket),
        cursor: q.cursor,
        offset: q.offset,
        limit: q.limit,
        order: q.order,
        filter: NoFilter,
    };
    list_records::<PatchRecord, Patch<DefaultStr>, _>(&state, q).await
}

async fn list_collaborators(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    let state = state.seen_by(auth_did(&auth).as_ref());
    let (page, nsid) = record_edge_page::<CollaboratorRecord, NoFilter>(&state, &q)?;
    collaborator_list_response(&state, page, nsid)
}

async fn count_collaborators(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    let state = state.seen_by(auth_did(&auth).as_ref());
    count_for::<CollaboratorRecord>(&state, q).map(Json)
}

async fn list_repos(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    let (mut page, nsid) = record_edge_page::<ManifestRecord, NoFilter>(&state, &q)?;
    if q.first_page() {
        let owner = parse_subject(&q.subject, ManifestRecord::SHAPE)?;
        let repos = state.edges.private_repos_owned_by(&owner);
        ahead_of_public(&mut page, repos.iter().map(view::manifest_uri));
    }
    record_list_response::<Manifest<DefaultStr>>(&state, page, nsid)
}

fn ahead_of_public(page: &mut EdgePage, uris: impl Iterator<Item = AtUri<DefaultStr>>) {
    let items: Vec<_> = uris
        .map(|uri| EdgeItem {
            uri,
            sort_micros: 0,
            sort_source: 0,
        })
        .collect();
    if items.is_empty() {
        return;
    }
    // the lexicon omits total from merged lists
    page.total = None;
    page.items.splice(0..0, items);
}

async fn count_repos(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<ManifestRecord>(&state, q).map(Json)
}

fn private_forks_of(state: &AppState, source: &SubjectRef) -> Vec<PrivateFork> {
    let (Some(source), Some(viewer)) = (source.as_did(), state.edges.viewer()) else {
        return Vec::new();
    };
    if !state.claims.is_claimed(&view::manifest_uri(source)) || state.private.refuses(source, None)
    {
        return Vec::new();
    }
    let mut forks = state.private.forks_of(&viewer, source);
    forks.retain(|fork| !state.claims.is_claimed(&view::manifest_uri(&fork.repo)));
    forks
}

async fn count_forks(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    let state = state.seen_by(auth_did(&auth).as_ref());
    let subject = parse_subject(&q.subject, FORK_SUBJECT_SHAPE)?;
    let private = private_forks_of(&state, &subject);
    let key = EdgeKey::new(nsid_static(REPO_SOURCE_EDGE_KIND), subject);
    let public = state.edges.sources_for(&key);
    let count = (public.len() + private.len()) as u64;
    // the edge index counts a manifest's repo did as its author, not its owner
    let distinct_authors = public
        .iter()
        .filter_map(authority_did)
        .map(|repo| state.claims.repo(&repo).map_or(repo, |(owner, _)| owner))
        .chain(private.into_iter().map(|fork| fork.owner))
        .collect::<std::collections::HashSet<_>>()
        .len() as u64;
    Ok(Json(CountResponse {
        count,
        distinct_authors,
    }))
}

const PRIVATE_FORK_CURSOR: &str = "private:";

async fn list_forks(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    let state = state.seen_by(auth_did(&auth).as_ref());
    let subject = parse_subject(&q.subject, FORK_SUBJECT_SHAPE)?;
    let key = EdgeKey::new(nsid_static(REPO_SOURCE_EDGE_KIND), subject);
    let limit = parse_limit(q.limit)?;
    let private = private_forks_of(&state, &key.subject);

    let private_cursor = q
        .cursor
        .as_deref()
        .and_then(|cursor| cursor.strip_prefix(PRIVATE_FORK_CURSOR));
    let (skip_private, start_public) = match (private_cursor, q.offset) {
        (Some(repo), None) => {
            let repo = Did::new_owned(repo)
                .map_err(|_| XrpcError::InvalidParams("cursor: invalid private fork DID".into()))?;
            // forks come in did order, so a cursor pointing to a removed fork still finds its place
            let skip = private.partition_point(|fork| fork.repo <= repo);
            (skip, PageCursor::Start.into())
        }
        _ => match parse_start(q.cursor.as_deref(), q.offset)? {
            start @ PageStart::Cursor(PageCursor::Start) => (0, start),
            start @ PageStart::Cursor(PageCursor::After(_)) => (private.len(), start),
            PageStart::Offset(offset) => {
                let len = private.len() as u64;
                let skip = offset.get().min(len) as usize;
                (
                    skip,
                    PageOffset::new(offset.get().saturating_sub(len)).into(),
                )
            }
        },
    };
    let private_end = (skip_private + limit.get() as usize).min(private.len());
    let mut items = private[skip_private..private_end]
        .iter()
        .map(|fork| EdgeItem {
            uri: view::manifest_uri(&fork.repo),
            sort_micros: 0,
            sort_source: 0,
        })
        .collect::<Vec<_>>();
    let (public_total, cursor) = match PageLimit::new(limit.get() - items.len() as u32) {
        Ok(remaining) => {
            let page = state.edges.list(&key, start_public, remaining, q.dir());
            items.extend(page.items);
            (
                page.total.unwrap_or_default().get(),
                page.next.map(PageToken::encode_token),
            )
        }
        Err(_) => {
            let total = state.edges.count(&key);
            let cursor = (private_end < private.len() || total > 0).then(|| {
                format!(
                    "{PRIVATE_FORK_CURSOR}{}",
                    private[private_end - 1].repo.as_str()
                )
            });
            (total, cursor)
        }
    };
    let total = TotalCount::from(public_total + private.len() as u64);
    record_list_response_with_tail::<Manifest<DefaultStr>>(
        &state,
        items,
        nsid_static(ManifestRecord::NSID),
        paged_tail(cursor, Some(total)),
    )
}

async fn list_public_keys(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_records::<SshKeyRecord, SshKey<DefaultStr>, _>(&state, q).await
}

async fn count_public_keys(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<SshKeyRecord>(&state, q).map(Json)
}

struct NetworkVouchQuery {
    actors: Vec<Did<DefaultStr>>,
    start: PageCursor,
    limit: PageLimit,
}

fn one_query_value(query: Option<&str>, key: &str) -> Result<Option<String>, XrpcError> {
    let values = collect_repeated(query, key);
    match values.as_slice() {
        [] => Ok(None),
        [value] => Ok(Some(value.clone())),
        _ => Err(XrpcError::InvalidParams(format!(
            "{key} may only be specified once"
        ))),
    }
}

fn parse_network_vouch_query(query: Option<&str>) -> Result<NetworkVouchQuery, XrpcError> {
    let actors = collect_repeated(query, "actors");
    if actors.is_empty() {
        return Err(XrpcError::InvalidParams(
            "at least one actor required".into(),
        ));
    }
    if actors.len() > BULK_LIMIT {
        return Err(XrpcError::InvalidParams(format!(
            "at most {BULK_LIMIT} actors per request"
        )));
    }
    let actors = actors
        .iter()
        .map(|actor| {
            Did::<DefaultStr>::new_owned(actor)
                .map_err(|_| XrpcError::InvalidParams(format!("invalid did: {actor}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = std::collections::HashSet::new();
    let actors = actors
        .into_iter()
        .filter(|actor| seen.insert(actor.as_ref().to_owned()))
        .collect::<Vec<_>>();
    let cursor = one_query_value(query, "cursor")?;
    if actors.len() > 1 && cursor.is_some() {
        return Err(XrpcError::InvalidParams(
            "cursor requires exactly one actor".into(),
        ));
    }
    let limit = one_query_value(query, "limit")?
        .map(|limit| {
            limit
                .parse::<u32>()
                .map_err(|_| XrpcError::InvalidParams(format!("invalid limit: {limit}")))
        })
        .transpose()?;
    Ok(NetworkVouchQuery {
        actors,
        start: parse_vouch_cursor(cursor.as_deref())?,
        limit: parse_limit(limit)?,
    })
}

const VOUCH_KIND_VOUCH: &str = "vouch";

fn network_of(actor: &Did<DefaultStr>, vouched: Vec<String>) -> std::collections::HashSet<String> {
    vouched
        .into_iter()
        .chain(std::iter::once(actor.as_ref().to_owned()))
        .collect()
}

async fn vouch_network(
    state: &AppState,
    actor: &Did<DefaultStr>,
) -> std::collections::HashSet<String> {
    let nsid = nsid_static("org.tangled.graph.vouch");
    let public = &state.anonymous();
    let sources = state.edges.sources_for(&EdgeKey::new(
        nsid_static("org.tangled.graph.vouch.by"),
        SubjectRef::Did(actor.clone()),
    ));
    let vouched = stream::iter(sources)
        .map(|uri| {
            let nsid = nsid.clone();
            async move {
                let subject = uri.rkey().map(|rkey| rkey.as_ref().to_owned())?;
                let view = hydrate_record_view::<Vouch<DefaultStr>>(public, &nsid, uri)
                    .await
                    .ok()??;
                (AsRef::<str>::as_ref(&view.value.kind) == VOUCH_KIND_VOUCH).then_some(subject)
            }
        })
        .buffer_unordered(FETCH_CONCURRENCY)
        .filter_map(|subject| async move { subject })
        .collect()
        .await;
    network_of(actor, vouched)
}

#[derive(Clone, Copy)]
enum VouchList {
    Received,
    Sent,
}

fn vouch_page(edges: &Edges, key: &EdgeKey, list: VouchList, cursor: PageCursor) -> EdgePage {
    let limit = PageLimit::new(PageLimit::MAX).unwrap();
    match list {
        VouchList::Received => edges.list_distinct_authors(key, cursor, limit, SortDir::Desc),
        VouchList::Sent => edges.list(key, cursor, limit, SortDir::Desc),
    }
}

fn vouch_items(
    edges: &Edges,
    key: EdgeKey,
    list: VouchList,
    start: PageCursor,
) -> impl Iterator<Item = EdgeItem> + '_ {
    vouch_items_from(start, move |cursor| vouch_page(edges, &key, list, cursor))
}

fn vouch_items_from(
    start: PageCursor,
    mut fetch: impl FnMut(PageCursor) -> EdgePage,
) -> impl Iterator<Item = EdgeItem> {
    let mut next = Some(start);
    let mut items = Vec::<EdgeItem>::new().into_iter();
    std::iter::from_fn(move || {
        loop {
            if let Some(item) = items.next() {
                return Some(item);
            }
            let cursor = next.take()?;
            let page = fetch(cursor);
            next = page.next.map(PageCursor::After);
            items = page.items.into_iter();
        }
    })
}

fn merge_vouches(
    received: impl Iterator<Item = EdgeItem>,
    sent: impl Iterator<Item = EdgeItem>,
) -> impl Iterator<Item = EdgeItem> {
    let mut received = received.peekable();
    let mut sent = sent.peekable();
    std::iter::from_fn(move || match (received.peek(), sent.peek()) {
        (Some(left), Some(right)) => match left.sort_token().cmp(&right.sort_token()) {
            std::cmp::Ordering::Greater => received.next(),
            std::cmp::Ordering::Less => sent.next(),
            std::cmp::Ordering::Equal => {
                sent.next();
                received.next()
            }
        },
        (Some(_), None) => received.next(),
        (None, Some(_)) => sent.next(),
        (None, None) => None,
    })
}

fn parse_vouch_cursor(raw: Option<&str>) -> Result<PageCursor, XrpcError> {
    let Some(raw) = raw else {
        return Ok(PageCursor::Start);
    };
    PageToken::decode_token(raw)
        .or_else(|_| {
            raw.parse::<u64>()
                .map(|micros| PageToken::new(micros, 0))
                .map_err(|_| CursorParseError::Malformed)
        })
        .map(PageCursor::After)
        .map_err(|error| XrpcError::InvalidParams(format!("cursor: {error}")))
}

fn paginate_vouches(
    candidates: impl Iterator<Item = EdgeItem>,
    limit: PageLimit,
) -> (Vec<EdgeItem>, Option<String>) {
    let limit = limit.get() as usize;
    let mut seen = std::collections::HashSet::new();
    let mut items = candidates
        .filter(|item| seen.insert(item.uri.clone()))
        .take(limit + 1)
        .collect::<Vec<_>>();
    let has_more = items.len() > limit;
    items.truncate(limit);
    let next = has_more.then(|| items.last().unwrap().sort_token().encode_token());
    (items, next)
}

fn network_vouch_page(
    edges: &Edges,
    actor: &Did<DefaultStr>,
    network: &VouchNetworkFilter,
    start: PageCursor,
    limit: PageLimit,
) -> (Vec<EdgeItem>, Option<String>) {
    let received = vouch_items(
        edges,
        EdgeKey::new(
            nsid_static("org.tangled.graph.vouch"),
            SubjectRef::Did(actor.clone()),
        ),
        VouchList::Received,
        start,
    )
    .filter(|item| network.matches_author(item));
    let sent = vouch_items(
        edges,
        EdgeKey::new(
            nsid_static("org.tangled.graph.vouch.by"),
            SubjectRef::Did(actor.clone()),
        ),
        VouchList::Sent,
        start,
    )
    .filter(|item| network.matches_subject(item));
    paginate_vouches(merge_vouches(received, sent), limit)
}

fn network_vouch_pages(
    edges: &Edges,
    actors: &[Did<DefaultStr>],
    network: &VouchNetworkFilter,
    start: PageCursor,
    limit: PageLimit,
) -> (Vec<(Did<DefaultStr>, EdgeItem)>, Option<String>) {
    let single = actors.len() == 1;
    let mut next_cursor = None;
    let mut tagged = Vec::new();
    for actor in actors {
        let (items, cursor) = network_vouch_page(edges, actor, network, start, limit);
        tagged.extend(items.into_iter().map(|item| (actor.clone(), item)));
        if single {
            next_cursor = cursor;
        }
    }
    (tagged, next_cursor)
}

#[cfg(test)]
mod repo_name_tests {
    use super::*;

    #[test]
    fn a_mixed_case_lookup_should_work_fine_w_lowercase_claims_index() {
        let claims = ClaimIndex::new();
        let edges = Edges::new(Arc::new(EdgeStore::new(
            bobbin_runtime::RuntimeHasher::default(),
        )));
        let owner = Did::<DefaultStr>::new_owned("did:plc:nel").unwrap();
        claims.upsert_manifest(
            &AtUri::<DefaultStr>::new_owned("at://did:plc:reef/org.tangled.repo.manifest/self")
                .unwrap(),
            &owner,
            "shell-cove",
            Vec::new(),
        );
        claims.upsert_declaration(
            &AtUri::<DefaultStr>::new_owned(
                "at://did:plc:nel/org.tangled.repo.declaration/shell-cove",
            )
            .unwrap(),
            &Did::<DefaultStr>::new_owned("did:plc:reef").unwrap(),
        );
        assert_eq!(
            repo_did(&claims, &edges, &owner, "Shell-Cove"),
            Some(Did::<DefaultStr>::new_owned("did:plc:reef").unwrap())
        );
    }
}

#[cfg(test)]
mod vouch_pagination_tests {
    use std::collections::HashSet;

    use super::*;
    use bobbin_runtime::RuntimeHasher;
    use bobbin_testkit::{at, did};
    use bobbin_types::edges::Edge;

    fn edge(kind: &'static str, subject: &Did<DefaultStr>, author: usize, micros: u64) -> Edge {
        Edge {
            kind: nsid_static(kind),
            subject: SubjectRef::Did(subject.clone()),
            source: at(&format!(
                "at://did:plc:author{author}/org.tangled.graph.vouch/r{author}"
            )),
            sort_micros: micros,
        }
    }

    #[test]
    fn received_filter_reaches_beyond_the_first_candidate_page() {
        let edges = Edges::new(Arc::new(EdgeStore::new(RuntimeHasher::from_seeds(
            1, 2, 3, 4,
        ))));
        let store = edges.unchecked_for_seeding();
        let subject = did("did:plc:subject");
        (0..=PageLimit::MAX as usize).for_each(|author| {
            store.add(edge(
                "org.tangled.graph.vouch",
                &subject,
                author,
                author as u64,
            ));
        });
        let key = EdgeKey::new(
            nsid_static("org.tangled.graph.vouch"),
            SubjectRef::Did(subject),
        );
        let candidates = vouch_items(&edges, key, VouchList::Received, PageCursor::Start)
            .filter(|item| item.uri.as_ref().starts_with("at://did:plc:author0/"));
        let (items, cursor) = paginate_vouches(candidates, PageLimit::new(1).unwrap());

        assert_eq!(items.len(), 1);
        assert!(items[0].uri.as_ref().starts_with("at://did:plc:author0/"));
        assert!(cursor.is_none());
    }

    #[test]
    fn cursor_walk_keeps_every_timestamp_tie() {
        let edges = Edges::new(Arc::new(EdgeStore::new(RuntimeHasher::from_seeds(
            1, 2, 3, 4,
        ))));
        let store = edges.unchecked_for_seeding();
        let subject = did("did:plc:subject");
        store.add(edge("org.tangled.graph.vouch", &subject, 1, 42));
        store.add(edge("org.tangled.graph.vouch.by", &subject, 2, 42));
        store.add(edge("org.tangled.graph.vouch", &subject, 3, 42));
        let received = EdgeKey::new(
            nsid_static("org.tangled.graph.vouch"),
            SubjectRef::Did(subject.clone()),
        );
        let sent = EdgeKey::new(
            nsid_static("org.tangled.graph.vouch.by"),
            SubjectRef::Did(subject),
        );
        let mut start = PageCursor::Start;
        let mut uris = Vec::new();

        loop {
            let candidates = merge_vouches(
                vouch_items(&edges, received.clone(), VouchList::Received, start),
                vouch_items(&edges, sent.clone(), VouchList::Sent, start),
            );
            let (items, cursor) = paginate_vouches(candidates, PageLimit::new(1).unwrap());
            uris.extend(items.into_iter().map(|item| item.uri));
            let Some(cursor) = cursor else {
                break;
            };
            assert_eq!(cursor.len(), 24);
            start = parse_vouch_cursor(Some(&cursor)).unwrap();
        }

        assert_eq!(uris.len(), 3);
        assert_eq!(uris.iter().collect::<HashSet<_>>().len(), 3);
    }

    #[test]
    fn page_fetch_is_deferred_until_items_are_needed() {
        let calls = std::cell::Cell::new(0usize);
        let item = |source: u32| EdgeItem {
            uri: at(&format!(
                "at://did:plc:author/org.tangled.graph.vouch/r{source}"
            )),
            sort_micros: 42,
            sort_source: source,
        };
        let mut items = vouch_items_from(PageCursor::Start, |cursor| {
            calls.set(calls.get() + 1);
            match cursor {
                PageCursor::Start => EdgePage {
                    items: vec![item(3), item(2)],
                    next: Some(PageToken::new(42, 2)),
                    total: None,
                },
                PageCursor::After(token) => {
                    assert_eq!(token, PageToken::new(42, 2));
                    EdgePage {
                        items: vec![item(1)],
                        next: None,
                        total: None,
                    }
                }
            }
        });
        assert_eq!(calls.get(), 0);
        assert_eq!(items.next().unwrap().sort_source, 3);
        assert_eq!(calls.get(), 1);
        assert_eq!(items.next().unwrap().sort_source, 2);
        assert_eq!(calls.get(), 1);
        assert_eq!(items.next().unwrap().sort_source, 1);
        assert_eq!(calls.get(), 2);
        assert!(items.next().is_none());
        assert!(items.next().is_none());
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn deferred_fetch_continues_through_an_empty_page_with_a_cursor() {
        let calls = std::cell::Cell::new(0usize);
        let mut items = vouch_items_from(PageCursor::Start, |cursor| {
            calls.set(calls.get() + 1);
            match cursor {
                PageCursor::Start => EdgePage {
                    items: Vec::new(),
                    next: Some(PageToken::new(42, 2)),
                    total: None,
                },
                PageCursor::After(token) => {
                    assert_eq!(token, PageToken::new(42, 2));
                    EdgePage {
                        items: vec![EdgeItem {
                            uri: at("at://did:plc:author/org.tangled.graph.vouch/r1"),
                            sort_micros: 42,
                            sort_source: 1,
                        }],
                        next: None,
                        total: None,
                    }
                }
            }
        });
        assert_eq!(items.next().unwrap().sort_source, 1);
        assert_eq!(calls.get(), 2);
        assert!(items.next().is_none());
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn decimal_vouch_cursor_keeps_legacy_resume_semantics() {
        assert_eq!(
            parse_vouch_cursor(Some("42")).unwrap(),
            PageCursor::After(PageToken::new(42, 0)),
        );
    }

    fn vouch_edge(
        kind: &'static str,
        index_subject: &Did<DefaultStr>,
        author: &Did<DefaultStr>,
        record_subject: &Did<DefaultStr>,
        micros: u64,
    ) -> Edge {
        Edge {
            kind: nsid_static(kind),
            subject: SubjectRef::Did(index_subject.clone()),
            source: at(&format!(
                "at://{author}/org.tangled.graph.vouch/{record_subject}"
            )),
            sort_micros: micros,
        }
    }

    #[test]
    fn viewer_authored_direct_vouch_is_returned() {
        let edges = Edges::new(Arc::new(EdgeStore::new(RuntimeHasher::from_seeds(
            1, 2, 3, 4,
        ))));
        let store = edges.unchecked_for_seeding();
        let viewer = did("did:plc:viewer");
        let actor = did("did:plc:actor");
        store.add(vouch_edge(
            "org.tangled.graph.vouch",
            &actor,
            &viewer,
            &actor,
            42,
        ));
        let network = VouchNetworkFilter::new(network_of(&viewer, Vec::new()));
        let (items, _) = network_vouch_page(
            &edges,
            &actor,
            &network,
            PageCursor::Start,
            PageLimit::new(10).unwrap(),
        );

        assert_eq!(items.len(), 1);
        assert_eq!(authority_did(&items[0].uri), Some(viewer));
    }

    #[test]
    fn sent_vouches_match_their_record_subject_against_the_network() {
        let edges = Edges::new(Arc::new(EdgeStore::new(RuntimeHasher::from_seeds(
            1, 2, 3, 4,
        ))));
        let store = edges.unchecked_for_seeding();
        let actor = did("did:plc:actor");
        let member = did("did:plc:member");
        let outsider = did("did:plc:outsider");
        store.add(vouch_edge(
            "org.tangled.graph.vouch.by",
            &actor,
            &actor,
            &member,
            42,
        ));
        store.add(vouch_edge(
            "org.tangled.graph.vouch.by",
            &actor,
            &actor,
            &outsider,
            41,
        ));
        let network = VouchNetworkFilter::new(HashSet::from([member.as_ref().to_owned()]));
        let (items, _) = network_vouch_page(
            &edges,
            &actor,
            &network,
            PageCursor::Start,
            PageLimit::new(10).unwrap(),
        );

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].uri.rkey().unwrap().as_ref(), member.as_ref());
    }

    #[test]
    fn batch_tags_each_actor_and_applies_the_limit_per_actor() {
        let edges = Edges::new(Arc::new(EdgeStore::new(RuntimeHasher::from_seeds(
            1, 2, 3, 4,
        ))));
        let store = edges.unchecked_for_seeding();
        let first = did("did:plc:first");
        let second = did("did:plc:second");
        let authors = [
            did("did:plc:author1"),
            did("did:plc:author2"),
            did("did:plc:author3"),
            did("did:plc:author4"),
        ];
        for (index, actor) in [first.clone(), second.clone()].iter().enumerate() {
            for offset in 0..2 {
                let author = &authors[index * 2 + offset];
                store.add(vouch_edge(
                    "org.tangled.graph.vouch",
                    actor,
                    author,
                    actor,
                    10 - offset as u64,
                ));
            }
        }
        let query = parse_network_vouch_query(Some(
            "actors=did%3Aplc%3Afirst&actors=did%3Aplc%3Asecond&limit=1",
        ))
        .unwrap();
        let network = VouchNetworkFilter::new(
            authors
                .iter()
                .map(|author| author.as_ref().to_owned())
                .collect(),
        );
        let (items, cursor) =
            network_vouch_pages(&edges, &query.actors, &network, query.start, query.limit);

        assert_eq!(
            items
                .iter()
                .map(|(actor, _)| actor.clone())
                .collect::<Vec<_>>(),
            vec![first, second]
        );
        assert!(cursor.is_none());
    }

    #[test]
    fn repeated_actors_collapse_into_one_group() {
        let query = parse_network_vouch_query(Some(
            "actors=did%3Aplc%3Afirst&actors=did%3Aplc%3Afirst&actors=did%3Aplc%3Asecond",
        ))
        .unwrap();

        assert_eq!(
            query.actors,
            vec![did("did:plc:first"), did("did:plc:second")]
        );
    }

    fn vouch_state(edges: Arc<EdgeStore>) -> AppState {
        AppState::new(
            Arc::new(bobbin_record_lru::LruRecordStore::new(
                bobbin_record_lru::CacheCapacity::from_bytes(64 * 1024),
            )),
            SlingshotClient::with_default_http(url::Url::parse("http://127.0.0.1:1").unwrap())
                .unwrap(),
            edges,
            Arc::new(CoverageWatch::new()),
            Arc::new(
                bobbin_search::SearchIndex::new(
                    bobbin_search::DEFAULT_WRITER_HEAP_BYTES,
                    Arc::new(bobbin_runtime::SystemClock::new()),
                )
                .unwrap(),
            ) as Arc<dyn SearchReader>,
            Arc::new(RepoIdResolver::detached(RuntimeHasher::default())),
            Arc::new(crate::default_directory()),
        )
    }

    pub(super) async fn viewers(
        State(state): State<AppState>,
        Seen(seen): Seen,
    ) -> Json<(bool, bool)> {
        Json((
            state.edges.viewer().is_some(),
            seen.edges.viewer().is_some(),
        ))
    }

    #[tokio::test]
    async fn the_inner_router_uses_the_viewer_from_each_request() {
        let mut key = vec![0x81, 0x26];
        key.extend([5; 32]);
        let signer = Arc::new(
            ServiceSigner::new(
                did("did:web:bobbin.example"),
                &format!("z{}", bs58::encode(key).into_string()),
                None,
                &bobbin_runtime::OsEntropy,
            )
            .unwrap(),
        );
        let state = vouch_state(Arc::new(EdgeStore::new(RuntimeHasher::default())))
            .with_signer(Some(signer.clone()));
        let token = signer.viewer_token(
            &did("did:plc:viewer"),
            state.clock.now_unix_micros().raw() / 1_000_000,
            60,
        );
        let verified = auth::signed_viewer(&state, &token).unwrap();
        let first = state.clone().seen_by(Some(&verified)).self_router();

        for (router, token, expected) in [
            (first, Some(token), (false, true)),
            (state.self_router(), None, (false, false)),
        ] {
            let mut request = axum::http::Request::get("/__test/viewers");
            if let Some(token) = token {
                request = request.header(viewer::X_TANGLED_VIEWER, token);
            }
            let response = router
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body = axum::body::to_bytes(response.into_body(), 1024)
                .await
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<(bool, bool)>(&body).unwrap(),
                expected
            );
        }
    }

    fn cache_vouch(
        state: &AppState,
        author: &Did<DefaultStr>,
        subject: &Did<DefaultStr>,
        kind: &str,
    ) {
        let at = at(&format!("at://{author}/org.tangled.graph.vouch/{subject}"));
        let value = serde_json::json!({
            "$type": "org.tangled.graph.vouch",
            "kind": kind,
            "createdAt": "2026-05-01T00:00:00Z"
        });
        state.records.put(
            at.clone(),
            Arc::new(RecordBody {
                uri: at,
                cid: Cid::new(b"bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i")
                    .unwrap(),
                value: serde_json::to_vec(&value).unwrap().into(),
            }),
        );
    }

    #[tokio::test]
    async fn a_denounced_did_stays_out_of_the_viewer_network() {
        let edges = Arc::new(EdgeStore::new(RuntimeHasher::from_seeds(1, 2, 3, 4)));
        let viewer = did("did:plc:viewer");
        let friend = did("did:plc:friend");
        let enemy = did("did:plc:enemy");
        edges.add(vouch_edge(
            "org.tangled.graph.vouch.by",
            &viewer,
            &viewer,
            &friend,
            42,
        ));
        edges.add(vouch_edge(
            "org.tangled.graph.vouch.by",
            &viewer,
            &viewer,
            &enemy,
            41,
        ));
        let state = vouch_state(edges);
        cache_vouch(&state, &viewer, &friend, "vouch");
        cache_vouch(&state, &viewer, &enemy, "denounce");

        let network = vouch_network(&state, &viewer).await;

        assert!(network.contains(friend.as_ref()));
        assert!(!network.contains(enemy.as_ref()));
        assert!(network.contains(viewer.as_ref()));
    }

    #[test]
    fn cursor_is_rejected_for_multiple_actors() {
        assert!(matches!(
            parse_network_vouch_query(Some(
                "actors=did%3Aplc%3Afirst&actors=did%3Aplc%3Asecond&cursor=42"
            )),
            Err(XrpcError::InvalidParams(_))
        ));
    }
}

#[cfg(test)]
mod legacy_title_tests {
    use super::*;

    #[test]
    fn an_origin_legacy_title_survives_the_serve_boundary() {
        use bobbin_types::org_tangled::track::ticket::{Ticket, TicketTitle};
        let legacy = br#"{"$type":"org.tangled.track.ticket","title":"Notice to akai","state":"open","createdAt":"2026-10-23T12:04:35+03:00"}"#;
        let ticket: Ticket<DefaultStr> = deserialize_record(legacy).unwrap();
        let TicketTitle::MarkdownInline(title) = &ticket.title else {
            panic!("expected inline title")
        };
        assert_eq!(title.text.as_str(), "Notice to akai");
        let err = deserialize_record::<Ticket<DefaultStr>>(
            br#"{"$type":"org.tangled.track.ticket","title":17,"state":"open","createdAt":"2026-10-23T12:04:35+03:00"}"#,
        )
        .unwrap_err();
        assert!(matches!(err, XrpcError::InvalidRecord(_)));
    }
}

async fn list_network_vouches(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    RawQuery(query): RawQuery,
) -> Result<Response, XrpcError> {
    let q = parse_network_vouch_query(query.as_deref())?;
    let state = state.seen_by(auth_did(&auth).as_ref());
    let permit = state.heavy_permit()?;
    let vouch_nsid = nsid_static("org.tangled.graph.vouch");
    let (page_items, next_cursor) = match auth.as_ref() {
        Some(auth) => {
            let viewer = auth.did().into_static();
            let network = VouchNetworkFilter::new(vouch_network(&state, &viewer).await);
            network_vouch_pages(&state.edges, &q.actors, &network, q.start, q.limit)
        }
        None => (Vec::new(), None),
    };
    let views = hydrate_keyed_record_stream::<_, Vouch<DefaultStr>>(
        &state.anonymous(),
        vouch_nsid,
        page_items,
        HitProvenance::Indexed,
    )
    .map_ok(|(actor, view)| NetworkVouchItem { actor, view });
    Ok(json_stream::<NetworkVouchItem<Vouch<DefaultStr>>, _>(
        "items",
        views,
        paged_tail(next_cursor, None),
        permit,
    ))
}

async fn list_stars_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_mirror::<StarBy, Star<DefaultStr>, _>(&state, q).await
}
async fn count_stars_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_mirror::<StarBy>(&state, q).map(Json)
}

async fn list_reactions_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_mirror::<ReactionBy, Reaction<DefaultStr>, _>(&state, q).await
}
async fn count_reactions_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_mirror::<ReactionBy>(&state, q).map(Json)
}

async fn list_follows_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    let (page, nsid) = mirror_edge_page::<FollowBy, _>(&state, &q)?;
    follow_list_response(&state, page, nsid, None)
}
async fn count_follows_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_mirror::<FollowBy>(&state, q).map(Json)
}

#[derive(serde::Deserialize)]
struct InvitesByQuery {
    subject: Did<DefaultStr>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct InviteItem {
    uri: AtUri<DefaultStr>,
    knot: Did<DefaultStr>,
    repo: Did<DefaultStr>,
    added_by: Did<DefaultStr>,
    created_at: Datetime,
}

#[derive(serde::Serialize)]
struct InvitesByOutput {
    items: Vec<InviteItem>,
    pending: Vec<Did<DefaultStr>>,
    truncated: bool,
}

const COLLABORATOR_INVITE_COLLECTION: &str = "sh.tangled.repo.collaboratorInvite";

fn list_invites_by(
    state: &AppState,
    q: InvitesByQuery,
) -> Result<Json<InvitesByOutput>, XrpcError> {
    let subject = q.subject;
    if !state.invites.discovered() {
        return Err(XrpcError::Warming);
    }

    let offered: Vec<(InviteScope, Offer)> = state.invites.outstanding(&subject);
    let truncated = offered.len() > MAX_OUTSTANDING_OFFERS;

    let items = offered
        .into_iter()
        .take(MAX_OUTSTANDING_OFFERS)
        .map(|(scope, offer)| {
            let created_at = datetime_of(offer.offered_at).ok_or_else(|| {
                XrpcError::Internal(format!(
                    "offer to {} has timestamp we can't render, {}",
                    subject.as_ref(),
                    offer.offered_at.raw()
                ))
            })?;
            let uri = AtUri::<DefaultStr>::new_owned(format!(
                "at://{}/{}/{}",
                scope.repo.as_ref(),
                COLLABORATOR_INVITE_COLLECTION,
                subject.as_ref()
            ))
            .map_err(|e| {
                XrpcError::Internal(format!(
                    "offer to {} won't form record uri, {e}",
                    subject.as_ref()
                ))
            })?;
            Ok(InviteItem {
                uri,
                knot: scope.knot,
                repo: scope.repo,
                added_by: offer.invited_by,
                created_at,
            })
        })
        .collect::<Result<Vec<InviteItem>, XrpcError>>()?;

    Ok(Json(InvitesByOutput {
        items,
        pending: state.invites.pending(),
        truncated,
    }))
}

#[allow(dead_code)]
async fn list_collaborator_invites_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<InvitesByQuery>,
) -> Result<Json<InvitesByOutput>, XrpcError> {
    list_invites_by(&state, q)
}

async fn list_artifacts_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_mirror::<ArtifactBy, Artifact<DefaultStr>, _>(&state, q).await
}
async fn count_artifacts_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_mirror::<ArtifactBy>(&state, q).map(Json)
}

async fn list_collaborators_by(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    let (mut page, nsid) = mirror_edge_page::<CollaboratorBy, NoFilter>(&state, &q)?;
    let subject = parse_subject(&q.subject, CollaboratorBy::SHAPE)?;
    if q.first_page()
        && let Some(subject) = subject.as_did()
    {
        let repos = state
            .private
            .shared_with(state.edges.viewer().as_ref(), subject);
        let uris = repos.iter().filter_map(|repo| {
            AtUri::new_owned(format!(
                "at://{repo}/{}/{subject}",
                CollaboratorRecord::NSID
            ))
            .ok()
        });
        ahead_of_public(&mut page, uris);
    }
    collaborator_list_response(&state, page, nsid)
}
async fn count_collaborators_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_mirror::<CollaboratorBy>(&state, q).map(Json)
}

async fn list_feed_comments_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_mirror::<FeedCommentBy, FeedComment<DefaultStr>, _>(&state, q).await
}
async fn count_feed_comments_by(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_mirror::<FeedCommentBy>(&state, q).map(Json)
}

async fn list_label_definitions(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_records::<LabelDefinitionRecord, LabelDefinition<DefaultStr>, _>(&state, q).await
}

async fn count_label_definitions(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<LabelDefinitionRecord>(&state, q).map(Json)
}

async fn list_artifacts(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_records::<ArtifactRecord, Artifact<DefaultStr>, _>(&state, q).await
}

async fn count_artifacts(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<ArtifactRecord>(&state, q).map(Json)
}

async fn list_strings(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<TypedListQuery<NoFilter>>,
) -> Result<Response, XrpcError> {
    list_records::<SnippetStringRecord, SnippetString<DefaultStr>, _>(&state, q).await
}

async fn count_strings(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<CountQuery>,
) -> Result<Json<CountResponse>, XrpcError> {
    count_for::<SnippetStringRecord>(&state, q).map(Json)
}

#[derive(Deserialize)]
struct ResolveMiniDocParams {
    identifier: AtIdentifier<DefaultStr>,
}

async fn resolve_mini_doc(
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<ResolveMiniDocParams>,
) -> Result<Response, XrpcError> {
    let doc = repo::identity_doc(&state, &q.identifier).await?;
    Ok(Json(doc).into_response())
}

impl From<IdentityResolveError> for XrpcError {
    fn from(error: IdentityResolveError) -> Self {
        match error {
            IdentityResolveError::NotFound => Self::NotFound,
            IdentityResolveError::Upstream(message) => Self::UpstreamUnavailable(message),
            IdentityResolveError::Decode(message) => Self::InvalidRecord(message),
        }
    }
}

async fn get_ready(State(state): State<AppState>) -> (StatusCode, Json<CoverageEnvelope>) {
    let mut envelope = CoverageEnvelope::from(state.coverage.snapshot());
    envelope.stream = state
        .stream_health
        .as_deref()
        .map(|health| health.snapshot().into());
    let status = envelope
        .ready
        .then_some(StatusCode::OK)
        .unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
    (status, Json(envelope))
}

async fn get_coverage(State(state): State<AppState>) -> Json<CoverageEnvelope> {
    let mut envelope = CoverageEnvelope::from(state.coverage.snapshot());
    envelope.stream = state
        .stream_health
        .as_deref()
        .map(|health| health.snapshot().into());
    Json(envelope)
}
// enough for a write to travel pds -> relay -> indexer -> bobbin, plus slack
// for a slow hop
const AWAIT_RECORD_TIMEOUT: Duration = Duration::from_secs(5);
/// how long a member waits for a pull to catch up with a roster change
const SPACE_UPDATE_WAIT: Duration = Duration::from_secs(2);
const SPACE_BOOTSTRAP_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Deserialize)]
struct AwaitRecordQuery {
    uri: AtUri<DefaultStr>,
    cid: Option<ParsedCid>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AwaitRecordResponse {
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cid: Option<ParsedCid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<Box<str>>,
}

impl From<Settlement> for AwaitRecordResponse {
    fn from(s: Settlement) -> Self {
        Self {
            status: s.outcome.as_str(),
            cid: s.cid,
            reason: s.outcome.rejection().map(Rejection::as_str),
            detail: s.outcome.detail().map(Box::from),
        }
    }
}

async fn await_record(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<AwaitRecordQuery>,
) -> Result<Json<AwaitRecordResponse>, XrpcError> {
    let Some((collection, _)) = q.uri.collection().zip(q.uri.rkey()) else {
        return Err(XrpcError::InvalidParams(
            "uri must be at://<did>/<collection>/<rkey>".into(),
        ));
    };
    if !collection.as_str().starts_with(TANGLED_NSID_PREFIX)
        && !collection.as_str().starts_with(ORG_TANGLED_NSID_PREFIX)
    {
        return Err(XrpcError::InvalidParams(format!(
            "bobbin never sees {collection} records"
        )));
    }
    // records are only ever indexed under their did, a handle would wait forever
    let Some(repo) = authority_did(&q.uri) else {
        return Err(XrpcError::InvalidParams(
            "uri authority must be a did, not a handle".into(),
        ));
    };
    // Drop releases the await slot when the handler returns
    let _awaiting = state.awaiting.try_enter()?;
    let viewer = auth_did(&auth);
    let deadline = tokio::time::Instant::now() + state.await_timeout;
    // non-members wait on the firehose to time out like a made up repo. private records aren't on it
    let private = state.private.watch(&repo, viewer.as_ref(), &q.uri, q.cid);
    let watched_private = private.is_some();
    let watch = private.unwrap_or_else(|| state.settlements.watch(&q.uri, q.cid));
    let settled = match watch {
        Watch::Settled(s) => s,
        // Drop removes the waiter from the list when the handler returns,
        // so a timeout won't leave a channel no one is waiting on
        Watch::Waiting(_registration, rx) => match tokio::time::timeout_at(deadline, rx).await {
            Ok(Ok(s)) => s,
            Ok(Err(_)) | Err(_) => return Err(XrpcError::NotSettled),
        },
    };
    // a viewer who lost access waits out the deadline, and timing can't tell it from an unknown repo
    if watched_private {
        let settles = state.private.settles(&repo, viewer.as_ref());
        let settled = tokio::time::timeout_at(deadline, settles).await;
        if !settled.unwrap_or(false) || !state.private.permits(&repo, viewer.as_ref()) {
            tokio::time::sleep_until(deadline).await;
            return Err(XrpcError::NotSettled);
        }
    }
    // search commits in batches, so settled alone doesn't mean a listing sees it
    let _ = tokio::time::timeout(state.await_timeout, state.search.committed()).await;
    Ok(Json(settled.into()))
}
#[derive(Deserialize)]
#[allow(dead_code)]
struct ListRecipientsQuery {
    subject: String,
    collection: Option<Nsid<DefaultStr>>,
}

#[derive(Serialize)]
struct ListRecipientsResponse {
    dids: Vec<Did<DefaultStr>>,
}

async fn list_recipients(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    XrpcQuery(q): XrpcQuery<ListRecipientsQuery>,
) -> Result<Json<ListRecipientsResponse>, XrpcError> {
    use std::collections::BTreeSet;

    let subject_ref = if let Ok(uri) = AtUri::<DefaultStr>::new_owned(&q.subject) {
        SubjectRef::Uri(uri)
    } else if let Ok(did) = Did::<DefaultStr>::new_owned(&q.subject) {
        SubjectRef::Did(did)
    } else {
        return Err(XrpcError::InvalidParams(
            "subject must be an at-uri or did".into(),
        ));
    };
    let state = state.seen_by(auth_did(&auth).as_ref());

    let key = EdgeKey::new(nsid_static(SubscriptionRecord::NSID), subject_ref);
    let sources = state.edges.sources_for(&key);

    // NOTE: collection filtering intentionally disabled.
    // All subscribers are returned regardless of their stored collection filter.
    let filtered = sources;
    let mut seen = BTreeSet::new();
    let mut dids = Vec::new();
    for src in &filtered {
        if let Some(did) = owner_did_from_aturi(src)
            && seen.insert(did.clone())
        {
            dids.push(did);
        }
    }

    Ok(Json(ListRecipientsResponse { dids }))
}

async fn search_actors_typeahead(
    State(state): State<AppState>,
    XrpcQuery(q): XrpcQuery<ActorTypeaheadParams>,
) -> Result<Json<ActorTypeaheadResponse>, XrpcError> {
    let query = q.q.trim().trim_start_matches('@');
    if query.is_empty() {
        return Err(XrpcError::InvalidParams("q must not be empty".into()));
    }
    if query.len() > ACTOR_TYPEAHEAD_MAX_QUERY_BYTES {
        return Err(XrpcError::InvalidParams(format!(
            "q must be at most {ACTOR_TYPEAHEAD_MAX_QUERY_BYTES} bytes",
        )));
    }
    let limit = q.limit.unwrap_or(ACTOR_TYPEAHEAD_DEFAULT_LIMIT);
    if !(1..=ACTOR_TYPEAHEAD_MAX_LIMIT).contains(&limit) {
        return Err(XrpcError::InvalidParams(format!(
            "limit must be between 1 and {ACTOR_TYPEAHEAD_MAX_LIMIT}",
        )));
    }
    let _permit = state.heavy_permit()?;
    let suggestions = state
        .actors
        .suggest(query, limit)
        .await
        .map_err(map_actor_search_err)?;
    let actors = suggestions
        .into_iter()
        .map(|suggestion| {
            let uri = AtUri::from_parts_owned(
                suggestion.did.as_str(),
                "org.tangled.actor.profile",
                "self",
            )
            .expect("a DID + literal rkey can always assemble");
            ActorTypeaheadView {
                uri,
                did: suggestion.did,
                handle: suggestion.handle,
            }
        })
        .collect::<Vec<_>>();
    Ok(Json(ActorTypeaheadResponse { actors }))
}
fn map_actor_search_err(err: ActorIndexError) -> XrpcError {
    XrpcError::Internal(format!("actor search: {err}"))
}

fn map_proxy_error(err: KnotProxyError) -> XrpcError {
    match err {
        KnotProxyError::CircuitOpen => {
            XrpcError::UpstreamUnavailable("knot circuit breaker open".into())
        }
        KnotProxyError::BlockedHost { host } => {
            XrpcError::InvalidRecord(format!("knot host {host} is not public"))
        }
        KnotProxyError::PlaintextHttp { host } => {
            XrpcError::InvalidRecord(format!("knot host {host} requires https"))
        }
        KnotProxyError::Connect(e) => XrpcError::UpstreamUnavailable(format!("connect: {e}")),
        KnotProxyError::Timeout(e) => {
            XrpcError::UpstreamUnavailable(format!("upstream timeout: {e}"))
        }
        KnotProxyError::Redirect(e) => XrpcError::UpstreamUnavailable(format!("redirect: {e}")),
        KnotProxyError::Transport(e) => XrpcError::UpstreamUnavailable(format!("transport: {e}")),
        KnotProxyError::Upstream { status, .. } => {
            XrpcError::UpstreamUnavailable(format!("status {status}"))
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn blocked_knot_host_is_an_invalid_record() {
    let response = map_proxy_error(KnotProxyError::BlockedHost {
        host: "localhost".into(),
    })
    .into_response();
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    let bytes = axum::body::to_bytes(response.into_body(), 1024)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["error"], "InvalidRecord");
}

fn filter_request_headers(
    client: &HeaderMap,
    socket: SocketPeer,
    address: &ClientAddress,
) -> HeaderMap {
    let forwarded = RANGE_OR_CONDITIONAL_HEADERS
        .iter()
        .fold(HeaderMap::new(), |mut acc, name| {
            if let Some(value) = client.get(*name) {
                acc.insert((*name).clone(), value.clone());
            }
            acc
        });
    address
        .of(client, socket)
        .into_iter()
        .fold(forwarded, |mut acc, address| {
            acc.insert(X_FORWARDED_FOR.clone(), address);
            acc
        })
}

fn upstream_to_axum(resp: ProxyResponse) -> Response {
    let status = resp.status();
    let upstream_headers = resp.headers().clone();
    let body = Body::from_stream(resp.into_body_stream());
    let mut response = Response::builder()
        .status(status)
        .body(body)
        .expect("response body construction must succeed");
    let response_headers = response.headers_mut();
    PASSTHROUGH_HEADERS.iter().for_each(|name| {
        if let Some(value) = upstream_headers.get(*name) {
            response_headers.insert((*name).clone(), value.clone());
        }
    });
    response
}

async fn proxy_mirror_handler(
    state: AppState,
    headers: HeaderMap,
    socket: SocketPeer,
    params: ProxyParams,
    nsid: Nsid<DefaultStr>,
    private: bool,
) -> Result<Response, XrpcError> {
    forward_to_mirror(&state, &headers, socket, &params, &nsid, private)
        .await
        .map(upstream_to_axum)
}

// a repo param name not in this list skips the private check
const REPO_PARAMS: &[&str] = &[
    "repo",
    "repos",
    "baseRepo",
    "headRepo",
    "sourceRepo",
    "targetRepo",
];

fn repo_param_values(params: &ProxyParams) -> impl Iterator<Item = &str> {
    params
        .iter()
        .filter(|(key, _)| REPO_PARAMS.contains(&key.as_str()))
        .map(|(_, value)| value.as_str())
}

fn repo_params(params: &ProxyParams) -> impl Iterator<Item = Did<DefaultStr>> + '_ {
    repo_param_values(params).filter_map(|value| Did::new_owned(value).ok())
}

fn all_repos_claimed(claims: &ClaimIndex, params: &ProxyParams) -> bool {
    let mut named = repo_param_values(params).peekable();
    named.peek().is_some()
        && named.all(|value| Did::new_owned(value).is_ok_and(|repo| claims.repo(&repo).is_some()))
}

// a token can only be for one repo. a request that asks for two different ones gets none
fn sole_repo(repos: impl IntoIterator<Item = Did<DefaultStr>>) -> Option<Did<DefaultStr>> {
    let mut repos = repos.into_iter();
    let first = repos.next()?;
    repos.all(|repo| repo == first).then_some(first)
}

fn refuses_any_repo(
    state: &AppState,
    repos: impl IntoIterator<Item = Did<DefaultStr>>,
    verified: Option<&Verified>,
) -> bool {
    // no early stop, because a refusal must not stop permits from marking the repos after it
    repos.into_iter().fold(false, |refused, repo| {
        state.private.refuses(&repo, verified) | refused
    })
}

fn admits_any_repo(
    state: &AppState,
    repos: impl IntoIterator<Item = Did<DefaultStr>>,
    verified: Option<&Verified>,
) -> bool {
    repos
        .into_iter()
        .any(|repo| state.private.permits(&repo, verified))
}

async fn track_visibility(request: Request, next: Next) -> Response {
    let scope = VisibilityScope::new(Span::current());
    let mut response = scope.run(next.run(request)).await;
    response.extensions_mut().insert(scope.visibility());
    response
}

// routes that let a viewer in get no-store here because permits sets the flag
async fn no_store_served(request: Request, next: Next) -> Response {
    let (response, served) = track_served(next.run(request)).await;
    if served { no_store(response) } else { response }
}

// a member locked out by a roster change is asked again once the pull catches up, strangers
// never wait for that. a miss waits out this instance's pending bootstraps whoever asks, so the
// wait can't tell a hidden repo from a missing one
async fn wait_for_private(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if request.method() != Method::GET {
        return next.run(request).await;
    }
    let (mut parts, body) = request.into_parts();
    parts.extensions.insert(auth::Memo::default());
    let again = Request::from_parts(parts.clone(), Body::empty());
    let request = Request::from_parts(parts, body);
    let (response, updating) = track_updating(next.clone().run(request)).await;
    if updating.is_empty() {
        if response.status() != StatusCode::NOT_FOUND || !state.private.has_pending_bootstraps() {
            return response;
        }
        let Ok(_awaiting) = state.awaiting.try_enter() else {
            return response;
        };
        let _ =
            tokio::time::timeout(SPACE_BOOTSTRAP_WAIT, state.private.wait_for_bootstraps()).await;
    } else {
        let settled = updating
            .iter()
            .map(|(repo, viewer)| state.private.updated(repo, viewer));
        let _ = tokio::time::timeout(state.update_wait, futures::future::join_all(settled)).await;
    }
    let (response, updating) = track_updating(next.run(again)).await;
    match updating.is_empty() {
        true => response,
        false => {
            Visibility::Private.resolve();
            no_store(XrpcError::SpaceUpdating.into_response())
        }
    }
}

// shared caches skip requests with authorization but not ones mentioning the viewer another way.
// answers that set their own cache-control only use the viewer to pick no-store
async fn private_for_viewer(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let named = viewer::named(request.method(), request.headers(), &state).is_some();
    let mut response = next.run(request).await;
    if named && !response.headers().contains_key(CACHE_CONTROL) {
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("private"));
    }
    response
}

fn no_store(mut response: Response) -> Response {
    if !response
        .headers()
        .get(CACHE_CONTROL)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|directive| directive.trim() == "no-store")
        })
    {
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

fn configured_mirror(state: &AppState) -> Result<&MirrorProxy, XrpcError> {
    state
        .mirror
        .as_deref()
        .ok_or_else(|| XrpcError::UpstreamUnavailable("mirror.url is unset".into()))
}

fn mirror_token(
    state: &AppState,
    nsid: &Nsid<DefaultStr>,
    repo: &Did<DefaultStr>,
    rev: Option<&str>,
) -> Result<String, XrpcError> {
    let (Some(signer), Some(notices)) = (state.signer.as_deref(), &state.mirror_notices) else {
        return Err(XrpcError::UpstreamUnavailable(
            "mirror.did and private_sync.private_key are unset".into(),
        ));
    };
    let now = state.clock.now_unix_micros().raw() / 1_000_000;
    Ok(signer.repo_token(&notices.mirror, nsid, now, repo, rev))
}

async fn forward_to_mirror(
    state: &AppState,
    headers: &HeaderMap,
    socket: SocketPeer,
    params: &ProxyParams,
    nsid: &Nsid<DefaultStr>,
    private: bool,
) -> Result<ProxyResponse, XrpcError> {
    let mirror = configured_mirror(state)?;
    let mut allowed = filter_request_headers(headers, socket, &state.client_address);
    if let Some(repo) = sole_repo(repo_params(params)).filter(|_| private) {
        let token = mirror_token(state, nsid, &repo, None)?;
        allowed.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|e| XrpcError::UpstreamUnavailable(format!("mirror token: {e}")))?,
        );
    }
    let forward: Vec<(&str, &str)> = params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    mirror
        .forward_raw(nsid, &forward, allowed)
        .await
        .map_err(map_proxy_error)
}

const GET_ARCHIVE: &str = "org.tangled.temp.git.getArchive";
// the archive behind the redirect never changes. only the mirror's url can
const PINNED_REDIRECT_CACHE: &str = "public, max-age=86400";
const ARCHIVE_TOKEN_PARAM: &str = "token";

fn is_object_id(rev: &str) -> bool {
    matches!(rev.len(), 40 | 64) && rev.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Deserialize)]
struct ArchiveQuery {
    repo: Did<DefaultStr>,
    r#ref: String,
    format: Option<String>,
    prefix: String,
}

async fn redirect_archive(
    Seen(state): Seen,
    XrpcQuery(query): XrpcQuery<ArchiveQuery>,
) -> Result<Response, XrpcError> {
    let admitted = match repo::admit(&state, &query.repo) {
        Ok(admitted) if admitted.private() => admitted,
        Ok(admitted) if state.claims.repo(&query.repo).is_some() => {
            Visibility::Public.resolve();
            admitted
        }
        _ => {
            return Ok((
                StatusCode::NOT_FOUND,
                Json(ErrorBody {
                    error: "RepoNotFound",
                    message: "repository not found".into(),
                }),
            )
                .into_response());
        }
    };

    let nsid = nsid_static(GET_ARCHIVE);
    let mut location = configured_mirror(&state)?.public_host().xrpc_url(&nsid);
    {
        let mut pairs = location.query_pairs_mut();
        pairs.append_pair("repo", query.repo.as_str());
        pairs.append_pair("ref", &query.r#ref);
        if let Some(format) = query.format.as_deref() {
            pairs.append_pair("format", format);
        }
        pairs.append_pair("prefix", &query.prefix);
    }
    let cache = if admitted.private() {
        let token = mirror_token(&state, &nsid, &query.repo, Some(&query.r#ref))?;
        location
            .query_pairs_mut()
            .append_pair(ARCHIVE_TOKEN_PARAM, &token);
        "no-store"
    } else if is_object_id(&query.r#ref) {
        PINNED_REDIRECT_CACHE
    } else {
        "no-cache"
    };
    Ok((
        StatusCode::FOUND,
        [
            (LOCATION, location.to_string()),
            (CACHE_CONTROL, cache.to_owned()),
        ],
    )
        .into_response())
}

const LIST_TAGS: &str = "org.tangled.temp.git.listTags";
const MAX_TAGS_BYTES: usize = 4 * 1024 * 1024;

async fn list_tags_with_artifacts(
    state: AppState,
    headers: HeaderMap,
    socket: SocketPeer,
    params: ProxyParams,
    nsid: Nsid<DefaultStr>,
    private: bool,
) -> Result<Response, XrpcError> {
    let repo = params
        .iter()
        .find(|(k, _)| k == "repo")
        .and_then(|(_, v)| Did::<DefaultStr>::new_owned(v).ok());
    let upstream = forward_to_mirror(&state, &headers, socket, &params, &nsid, private).await?;
    let Some(repo) = repo.filter(|_| upstream.status().is_success()) else {
        return Ok(upstream_to_axum(upstream));
    };
    let mut body: serde_json::Value = read_upstream_json(upstream, MAX_TAGS_BYTES).await?;
    let mut artifacts = artifacts_by_oid(&state, repo).await;
    if let Some(tags) = body
        .get_mut("tags")
        .and_then(serde_json::Value::as_array_mut)
    {
        for tag in tags {
            let views: Vec<_> = [tag.pointer("/oid"), tag.pointer("/annotation/oid")]
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .filter_map(|oid| artifacts.remove(oid))
                .flatten()
                .collect();
            if views.is_empty() {
                continue;
            }
            if let (Some(tag), Ok(views)) = (tag.as_object_mut(), serde_json::to_value(views)) {
                tag.insert("artifacts".into(), views);
            }
        }
    }
    Ok(Json(body).into_response())
}

async fn artifacts_by_oid(
    state: &AppState,
    repo: Did<DefaultStr>,
) -> std::collections::HashMap<String, Vec<RecordView<Artifact<DefaultStr>>>> {
    let kind = <ArtifactRecord as XrpcResp>::NSID;
    let key = EdgeKey::new(nsid_static(kind), SubjectRef::Did(repo));
    let limit = PageLimit::new(PageLimit::MAX).expect("the maximum is a valid limit");
    let page = state
        .edges
        .list(&key, PageCursor::Start, limit, SortDir::Desc);
    hydrate_record_stream::<Artifact<DefaultStr>>(
        state,
        nsid_static(kind),
        page.items,
        HitProvenance::Indexed,
    )
    .filter_map(|view| async move { view.ok() })
    .fold(
        std::collections::HashMap::<String, Vec<RecordView<Artifact<DefaultStr>>>>::new(),
        |mut by_oid, view: RecordView<Artifact<DefaultStr>>| async move {
            if let ArtifactSubject::Oid(subject) = &view.value.subject {
                by_oid
                    .entry(AsRef::<str>::as_ref(&subject.oid).to_owned())
                    .or_default()
                    .push(view);
            }
            by_oid
        },
    )
    .await
}

async fn read_upstream_json(
    response: ProxyResponse,
    limit: usize,
) -> Result<serde_json::Value, XrpcError> {
    let mut body = response.into_body_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| XrpcError::UpstreamUnavailable(format!("mirror: {e}")))?;
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(XrpcError::UpstreamUnavailable(format!(
                "mirror response is over {limit} bytes"
            )));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| XrpcError::UpstreamUnavailable(format!("mirror: {e}")))
}

const UNMARK_LIAR_ACCOUNT: &str = "org.tangled.foster.unmarkLiarAccount";

// hydrant checks the service auth: bobbin resolves dids through hydrant, which
// serves liar accounts keyless docs
async fn unmark_liar_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let hydrant = state
        .hydrant
        .as_ref()
        .ok_or_else(|| XrpcError::UpstreamUnavailable("hydrant is unset".into()))?;
    let url = hydrant
        .xrpc_url(&nsid_static(UNMARK_LIAR_ACCOUNT))
        .map_err(|e| XrpcError::UpstreamUnavailable(format!("hydrant: {e}")))?;
    let mut request = reqwest::Client::new().post(url).body(body);
    for name in [AUTHORIZATION, CONTENT_TYPE] {
        if let Some(value) = headers.get(&name) {
            request = request.header(name, value);
        }
    }

    let upstream = request
        .send()
        .await
        .map_err(|e| XrpcError::UpstreamUnavailable(format!("hydrant: {e}")))?;

    let status = upstream.status();
    let content_type = upstream.headers().get(CONTENT_TYPE).cloned();
    let mut response = Response::builder()
        .status(status)
        .body(Body::from_stream(upstream.bytes_stream()))
        .expect("response body construction must succeed");
    if let Some(value) = content_type {
        response.headers_mut().insert(CONTENT_TYPE, value);
    }
    Ok(response)
}

const PRIVATE_WRITE_NSIDS: &[&str] = &[
    "sh.tangled.git.mergeCommit",
    "org.tangled.temp.git.mergeCommit",
    "org.tangled.temp.git.deleteBranch",
];

fn written_repos(body: &[u8]) -> Vec<Did<DefaultStr>> {
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Vec::new();
    };
    [
        &body["repo"],
        &body["target"]["repo"],
        &body["source"]["repo"],
    ]
    .into_iter()
    .filter_map(|repo| Did::new_owned(repo.as_str()?).ok())
    .collect()
}

// the push token only says who asks. the mirror needs bobbin's word that they may see the repo
async fn vouch_for_write(
    state: &AppState,
    headers: &HeaderMap,
    body: &[u8],
    nsid: &Nsid<DefaultStr>,
) -> Result<Option<String>, XrpcError> {
    if !PRIVATE_WRITE_NSIDS.contains(&nsid.as_str()) {
        return Ok(None);
    }
    let repos = written_repos(body);
    // checked for an unknown repo too, otherwise the time it takes gives a private repo away
    let pusher = auth::pusher(state, headers, &repos).await;
    let (refused, updating) = track_updating(async {
        refuses_any_repo(state, repos.clone(), pusher.as_ref())
            || !admits_any_repo(state, repos.clone(), pusher.as_ref())
    })
    .await;
    // writes don't wait out a roster change the way reads do, they get SpaceUpdating right away
    if !updating.is_empty() {
        Visibility::Private.resolve();
        return Err(XrpcError::SpaceUpdating);
    }
    if refused {
        return Ok(None);
    }
    sole_repo(repos)
        .map(|repo| mirror_token(state, nsid, &repo, None))
        .transpose()
}

async fn proxy_mirror_write_handler(
    state: AppState,
    headers: HeaderMap,
    body: Bytes,
    nsid: Nsid<DefaultStr>,
) -> Result<Response, XrpcError> {
    let mirror = configured_mirror(&state)?;
    let token = headers
        .get(AUTHORIZATION)
        .ok_or_else(|| XrpcError::AuthRequired("the mirror needs a service-auth token".into()))?;

    let url = format!("{}xrpc/{nsid}", mirror.host().url().as_str(),);
    let url = match vouch_for_write(&state, &headers, &body, &nsid).await? {
        Some(vouched) => format!("{url}?{ARCHIVE_TOKEN_PARAM}={vouched}"),
        None => url,
    };
    let request = reqwest::Client::new()
        .post(url)
        .header(AUTHORIZATION, token)
        .header(
            CONTENT_TYPE,
            headers
                .get(CONTENT_TYPE)
                .cloned()
                .unwrap_or(axum::http::HeaderValue::from_static("application/json")),
        )
        .body(body);

    let upstream = request
        .send()
        .await
        .map_err(|e| XrpcError::UpstreamUnavailable(format!("mirror: {e}")))?;

    let status = upstream.status();
    let upstream_headers = upstream.headers().clone();
    let mut response = Response::builder()
        .status(status)
        .body(Body::from_stream(upstream.bytes_stream()))
        .expect("response body construction must succeed");
    let response_headers = response.headers_mut();
    PASSTHROUGH_HEADERS.iter().for_each(|name| {
        if let Some(value) = upstream_headers.get(*name) {
            response_headers.insert((*name).clone(), value.clone());
        }
    });
    Ok(response)
}
