use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;

use knot_cobs::Offer;
use knot_types::{AccountDid, RepoDid, UnixSeconds};

use crate::after;
use crate::intern::{AccountKey, RepoKey};
use crate::projections::Provenance;
use crate::{Index, Resolved};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcceptanceTtl(Duration);

impl AcceptanceTtl {
    pub const fn from_secs(secs: u64) -> Self {
        Self(Duration::from_secs(secs))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcceptanceGrace(Duration);

impl AcceptanceGrace {
    pub const fn from_secs(secs: u64) -> Self {
        Self(Duration::from_secs(secs))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Freshness {
    ttl: AcceptanceTtl,
    grace: AcceptanceGrace,
}

impl Freshness {
    pub const DEFAULT: Self = Self::new(
        AcceptanceTtl::from_secs(60),
        AcceptanceGrace::from_secs(21_600),
    );

    pub const fn new(ttl: AcceptanceTtl, grace: AcceptanceGrace) -> Self {
        Self { ttl, grace }
    }

    const fn leased(self, read_at: UnixSeconds, now: UnixSeconds) -> Lease {
        Lease {
            read_at,
            expires_at: after(now, self.ttl.0),
        }
    }

    const fn graces(self, read_at: UnixSeconds, now: UnixSeconds) -> bool {
        after(read_at, self.grace.0).get() > now.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Lease {
    read_at: UnixSeconds,
    expires_at: UnixSeconds,
}

impl Lease {
    const fn is_live(self, now: UnixSeconds) -> bool {
        self.expires_at.get() > now.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Offered {
    at: UnixSeconds,
    verified_at: Option<UnixSeconds>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Consent {
    Unconditional,
    Conditional(Offered),
}

impl Consent {
    pub(crate) const fn of(
        offer: Offer,
        created_at: UnixSeconds,
        verified_at: Option<UnixSeconds>,
    ) -> Self {
        match offer {
            Offer::Granted => Self::Unconditional,
            Offer::Invited => Self::Conditional(Offered {
                at: created_at,
                verified_at,
            }),
        }
    }

    pub(crate) const fn is_conditional(self) -> bool {
        matches!(self, Self::Conditional(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acceptance<'a> {
    OfMembership,
    OfCollaboration(&'a RepoDid),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    Present,
    Absent,
    Unreachable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read {
    reading: Reading,
    at: UnixSeconds,
}

impl Read {
    pub const fn taken(reading: Reading, at: UnixSeconds) -> Self {
        Self { reading, at }
    }
}

pub trait Acceptances: Sync {
    fn read<'a>(
        &'a self,
        scope: Acceptance<'a>,
        subject: &'a AccountDid,
    ) -> Pin<Box<dyn Future<Output = Read> + Send + 'a>>;
}

pub struct Answer<'a, S> {
    scope: S,
    subject: &'a AccountDid,
    granted: bool,
}

pub type MemberConsent<'a> = Answer<'a, ()>;
pub type CollaborationConsent<'a> = Answer<'a, &'a RepoDid>;

impl<'a, S> Answer<'a, S> {
    pub const fn subject(&self) -> &'a AccountDid {
        self.subject
    }

    pub const fn granted(&self) -> bool {
        self.granted
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub const fn assumed(scope: S, subject: &'a AccountDid, granted: bool) -> Self {
        Self {
            scope,
            subject,
            granted,
        }
    }
}

impl<'a> MemberConsent<'a> {
    pub const fn unread(subject: &'a AccountDid) -> Self {
        Self {
            scope: (),
            subject,
            granted: false,
        }
    }
}

impl<'a> CollaborationConsent<'a> {
    pub const fn repo(&self) -> &'a RepoDid {
        self.scope
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Scope {
    Membership,
    Collaboration(RepoKey),
}

type Seat = (Scope, AccountKey);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    Present,
    Absent,
}

#[derive(Debug, Clone, Copy)]
struct Held {
    offered_at: UnixSeconds,
    seen: Seen,
    lease: Lease,
}

impl Held {
    const fn grants(self) -> bool {
        matches!(self.seen, Seen::Present)
    }

    const fn supersedes(self, seated: Self) -> bool {
        let (mine, theirs) = (self.lease.read_at.get(), seated.lease.read_at.get());
        mine > theirs || (mine == theirs && !self.grants())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Consented {
    Granted,
    Refused,
    Stale,
}

pub(crate) struct ConsentProjection {
    readings: scc::HashMap<Seat, Held>,
    turns: scc::HashMap<Seat, Arc<Mutex<()>>>,
}

impl ConsentProjection {
    pub(crate) fn new() -> Self {
        Self {
            readings: scc::HashMap::new(),
            turns: scc::HashMap::new(),
        }
    }

    pub(crate) fn forget_repo(&self, repo: RepoKey) {
        self.drop_where(|(scope, _)| *scope == Scope::Collaboration(repo));
    }

    pub(crate) fn retain_scope(&self, scope: Scope, live: impl Fn(AccountKey) -> bool) {
        self.drop_where(|(seated, account)| *seated == scope && !live(*account));
    }

    fn drop_where(&self, gone: impl Fn(&Seat) -> bool) {
        self.readings.retain_sync(|seat, _| !gone(seat));
        self.turns.retain_sync(|seat, _| !gone(seat));
    }

    fn turn(&self, seat: Seat) -> Arc<Mutex<()>> {
        self.turns
            .entry_sync(seat)
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .get()
            .clone()
    }

    fn read(&self, seat: Seat, offered_at: UnixSeconds) -> Option<Held> {
        self.readings
            .read_sync(&seat, |_, held| *held)
            .filter(|held| held.offered_at == offered_at)
    }

    fn write(&self, seat: Seat, held: Held) -> bool {
        let mut occupied = self.readings.entry_sync(seat).or_insert(held);
        let seated = occupied.get_mut();
        if seated.offered_at != held.offered_at || held.supersedes(*seated) {
            *seated = held;
        }
        seated.grants()
    }
}

pub struct Consents<'a>(pub(crate) &'a Index);

impl Consents<'_> {
    pub async fn of_membership<'s, R: Acceptances>(
        &self,
        pds: &R,
        subject: &'s AccountDid,
        now: UnixSeconds,
    ) -> MemberConsent<'s> {
        Answer {
            scope: (),
            subject,
            granted: self
                .resolve(pds, Acceptance::OfMembership, subject, now)
                .await,
        }
    }

    pub async fn of_collaboration<'s, R: Acceptances>(
        &self,
        pds: &R,
        repo: &'s RepoDid,
        subject: &'s AccountDid,
        now: UnixSeconds,
    ) -> CollaborationConsent<'s> {
        Answer {
            scope: repo,
            subject,
            granted: self
                .resolve(pds, Acceptance::OfCollaboration(repo), subject, now)
                .await,
        }
    }

    async fn resolve<R: Acceptances>(
        &self,
        pds: &R,
        scope: Acceptance<'_>,
        subject: &AccountDid,
        now: UnixSeconds,
    ) -> bool {
        let Resolved::Ready(Some(consent)) = self.offered(scope, subject) else {
            return false;
        };
        let decided = |consents: &Self| match consents.check(scope, subject, consent, now) {
            Consented::Granted => Some(true),
            Consented::Refused => Some(false),
            Consented::Stale => None,
        };
        if let Some(answer) = decided(self) {
            return answer;
        }
        let turn = self.0.consents.turn(self.seat(scope, subject));
        let _first = turn.lock().await;
        match decided(self) {
            Some(answer) => answer,
            None => {
                let read = pds.read(scope, subject).await;
                self.settle(scope, subject, consent, read)
            }
        }
    }

    fn offered(&self, scope: Acceptance<'_>, subject: &AccountDid) -> Resolved<Option<Consent>> {
        let (index, read) = (self.0, Provenance::consent);
        match scope {
            Acceptance::OfMembership => index.members.slot(&index.interner, subject, read),
            Acceptance::OfCollaboration(repo) => {
                index
                    .collaborators
                    .slot(&index.interner, repo, subject, read)
            }
        }
    }

    fn check(
        &self,
        scope: Acceptance<'_>,
        subject: &AccountDid,
        consent: Consent,
        now: UnixSeconds,
    ) -> Consented {
        let Consent::Conditional(offered) = consent else {
            return Consented::Granted;
        };
        match self.recall(scope, subject, offered) {
            Some(held) if held.lease.is_live(now) => match held.grants() {
                true => Consented::Granted,
                false => Consented::Refused,
            },
            _ => Consented::Stale,
        }
    }

    fn settle(
        &self,
        scope: Acceptance<'_>,
        subject: &AccountDid,
        consent: Consent,
        read: Read,
    ) -> bool {
        let Consent::Conditional(offered) = consent else {
            return true;
        };
        let freshness = self.0.freshness;
        let seen_at = |seen, read_at| Held {
            offered_at: offered.at,
            seen,
            lease: freshness.leased(read_at, read.at),
        };
        let held = match (read.reading, self.recall(scope, subject, offered)) {
            (Reading::Present, _) => seen_at(Seen::Present, read.at),
            (Reading::Absent, _) => seen_at(Seen::Absent, read.at),
            (Reading::Unreachable, Some(held)) => match held.seen {
                Seen::Present if freshness.graces(held.lease.read_at, read.at) => {
                    seen_at(Seen::Present, held.lease.read_at)
                }
                Seen::Present | Seen::Absent => seen_at(Seen::Absent, held.lease.read_at),
            },
            (Reading::Unreachable, None) => seen_at(Seen::Absent, read.at),
        };
        self.0.consents.write(self.seat(scope, subject), held)
    }

    fn recall(
        &self,
        scope: Acceptance<'_>,
        subject: &AccountDid,
        offered: Offered,
    ) -> Option<Held> {
        let cached = self.0.consents.read(self.seat(scope, subject), offered.at);
        let vouched = offered.verified_at.map(|verified_at| Held {
            offered_at: offered.at,
            seen: Seen::Present,
            lease: self.0.freshness.leased(verified_at, verified_at),
        });
        match (vouched, cached) {
            (Some(vouched), Some(cached)) if vouched.supersedes(cached) => Some(vouched),
            (Some(vouched), None) => Some(vouched),
            (_, cached) => cached,
        }
    }

    fn seat(&self, scope: Acceptance<'_>, subject: &AccountDid) -> Seat {
        let scope = match scope {
            Acceptance::OfMembership => Scope::Membership,
            Acceptance::OfCollaboration(repo) => {
                Scope::Collaboration(self.0.interner.intern_repo(repo))
            }
        };
        (scope, self.0.interner.intern_account(subject))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use knot_git::Layout;
    use tempfile::TempDir;

    const GRACE: i64 = 21_600;
    const MEMBERSHIP: Acceptance<'static> = Acceptance::OfMembership;

    fn at(seconds: i64) -> UnixSeconds {
        UnixSeconds::new(seconds)
    }

    fn nel() -> AccountDid {
        AccountDid::new("did:plc:nel").unwrap()
    }

    fn knot() -> (TempDir, Index) {
        let dir = tempfile::tempdir().unwrap();
        let index = Index::new(
            dir.path().join("meta"),
            Layout::new(dir.path().join("repos")),
        );
        (dir, index)
    }

    fn accepted(offered_at: i64, verified_at: i64) -> Consent {
        Consent::of(Offer::Invited, at(offered_at), Some(at(verified_at)))
    }

    fn invited(offered_at: i64) -> Consent {
        Consent::of(Offer::Invited, at(offered_at), None)
    }

    fn checks(index: &Index, who: &AccountDid, consent: Consent, now: i64) -> Consented {
        index.consents().check(MEMBERSHIP, who, consent, at(now))
    }

    fn settles(index: &Index, consent: Consent, reading: Reading, when: i64) -> bool {
        index
            .consents()
            .settle(MEMBERSHIP, &nel(), consent, Read::taken(reading, at(when)))
    }

    #[test]
    fn grandfathered_entry_skips_lease_and_grants_past_grace() {
        let (_dir, index) = knot();
        let granted = Consent::of(Offer::Granted, at(1), None);
        assert_eq!(
            checks(&index, &nel(), granted, GRACE * 4),
            Consented::Granted,
            "Consent::Unconditional skips the lease, so GRACE * 4 later it still grants"
        );
        assert!(
            settles(&index, granted, Reading::Absent, GRACE * 4),
            "settle seats no reading for a grant, so an Absent read leaves it alone"
        );
    }

    #[test]
    fn a_verified_acceptance_serves_its_ttl_and_then_follows_the_record() {
        let (_dir, index) = knot();
        let consent = accepted(10, 100);
        assert_eq!(checks(&index, &nel(), consent, 120), Consented::Granted);
        assert_eq!(checks(&index, &nel(), consent, 200), Consented::Stale);

        assert!(!settles(&index, consent, Reading::Absent, 200));
        assert_eq!(
            checks(&index, &nel(), consent, 250),
            Consented::Refused,
            "an Absent read is leased too, so no push inside the ttl re-reads it"
        );
        assert_eq!(checks(&index, &nel(), consent, 300), Consented::Stale);
        assert!(settles(&index, consent, Reading::Present, 300));
    }

    #[test]
    fn outage_serves_last_reading_it_took_and_a_refusal_stands() {
        let (_dir, index) = knot();
        let consent = accepted(10, 100);
        assert!(settles(&index, consent, Reading::Unreachable, 200));
        assert_eq!(
            checks(&index, &nel(), consent, 250),
            Consented::Granted,
            "the grace renews a Present read, so a push during the outage still passes"
        );

        assert!(
            !settles(&index, consent, Reading::Unreachable, 100 + GRACE),
            "the grace runs from read_at 100, so the attempt at 200 can't extend it"
        );
        assert_eq!(
            checks(&index, &nel(), consent, 100 + GRACE + 1),
            Consented::Refused
        );

        settles(&index, consent, Reading::Absent, GRACE + 200);
        assert!(
            !settles(&index, consent, Reading::Unreachable, GRACE + 300),
            "an outage can't undo a deletion the knot already read"
        );
    }

    #[test]
    fn an_outage_refuses_an_unread_invitation_and_a_later_acceptance_still_grants() {
        let (_dir, index) = knot();
        let consent = invited(10);
        assert_eq!(
            checks(&index, &nel(), consent, 11),
            Consented::Stale,
            "no reading means Stale, however fresh the invitation is"
        );
        assert!(
            !settles(&index, consent, Reading::Unreachable, 11),
            "no prior reading, so Unreachable seats Absent at 11 and the invite is refused"
        );
        assert!(
            settles(&index, consent, Reading::Present, 70),
            "a Present read replaces the refused reading, so the invite grants at 70"
        );
    }

    #[test]
    fn a_second_invitation_discards_what_the_knot_read_about_the_first() {
        let (_dir, index) = knot();
        settles(&index, invited(10), Reading::Absent, 20);
        assert_eq!(
            checks(&index, &nel(), invited(30), 40),
            Consented::Stale,
            "the cached reading is keyed by offered_at, so the invite at 30 starts Stale"
        );
    }

    #[test]
    fn a_later_read_supersedes_an_earlier_one_and_a_tie_refuses() {
        let (_dir, index) = knot();
        settles(&index, invited(10), Reading::Absent, 20);
        assert_eq!(
            checks(&index, &nel(), accepted(10, 25), 26),
            Consented::Granted,
            "acceptMembership signed at 25, newer than the 404 at 20, so 26 grants"
        );

        let consent = invited(10);
        settles(&index, consent, Reading::Present, 300);
        settles(&index, consent, Reading::Absent, 299);
        assert_eq!(
            checks(&index, &nel(), consent, 301),
            Consented::Granted,
            "read_at 299 loses to read_at 300, whatever order the requests finished in"
        );

        settles(&index, consent, Reading::Absent, 300);
        assert!(
            !settles(&index, consent, Reading::Present, 300),
            "a deletion and a presence read in the same second aren't ordered by the clock, \
             so the one that takes access away is the reading the map keeps"
        );
        assert_eq!(checks(&index, &nel(), consent, 301), Consented::Refused);
    }

    #[test]
    fn each_repository_leases_its_own_readings_and_forget_repo_drops_them() {
        let (_dir, index) = knot();
        let squid = RepoDid::new("did:plc:squid").unwrap();
        let scope = Acceptance::OfCollaboration(&squid);
        let consent = accepted(10, 100);
        settles(&index, consent, Reading::Absent, 200);
        assert_eq!(
            index.consents().check(scope, &nel(), consent, at(200)),
            Consented::Stale,
            "the membership reading at 200 is in another Seat, so collaboration is still Stale"
        );

        let consent = invited(10);
        index.consents().settle(
            scope,
            &nel(),
            consent,
            Read::taken(Reading::Present, at(20)),
        );
        assert_eq!(
            index.consents().check(scope, &nel(), consent, at(30)),
            Consented::Granted
        );

        index
            .consents
            .forget_repo(index.interner.intern_repo(&squid));
        assert_eq!(
            index.consents().check(scope, &nel(), consent, at(30)),
            Consented::Stale,
            "forget_repo dropped the seat, so this check must resolve from scratch"
        );
    }

    #[test]
    fn retain_scope_forgets_a_dropped_subject_and_leaves_the_kept_one_alone() {
        let (_dir, index) = knot();
        let consent = invited(10);
        let leaving = AccountDid::new("did:plc:teq").unwrap();
        [&nel(), &leaving].iter().for_each(|subject| {
            index.consents().settle(
                MEMBERSHIP,
                subject,
                consent,
                Read::taken(Reading::Present, at(20)),
            );
        });

        let kept = index.interner.intern_account(&nel());
        index
            .consents
            .retain_scope(Scope::Membership, |account| account == kept);
        assert_eq!(
            checks(&index, &nel(), consent, 30),
            Consented::Granted,
            "retain_scope kept nel, so the reading from 20 is still leased at 30"
        );
        assert_eq!(
            checks(&index, &leaving, consent, 30),
            Consented::Stale,
            "the readings map can't outgrow the roster, so a dropped subject resolves again"
        );
    }
}
