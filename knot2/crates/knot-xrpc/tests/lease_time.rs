mod common;

use std::time::Duration;

use axum::Router;
use axum::body::Body;
use http::StatusCode;
use knot_index::{Index, IndexConfig, LeaseTtl, Resolved};
use knot_types::{AccountDid, RepoDid, UnixSeconds, Visibility};

use common::{
    Answer, NO_DATE, World, answer_from, bearer_headers_at, bobbin, get_answer, git_router, kelp,
    knot_service_did, nsid, owner, request, service_jwt_at, squid, world_declaring,
};

const DESCRIBE: &str = "com.atproto.repo.describeRepo";
const FETCH: &str = "org.tangled.git.uploadPack";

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

    async fn syncer_reads(&self, did: &RepoDid) -> (Answer, Answer) {
        (
            self.describe(did, &bobbin()).await,
            self.fetch_refs(did, &bobbin()).await,
        )
    }

    async fn assert_covered(&self, when: &str) {
        let (describe, fetch) = self.syncer_reads(&self.hidden).await;
        assert_eq!(
            describe.0,
            StatusCode::OK,
            "describeRepo {when}: {}",
            describe.2
        );
        assert_eq!(fetch.0, StatusCode::OK, "git fetch {when}");
    }

    async fn assert_reads_as_missing(&self, when: &str) {
        let private = self.syncer_reads(&self.hidden).await;
        let missing = self.syncer_reads(&self.ghost).await;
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

    fn add_collaborator(&self, actor: &AccountDid) {
        self.world
            .add_collaborator(&self.hidden, actor, &owner(), UnixSeconds::new(1_000));
    }

    fn advance(&self, by: Duration) {
        self.world.advance(by);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_syncer_loses_a_private_repo_when_the_lease_ttl_elapses_and_gets_it_back_when_a_member_reads()
 {
    let stand = stand();
    stand
        .assert_reads_as_missing("before any member read")
        .await;

    stand.member_reads(&owner()).await;
    stand.assert_covered("right after the owner read").await;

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

    stand.member_reads(&owner()).await;
    stand.assert_covered("after a member read again").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapse_does_not_touch_what_the_syncer_may_read_on_a_public_repo() {
    let stand = stand();
    let open = stand.world.fixture_repo("open", Visibility::Public);
    stand.member_reads(&owner()).await;
    stand.advance(TTL * 2);

    stand
        .assert_reads_as_missing("long after the lease ran out")
        .await;
    let (describe, fetch) = stand.syncer_reads(&open).await;
    assert_eq!(describe.0, StatusCode::OK);
    assert_eq!(fetch.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_member_stops_covering_a_syncer_at_once() {
    let stand = stand();
    stand.add_collaborator(&squid());
    stand.member_reads(&squid()).await;
    stand
        .assert_covered("while the collaborator holds the only lease")
        .await;

    stand.world.ban(&squid(), UnixSeconds::new(2_000));
    stand.assert_reads_as_missing("right after the ban").await;

    let blocked = stand.describe(&stand.hidden, &squid()).await;
    assert_eq!(
        blocked.0,
        StatusCode::BAD_REQUEST,
        "the blocked member is a stranger now"
    );
    assert_eq!(blocked, stand.describe(&stand.ghost, &squid()).await);
    stand
        .assert_reads_as_missing("after the blocked member tried to read")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_collaborator_stops_covering_a_syncer_at_once() {
    let stand = stand();
    stand.add_collaborator(&squid());
    stand.member_reads(&squid()).await;
    stand
        .assert_covered("while the collaborator holds the only lease")
        .await;

    stand
        .world
        .remove_collaborator(&stand.hidden, &squid(), UnixSeconds::new(2_000));
    stand
        .assert_reads_as_missing("right after the removal")
        .await;

    let removed = stand.describe(&stand.hidden, &squid()).await;
    assert_eq!(
        removed.0,
        StatusCode::BAD_REQUEST,
        "the removed collaborator is a stranger now"
    );
    assert_eq!(removed, stand.describe(&stand.ghost, &squid()).await);
    stand
        .assert_reads_as_missing("after the removed collaborator tried to read")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_syncer_stays_covered_until_the_last_member_lease_runs_out() {
    let stand = stand();
    stand.add_collaborator(&squid());
    stand.member_reads(&owner()).await;
    stand.advance(DAY);
    stand.member_reads(&squid()).await;

    stand.advance(TTL - DAY - Duration::from_secs(1));
    stand
        .assert_covered("one second before the owner's lease runs out")
        .await;

    stand.advance(Duration::from_secs(1));
    stand
        .assert_covered("the owner's lease ran out but the collaborator's is live")
        .await;

    stand.advance(DAY - Duration::from_secs(1));
    stand
        .assert_covered("one second before the collaborator's lease runs out")
        .await;

    stand.advance(Duration::from_secs(1));
    stand.assert_reads_as_missing("both leases ran out").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_member_leaves_the_other_members_lease_covering() {
    let stand = stand();
    stand.add_collaborator(&squid());
    stand.add_collaborator(&kelp());
    stand.member_reads(&squid()).await;
    stand.member_reads(&kelp()).await;

    stand.world.ban(&squid(), UnixSeconds::new(2_000));
    stand.assert_covered("kelp still holds a live lease").await;

    stand.world.ban(&kelp(), UnixSeconds::new(2_001));
    stand
        .assert_reads_as_missing("both leaseholders are blocked")
        .await;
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

fn covers(index: &Index, repo: &RepoDid, at: UnixSeconds) -> Resolved<bool> {
    index.lease_covers(repo, at)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_under_a_shorter_ttl_never_shortens_a_stored_lease() {
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let started = world.state.now();
    let stored_until = started.saturating_add_secs(TTL.as_secs() as i64);
    world.state.index.renew_lease(&owner(), started);
    persist(&world, &world.state.index, started);

    let shorter = restarted(&world, LeaseTtl::from_days(1), started);
    let renewed_at = started.saturating_add_secs(2 * 3_600);
    shorter.renew_lease(&owner(), renewed_at);

    let just_before = UnixSeconds::new(stored_until.get() - 1);
    assert_eq!(
        covers(&shorter, &hidden, just_before),
        Resolved::Ready(true)
    );
    assert_eq!(
        covers(&shorter, &hidden, stored_until),
        Resolved::Ready(false)
    );

    let fresh = restarted(&world, LeaseTtl::from_days(1), stored_until);
    fresh.renew_lease(&owner(), stored_until);
    let a_day_later = stored_until.saturating_add_secs(86_400);
    assert_eq!(
        covers(&fresh, &hidden, a_day_later),
        Resolved::Ready(false),
        "the shorter ttl is real, a lease made under it lasts one day"
    );
    assert_eq!(
        covers(&fresh, &hidden, UnixSeconds::new(a_day_later.get() - 1)),
        Resolved::Ready(true)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_under_a_longer_ttl_keeps_the_stored_expiry_until_the_next_renewal() {
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    let started = world.state.now();
    let shorter = restarted(&world, LeaseTtl::from_days(1), started);
    shorter.renew_lease(&owner(), started);
    persist(&world, &shorter, started);

    let longer = restarted(&world, LeaseTtl::from_days(3), started);
    let stored_until = started.saturating_add_secs(86_400);
    assert_eq!(
        covers(&longer, &hidden, stored_until),
        Resolved::Ready(false)
    );

    let renewed_at = started.saturating_add_secs(2 * 3_600);
    longer.renew_lease(&owner(), renewed_at);
    let lengthened = renewed_at.saturating_add_secs(TTL.as_secs() as i64);
    assert_eq!(
        covers(&longer, &hidden, UnixSeconds::new(lengthened.get() - 1)),
        Resolved::Ready(true)
    );
    assert_eq!(covers(&longer, &hidden, lengthened), Resolved::Ready(false));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lease_stored_before_the_collaborator_was_removed_does_not_cover_after_a_restart() {
    let world = World::new();
    let hidden = world.fixture_repo("hidden", Visibility::Private);
    world.add_collaborator(&hidden, &squid(), &owner(), UnixSeconds::new(1_000));
    let started = world.state.now();
    world.state.index.renew_lease(&squid(), started);
    persist(&world, &world.state.index, started);
    assert_eq!(
        covers(&world.state.index, &hidden, started),
        Resolved::Ready(true)
    );

    world.remove_collaborator(&hidden, &squid(), UnixSeconds::new(2_000));
    let after_restart = restarted(&world, LeaseTtl::DEFAULT, started);

    assert_eq!(
        covers(&after_restart, &hidden, started),
        Resolved::Ready(false)
    );
}
