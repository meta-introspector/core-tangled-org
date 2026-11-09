mod common;

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use http::StatusCode;
use knot_index::{Index, IndexConfig, LeaseTtl};
use knot_types::{AccountDid, RepoDid, ServiceDid, UnixSeconds, Visibility};

use common::{
    Answer, NO_DATE, World, answer_from, bearer_headers_at, bobbin, get_answer, git_router,
    knot_service_did, nsid, owner, request, service_jwt_at, squid, world_declaring,
};

const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const FETCH: &str = "org.tangled.git.uploadPack";
const REFRESH: &str = "org.tangled.space.refreshLease";

const TTL: Duration = LeaseTtl::DEFAULT.get();
const DAY: Duration = Duration::from_secs(86_400);

struct Stand {
    world: World,
    git: Router,
    hidden: RepoDid,
    ghost: RepoDid,
}

fn stand() -> Stand {
    let world = world_declaring(&[DESCRIBE, FETCH]);
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    world.list_default_indexers(&hidden);
    let git = git_router(&world);
    Stand {
        world,
        git,
        hidden,
        ghost: RepoDid::new("did:plc:absentfixture").unwrap(),
    }
}

impl Stand {
    async fn describe(&self, did: &RepoDid, actor: &AccountDid) -> Answer {
        let now = self.world.state.now();
        let headers = bearer_headers_at(&nsid(DESCRIBE), actor, &knot_service_did(), now);
        let path = format!("/xrpc/{DESCRIBE}?repo={did}");
        get_answer(&self.world, &path, headers, did, NO_DATE).await
    }

    async fn fetch_refs(&self, did: &RepoDid, actor: &AccountDid) -> Answer {
        let now = self.world.state.now();
        let token = service_jwt_at(&nsid(FETCH), actor, &knot_service_did(), now);
        let request = request(
            "GET",
            &format!("/{did}/info/refs?service=git-upload-pack"),
            Some(&format!("Bearer {token}")),
            None,
            Body::empty(),
        );
        answer_from(&self.git, request, &[(did.as_str(), "<repo>")], NO_DATE).await
    }

    async fn indexer_reads(&self, did: &RepoDid) -> (Answer, Answer) {
        (
            self.describe(did, &bobbin()).await,
            self.fetch_refs(did, &bobbin()).await,
        )
    }

    async fn assert_covered(&self, when: &str) {
        let (describe, fetch) = self.indexer_reads(&self.hidden).await;
        assert_eq!(
            describe.0,
            StatusCode::OK,
            "describeRepo {when}: {}",
            describe.2
        );
        assert_eq!(fetch.0, StatusCode::OK, "git fetch {when}");
    }

    async fn assert_reads_as_missing(&self, when: &str) {
        let private = self.indexer_reads(&self.hidden).await;
        let missing = self.indexer_reads(&self.ghost).await;
        assert_eq!(
            missing.0.0,
            StatusCode::BAD_REQUEST,
            "describeRepo of a missing repo"
        );
        assert_eq!(
            missing.1.0,
            StatusCode::NOT_FOUND,
            "git fetch of a missing repo"
        );
        assert_eq!(
            private.0, missing.0,
            "describeRepo {when} vs a missing repo"
        );
        assert_eq!(private.1, missing.1, "git fetch {when} vs a missing repo");
    }

    async fn member_reads(&self, actor: &AccountDid) {
        let (status, _, body) = self.describe(&self.hidden, actor).await;
        assert_eq!(status, StatusCode::OK, "{actor}'s read: {body}");
    }

    async fn refresh(&self, actor: &AccountDid) -> StatusCode {
        let now = self.world.state.now();
        let token = service_jwt_at(&nsid(REFRESH), actor, &knot_service_did(), now);
        let body = serde_json::to_vec(&serde_json::json!({ "repo": self.hidden })).unwrap();
        let request = request(
            "POST",
            &format!("/xrpc/{REFRESH}"),
            Some(&format!("Bearer {token}")),
            Some("application/json"),
            body,
        );
        answer_from(&self.world.router, request, &[], NO_DATE)
            .await
            .0
    }

    async fn refreshes(&self, actor: &AccountDid) {
        assert_eq!(
            self.refresh(actor).await,
            StatusCode::OK,
            "{actor}'s refresh"
        );
    }

    fn add_collaborator(&self, actor: &AccountDid) {
        self.world
            .add_collaborator(&self.hidden, actor, &owner(), UnixSeconds::new(1_000));
    }

    fn advance(&self, by: Duration) {
        self.world.advance(by);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_indexer_loses_a_private_repo_when_the_lease_ttl_elapses_and_gets_it_back_on_a_refresh()
{
    let stand = stand();
    stand.assert_reads_as_missing("before any refresh").await;

    stand.member_reads(&owner()).await;
    stand
        .assert_reads_as_missing("a member's read refreshes nothing")
        .await;

    stand.refreshes(&owner()).await;
    stand
        .assert_covered("right after the owner refreshed")
        .await;

    stand.advance(TTL - Duration::from_secs(1));
    stand
        .assert_covered("one second before the lease runs out")
        .await;

    stand.advance(Duration::from_secs(1));
    stand
        .assert_reads_as_missing("the second the lease runs out")
        .await;

    stand.advance(DAY);
    stand
        .assert_reads_as_missing("a day after the lease ran out")
        .await;

    stand.refreshes(&owner()).await;
    stand.assert_covered("after a refresh again").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_does_not_touch_what_the_indexer_may_read_on_a_public_repo() {
    let stand = stand();
    let open = stand.world.fixture_repo("open", Visibility::Public);
    stand.refreshes(&owner()).await;
    stand.advance(TTL * 2);

    stand
        .assert_reads_as_missing("long after the lease ran out")
        .await;
    let (describe, fetch) = stand.indexer_reads(&open).await;
    assert_eq!(describe.0, StatusCode::OK);
    assert_eq!(fetch.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_collaborator_cant_refresh_and_their_last_refresh_runs_out() {
    let stand = stand();
    stand.add_collaborator(&squid());
    stand.refreshes(&squid()).await;
    stand
        .assert_covered("after the collaborator refreshed")
        .await;

    stand
        .world
        .remove_collaborator(&stand.hidden, &squid(), UnixSeconds::new(2_000));
    assert_eq!(stand.refresh(&squid()).await, StatusCode::NOT_FOUND);
    stand
        .assert_covered("the lease is the indexer's and outlives who refreshed it")
        .await;

    stand.advance(TTL);
    stand.assert_reads_as_missing("the lease ran out").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_collaborator_cant_refresh() {
    let stand = stand();
    stand.add_collaborator(&squid());
    stand.world.ban(&squid(), UnixSeconds::new(2_000));

    assert_eq!(stand.refresh(&squid()).await, StatusCode::NOT_FOUND);
    stand.assert_reads_as_missing("nobody refreshed").await;
}

fn persist(world: &World, index: &Index, at: UnixSeconds) {
    knot_xrpc::persist_leases(index, &world.state.repos, &world.state.knot_did, at);
}

fn restarted(world: &World, ttl: LeaseTtl, at: UnixSeconds) -> Index {
    let config = IndexConfig {
        lease_ttl: ttl,
        ..IndexConfig::default()
    };
    let index = Index::with_config(&world.state.meta_path, world.layout.clone(), config);
    index.rebuild().unwrap();
    index.warm_collaborators();
    knot_xrpc::load_leases(&index, &world.state.repos, &world.state.knot_did, at);
    index
}

fn covers(index: &Index, repo: &RepoDid, at: UnixSeconds) -> bool {
    index
        .lease_expiry(repo, &ServiceDid::from(bobbin()), at)
        .is_some()
}

fn refresh(index: &Index, repo: &RepoDid, at: UnixSeconds) {
    index.refresh_lease(repo, &ServiceDid::from(bobbin()), at);
}

fn hidden_repo(world: &World) -> RepoDid {
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    world.list_default_indexers(&hidden);
    hidden
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_under_a_shorter_ttl_never_shortens_a_stored_lease() {
    let world = world_declaring(&[DESCRIBE]);
    let hidden = hidden_repo(&world);
    let started = world.state.now();
    let stored_until = started.saturating_add_secs(TTL.as_secs() as i64);
    refresh(&world.state.index, &hidden, started);
    persist(&world, &world.state.index, started);

    let shorter = restarted(&world, LeaseTtl::from_days(1), started);
    let renewed_at = started.saturating_add_secs(2 * 3_600);
    refresh(&shorter, &hidden, renewed_at);

    let just_before = UnixSeconds::new(stored_until.get() - 1);
    assert!(covers(&shorter, &hidden, just_before));
    assert!(!covers(&shorter, &hidden, stored_until));

    let fresh = restarted(&world, LeaseTtl::from_days(1), stored_until);
    refresh(&fresh, &hidden, stored_until);
    let a_day_later = stored_until.saturating_add_secs(86_400);
    assert!(
        !covers(&fresh, &hidden, a_day_later),
        "the shorter ttl is real, a lease made under it lasts one day"
    );
    assert!(covers(
        &fresh,
        &hidden,
        UnixSeconds::new(a_day_later.get() - 1)
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_under_a_longer_ttl_keeps_the_stored_expiry_until_the_next_renewal() {
    let world = world_declaring(&[DESCRIBE]);
    let hidden = hidden_repo(&world);
    let started = world.state.now();
    let shorter = restarted(&world, LeaseTtl::from_days(1), started);
    refresh(&shorter, &hidden, started);
    persist(&world, &shorter, started);

    let longer = restarted(&world, LeaseTtl::from_days(3), started);
    let stored_until = started.saturating_add_secs(86_400);
    assert!(!covers(&longer, &hidden, stored_until));

    let renewed_at = started.saturating_add_secs(2 * 3_600);
    refresh(&longer, &hidden, renewed_at);
    let lengthened = renewed_at.saturating_add_secs(TTL.as_secs() as i64);
    assert!(covers(
        &longer,
        &hidden,
        UnixSeconds::new(lengthened.get() - 1)
    ));
    assert!(!covers(&longer, &hidden, lengthened));
}
