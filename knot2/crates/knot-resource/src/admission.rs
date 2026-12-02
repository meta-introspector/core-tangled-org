use std::collections::HashMap;
use std::hash::Hash;
use std::net::IpAddr;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use knot_types::{AccountDid, ServiceDid, UnixMicros};

const MAX_TRACKED_PEERS: usize = 100_000;

const MAX_PACED_KEYS: usize = 4_096;

const SWEEP_INTERVAL_MICROS: u64 = 1_000_000;

const MAX_METERED_SUBJECTS: usize = 16_384;

knot_types::scalar_newtype! {
    pub struct PerPeerInflight(usize);
    pub struct GlobalInflight(usize);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Burst(NonZeroU32);

impl Burst {
    pub fn of(value: u32) -> Option<Self> {
        NonZeroU32::new(value).map(Self)
    }

    pub const fn get(self) -> u32 {
        self.0.get()
    }

    pub const fn literal(value: u32) -> Self {
        match NonZeroU32::new(value) {
            Some(value) => Self(value),
            None => panic!("Burst spelled out in source allows at least one call"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RefillMicros(NonZeroU64);

impl RefillMicros {
    pub fn of(value: u64) -> Option<Self> {
        NonZeroU64::new(value).map(Self)
    }

    pub const fn get(self) -> u64 {
        self.0.get()
    }

    pub const fn literal(value: u64) -> Self {
        match NonZeroU64::new(value) {
            Some(value) => Self(value),
            None => panic!("Refill interval spelled out in source is at least tick"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    pub burst: Burst,
    pub refill: RefillMicros,
}

#[derive(Debug, Clone, Copy)]
pub struct LimitConfig {
    pub rate: Option<RateLimit>,
    pub per_peer_inflight: Option<PerPeerInflight>,
    pub global_inflight: Option<GlobalInflight>,
}

impl Default for LimitConfig {
    fn default() -> Self {
        Self {
            rate: Some(RateLimit {
                burst: Burst::literal(20),
                refill: RefillMicros::literal(100_000),
            }),
            per_peer_inflight: Some(PerPeerInflight::new(8)),
            global_inflight: Some(GlobalInflight::new(64)),
        }
    }
}

impl LimitConfig {
    pub const fn per_peer_only(per_peer_inflight: PerPeerInflight) -> Self {
        Self {
            rate: None,
            per_peer_inflight: Some(per_peer_inflight),
            global_inflight: None,
        }
    }

    pub const fn unmetered() -> Self {
        Self {
            rate: None,
            per_peer_inflight: None,
            global_inflight: None,
        }
    }
}

struct Tokens {
    tokens: u32,
    last_refill: UnixMicros,
}

impl Tokens {
    fn new(rate: RateLimit, now: UnixMicros) -> Self {
        Self {
            tokens: rate.burst.get(),
            last_refill: now,
        }
    }

    fn intervals(&self, rate: RateLimit, now: UnixMicros) -> u64 {
        now.get().saturating_sub(self.last_refill.get()) / rate.refill.get()
    }

    fn tokens_at(&self, rate: RateLimit, now: UnixMicros) -> u32 {
        let gained = self.intervals(rate, now).min(u64::from(rate.burst.get())) as u32;
        self.tokens.saturating_add(gained).min(rate.burst.get())
    }

    fn replenish(&mut self, rate: RateLimit, now: UnixMicros) -> bool {
        if now.get() < self.last_refill.get() {
            self.last_refill = now;
            return self.tokens > 0;
        }
        let intervals = self.intervals(rate, now);
        if intervals > 0 {
            self.tokens = self.tokens_at(rate, now);
            self.last_refill = UnixMicros::new(
                self.last_refill
                    .get()
                    .saturating_add(intervals.saturating_mul(rate.refill.get())),
            );
        }
        self.tokens > 0
    }

    fn full(&self, rate: RateLimit, now: UnixMicros) -> bool {
        self.tokens_at(rate, now) >= rate.burst.get()
    }
}

struct PeerState {
    bucket: Option<Tokens>,
    inflight: usize,
}

impl PeerState {
    fn forgettable(&self) -> bool {
        self.inflight == 0 && self.bucket.is_none()
    }

    fn worth_tracking(&self, rate: Option<RateLimit>, now: UnixMicros) -> bool {
        match (self.inflight, &self.bucket, rate) {
            (0, Some(bucket), Some(rate)) => !bucket.full(rate, now),
            (0, _, _) => false,
            _ => true,
        }
    }
}

const CONCENTRATED_REFUSALS: u32 = 1_024;

#[derive(Default)]
struct RejectionMajority {
    peer: Option<IpAddr>,
    votes: u32,
    reported: bool,
}

impl RejectionMajority {
    fn observe(&mut self, peer: IpAddr) -> Option<IpAddr> {
        match (self.peer == Some(peer), self.votes) {
            (true, _) => self.votes = self.votes.saturating_add(1),
            (false, 0) => {
                self.peer = Some(peer);
                self.votes = 1;
            }
            (false, _) => self.votes -= 1,
        }
        let crossed = self.votes >= CONCENTRATED_REFUSALS && !self.reported;
        self.reported |= crossed;
        crossed.then_some(peer)
    }
}

struct Inner {
    peers: HashMap<Option<IpAddr>, PeerState>,
    global_inflight: usize,
    last_sweep: UnixMicros,
    rejection_majority: RejectionMajority,
}

impl Inner {
    fn has_room_for(
        &mut self,
        peer: Option<IpAddr>,
        rate: Option<RateLimit>,
        now: UnixMicros,
    ) -> bool {
        if rate.is_none() || self.peers.contains_key(&peer) || self.peers.len() < MAX_TRACKED_PEERS
        {
            return true;
        }
        if now.get().saturating_sub(self.last_sweep.get()) >= SWEEP_INTERVAL_MICROS {
            self.last_sweep = now;
            self.peers
                .retain(|_, state| state.worth_tracking(rate, now));
        }
        self.peers.len() < MAX_TRACKED_PEERS
    }
}

pub struct PreAuthLimiter {
    config: LimitConfig,
    leased_reads: Pacer<ServiceDid>,
    inner: Mutex<Inner>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    RateLimited,
    Saturated,
}

impl Default for PreAuthLimiter {
    fn default() -> Self {
        Self::with_config(LimitConfig::default())
    }
}

impl PreAuthLimiter {
    pub fn with_config(config: LimitConfig) -> Self {
        Self {
            config,
            leased_reads: Pacer::new(RateLimit {
                burst: Burst::literal(48),
                refill: RefillMicros::literal(50_000),
            }),
            inner: Mutex::new(Inner {
                peers: HashMap::new(),
                global_inflight: 0,
                last_sweep: UnixMicros::new(0),
                rejection_majority: RejectionMajority::default(),
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn admit(
        self: &Arc<Self>,
        peer: Option<IpAddr>,
        now: UnixMicros,
    ) -> Result<AdmitGuard, Rejection> {
        let mut inner = self.lock();
        let rate = self.config.rate;
        let over_global = self
            .config
            .global_inflight
            .is_some_and(|limit| inner.global_inflight >= limit.get());

        let per_peer = self.config.per_peer_inflight;
        let decision = match inner.has_room_for(peer, rate, now) {
            false => Err(Rejection::Saturated),
            true => {
                let state = inner.peers.entry(peer).or_insert_with(|| PeerState {
                    bucket: rate.map(|rate| Tokens::new(rate, now)),
                    inflight: 0,
                });
                let ready = match (rate, state.bucket.as_mut()) {
                    (Some(rate), Some(bucket)) => bucket.replenish(rate, now),
                    _ => true,
                };
                let over_peer = per_peer.is_some_and(|limit| state.inflight >= limit.get());
                match (ready, over_peer || over_global) {
                    (false, _) => Err(Rejection::RateLimited),
                    (_, true) => Err(Rejection::Saturated),
                    (true, false) => {
                        if let Some(bucket) = state.bucket.as_mut() {
                            bucket.tokens -= 1;
                        }
                        state.inflight += 1;
                        Ok(())
                    }
                }
            }
        };
        match decision {
            Err(refusal) => {
                if inner.peers.get(&peer).is_some_and(PeerState::forgettable) {
                    inner.peers.remove(&peer);
                }
                let concentrated = peer.and_then(|peer| inner.rejection_majority.observe(peer));
                drop(inner);
                if let Some(peer) = concentrated {
                    tracing::warn!(
                        %peer,
                        "one address has taken {CONCENTRATED_REFUSALS} more of the pre-authentication limiter's refusals than every other address combined. If this address is a proxy, set xrpc.trusted_proxy_header to the header it forwards the client address in and add the address to xrpc.trusted_proxies, since every client behind a proxy will share its one rate-limit bucket. This warning reports the first such address only."
                    );
                }
                Err(refusal)
            }
            Ok(()) => {
                inner.global_inflight += 1;
                Ok(AdmitGuard {
                    limiter: Arc::clone(self),
                    peer,
                    rate_transfer: OnceLock::new(),
                })
            }
        }
    }

    fn leave(&self, peer: Option<IpAddr>) {
        let mut inner = self.lock();
        inner.global_inflight = inner.global_inflight.saturating_sub(1);
        let Some(state) = inner.peers.get_mut(&peer) else {
            return;
        };
        state.inflight = state.inflight.saturating_sub(1);
        if state.forgettable() {
            inner.peers.remove(&peer);
        }
    }

    fn repay(&self, peer: Option<IpAddr>) {
        let Some(rate) = self.config.rate else {
            return;
        };
        let mut inner = self.lock();
        if let Some(bucket) = inner
            .peers
            .get_mut(&peer)
            .and_then(|state| state.bucket.as_mut())
        {
            bucket.tokens = bucket.tokens.saturating_add(1).min(rate.burst.get());
        }
    }
}

pub struct AdmitGuard {
    limiter: Arc<PreAuthLimiter>,
    peer: Option<IpAddr>,
    rate_transfer: OnceLock<()>,
}

impl AdmitGuard {
    pub fn refund(self) {
        if self.rate_transfer.get().is_none() {
            self.limiter.repay(self.peer);
        }
    }

    pub fn try_transfer_rate_to(&self, service: &ServiceDid, now: UnixMicros) {
        self.rate_transfer.get_or_init(|| {
            if self.limiter.config.rate.is_some()
                && self.limiter.leased_reads.reserve_now(service, now)
            {
                self.limiter.repay(self.peer);
            }
        });
    }
}

impl Drop for AdmitGuard {
    fn drop(&mut self) {
        self.limiter.leave(self.peer);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HostKey(String);

impl HostKey {
    pub fn new(host: &str) -> Self {
        Self(host.to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SubjectKey(AccountDid);

impl SubjectKey {
    pub fn new(subject: &AccountDid) -> Self {
        Self(subject.clone())
    }
}

struct Booked<K> {
    turns: HashMap<K, UnixMicros>,
    last_sweep: UnixMicros,
}

impl<K: Eq + Hash> Booked<K> {
    fn has_room_for(&mut self, key: &K, now: UnixMicros) -> bool {
        if self.turns.contains_key(key) || self.turns.len() < MAX_PACED_KEYS {
            return true;
        }
        if now.get().saturating_sub(self.last_sweep.get()) >= SWEEP_INTERVAL_MICROS {
            self.last_sweep = now;
            self.turns.retain(|_, until| until.get() > now.get());
        }
        self.turns.len() < MAX_PACED_KEYS
    }
}

pub struct Pacer<K> {
    rate: RateLimit,
    inner: Mutex<Booked<K>>,
}

pub type HostPacer = Pacer<HostKey>;
pub type SubjectPacer = Pacer<SubjectKey>;
pub type PeerPacer = Pacer<IpAddr>;

impl<K: Clone + Eq + Hash> Pacer<K> {
    pub fn new(rate: RateLimit) -> Self {
        Self {
            rate,
            inner: Mutex::new(Booked {
                turns: HashMap::new(),
                last_sweep: UnixMicros::new(0),
            }),
        }
    }

    pub fn reserve(&self, key: &K, now: UnixMicros) -> Duration {
        let mut booked = self.lock();
        match booked.has_room_for(key, now) {
            false => Duration::from_micros(self.rate.refill.get()),
            true => {
                let wait = self.wait_for(&booked, key, now);
                self.claim_turn(&mut booked, key, now);
                wait
            }
        }
    }

    pub fn reserve_now(&self, key: &K, now: UnixMicros) -> bool {
        let mut booked = self.lock();
        match booked.has_room_for(key, now) {
            false => false,
            true => match self.wait_for(&booked, key, now).is_zero() {
                false => false,
                true => {
                    self.claim_turn(&mut booked, key, now);
                    true
                }
            },
        }
    }

    fn wait_for(&self, booked: &Booked<K>, key: &K, now: UnixMicros) -> Duration {
        let tolerance = self
            .rate
            .refill
            .get()
            .saturating_mul(u64::from(self.rate.burst.get().saturating_sub(1)));
        Duration::from_micros(
            self.turn(booked, key, now)
                .get()
                .saturating_sub(tolerance)
                .saturating_sub(now.get()),
        )
    }

    fn claim_turn(&self, booked: &mut Booked<K>, key: &K, now: UnixMicros) {
        let until = self
            .turn(booked, key, now)
            .get()
            .saturating_add(self.rate.refill.get());
        booked.turns.insert(key.clone(), UnixMicros::new(until));
    }

    fn turn(&self, booked: &Booked<K>, key: &K, now: UnixMicros) -> UnixMicros {
        booked
            .turns
            .get(key)
            .map_or(now, |until| UnixMicros::new(until.get().max(now.get())))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Booked<K>> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    Peer,
    ActorWrites,
    ActorReservations,
    KnotReservations,
    RepoStorage,
    RepoSocial,
}

impl Bucket {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Peer => "peer",
            Self::ActorWrites => "actor-writes",
            Self::ActorReservations => "actor-reservations",
            Self::KnotReservations => "knot-reservations",
            Self::RepoStorage => "repo-storage",
            Self::RepoSocial => "repo-social",
        }
    }
}

struct Metering {
    tokens: Tokens,
    last_seen: UnixMicros,
}

impl Metering {
    fn new(rate: RateLimit, now: UnixMicros) -> Self {
        Self {
            tokens: Tokens::new(rate, now),
            last_seen: now,
        }
    }

    fn spend(&mut self, rate: RateLimit, now: UnixMicros) -> Result<(), Rejection> {
        self.last_seen = now;
        if self.tokens.replenish(rate, now) {
            self.tokens.tokens -= 1;
            Ok(())
        } else {
            Err(Rejection::RateLimited)
        }
    }
}

struct Metered {
    buckets: HashMap<SubjectKey, Metering>,
    last_sweep: UnixMicros,
}

impl Metered {
    fn make_room(&mut self, rate: RateLimit, now: UnixMicros) -> bool {
        if self.buckets.len() < MAX_METERED_SUBJECTS {
            return true;
        }
        if now.get().saturating_sub(self.last_sweep.get()) >= SWEEP_INTERVAL_MICROS {
            self.last_sweep = now;
            self.buckets
                .retain(|_, metering| !metering.tokens.full(rate, now));
        }
        if self.buckets.len() < MAX_METERED_SUBJECTS {
            return true;
        }
        let coldest = self
            .buckets
            .iter()
            .min_by_key(|(_, metering)| metering.last_seen.get())
            .map(|(subject, metering)| (subject.clone(), metering.last_seen));

        // Freezing cold buckets are provably evictable without consequence.
        match coldest {
            Some((subject, seen)) if now.get().saturating_sub(seen.get()) >= rate.refill.get() => {
                self.buckets.remove(&subject);
                true
            }
            _ => false,
        }
    }
}

pub struct SubjectLimiter {
    rate: RateLimit,
    inner: Mutex<Metered>,
}

impl SubjectLimiter {
    pub fn new(rate: RateLimit) -> Self {
        Self {
            rate,
            inner: Mutex::new(Metered {
                buckets: HashMap::new(),
                last_sweep: UnixMicros::new(0),
            }),
        }
    }

    pub fn admit(&self, subject: &SubjectKey, now: UnixMicros) -> Result<(), Rejection> {
        let rate = self.rate;
        let mut metered = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(metering) = metered.buckets.get_mut(subject) {
            return metering.spend(rate, now);
        }
        if !metered.make_room(rate, now) {
            return Err(Rejection::Saturated);
        }
        metered
            .buckets
            .entry(subject.clone())
            .or_insert_with(|| Metering::new(rate, now))
            .spend(rate, now)
    }

    pub fn tracked(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .buckets
            .len()
    }
}

knot_types::scalar_newtype! {
    pub struct SocialBudgetBytes(u64);
    pub struct StructureBytes(u64) => ordered;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocialCharge {
    pub current: StructureBytes,
    pub adding: StructureBytes,
}

impl SocialBudgetBytes {
    pub const fn allows(self, charge: SocialCharge) -> bool {
        charge.current.get().saturating_add(charge.adding.get()) <= self.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn limiter(config: LimitConfig) -> Arc<PreAuthLimiter> {
        Arc::new(PreAuthLimiter::with_config(config))
    }

    fn limit(burst: u32, refill_micros: u64) -> RateLimit {
        RateLimit {
            burst: Burst::of(burst).expect("Test burst allows at least one call"),
            refill: RefillMicros::of(refill_micros).expect("Test refill is real interval"),
        }
    }

    fn rate(burst: u32, refill_micros: u64) -> Option<RateLimit> {
        Some(limit(burst, refill_micros))
    }

    fn peer(last: u8) -> Option<IpAddr> {
        Some(ip(last))
    }

    fn rotating(index: u64) -> Option<IpAddr> {
        let octets = (index as u32).to_be_bytes();
        Some(IpAddr::V4(Ipv4Addr::new(
            1, octets[1], octets[2], octets[3],
        )))
    }

    fn at(micros: u64) -> UnixMicros {
        UnixMicros::new(micros)
    }

    fn tracked(limiter: &Arc<PreAuthLimiter>) -> usize {
        limiter.lock().peers.len()
    }

    fn ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, last))
    }

    #[test]
    fn only_an_address_taking_most_of_the_refusals_is_reported_and_only_once() {
        let reported = |rounds, peer: fn(u32) -> u8| {
            let mut majority = RejectionMajority::default();
            (0..rounds)
                .filter_map(|round| majority.observe(ip(peer(round))))
                .collect::<Vec<IpAddr>>()
        };
        [
            (CONCENTRATED_REFUSALS * 3, (|round| (round % 4 == 0) as u8) as fn(u32) -> u8, vec![ip(0)],
             "the warning reports that address once, since three refusals in every four come from it"),
            (CONCENTRATED_REFUSALS * 8, |round| (round % 251) as u8, vec![],
             "a knot under scattered load doesn't have a proxy to point the operator at"),
            (CONCENTRATED_REFUSALS - 1, |_| 1, vec![],
             "a burst under the threshold is ordinary rate limiting and doesn't point at a proxy"),
            (CONCENTRATED_REFUSALS, |_| 1, vec![ip(1)],
             "the threshold itself is where an address earns the warning"),
        ]
        .into_iter()
        .for_each(|(rounds, peer, expected, why)| {
            assert_eq!(reported(rounds, peer), expected, "{why}");
        });
    }

    #[test]
    fn a_rate_budget_refuses_a_flood_refills_over_time_and_stays_per_peer() {
        let limiter = limiter(LimitConfig {
            rate: rate(2, 1_000),
            per_peer_inflight: Some(PerPeerInflight::new(100)),
            global_inflight: Some(GlobalInflight::new(100)),
        });
        assert!(limiter.admit(peer(1), at(0)).is_ok());
        assert!(limiter.admit(peer(1), at(0)).is_ok());
        assert_eq!(
            limiter.admit(peer(1), at(0)).err(),
            Some(Rejection::RateLimited),
            "the limiter refuses a third request inside the same instant even when nothing is in flight"
        );
        assert!(
            limiter.admit(peer(2), at(0)).is_ok(),
            "a second peer keeps its own rate budget"
        );
        assert_eq!(
            limiter.admit(peer(1), at(600)).err(),
            Some(Rejection::RateLimited)
        );
        assert!(
            limiter.admit(peer(1), at(1_000)).is_ok(),
            "a refusal partway through the interval mustn't reset the clock the refill measures from"
        );
    }

    #[test]
    fn transferring_a_rate_charge_refunds_once_and_keeps_both_slots() {
        let limiter = limiter(LimitConfig {
            rate: rate(2, 1_000_000),
            per_peer_inflight: Some(PerPeerInflight::new(2)),
            global_inflight: Some(GlobalInflight::new(3)),
        });
        let guard = limiter.admit(peer(1), at(0)).unwrap();
        let same = limiter.admit(peer(1), at(0)).unwrap();
        let other = limiter.admit(peer(2), at(0)).unwrap();
        let indexer = ServiceDid::new("did:web:indexer.example").unwrap();
        guard.try_transfer_rate_to(&indexer, at(0));
        guard.try_transfer_rate_to(&indexer, at(0));
        assert_eq!(
            limiter.admit(peer(3), at(0)).err(),
            Some(Rejection::Saturated)
        );
        drop(other);
        assert_eq!(
            limiter.admit(peer(1), at(0)).err(),
            Some(Rejection::Saturated)
        );
        drop(same);
        assert!(limiter.admit(peer(1), at(0)).is_ok());
        drop(guard);
        assert_eq!(
            limiter.admit(peer(1), at(0)).err(),
            Some(Rejection::RateLimited)
        );
    }

    #[test]
    fn inflight_shedding_frees_on_drop_and_spends_no_rate_budget() {
        let limiter = limiter(LimitConfig {
            rate: rate(4, 1_000_000),
            per_peer_inflight: Some(PerPeerInflight::new(1)),
            global_inflight: Some(GlobalInflight::new(2)),
        });
        let guard = limiter
            .admit(peer(1), at(0))
            .expect("Limiter allows first request");
        let other = limiter
            .admit(peer(2), at(0))
            .expect("a second peer fills the global budget");
        assert_eq!(
            limiter.admit(peer(1), at(0)).err(),
            Some(Rejection::Saturated),
            "the limiter sheds a second concurrent request from one peer"
        );
        assert_eq!(
            limiter.admit(peer(3), at(0)).err(),
            Some(Rejection::Saturated),
            "the limiter sheds a third peer once the global in-flight limit is reached"
        );
        drop(other);
        drop(
            limiter
                .admit(peer(3), at(0))
                .expect("freeing a global slot readmits the peer that was shed"),
        );
        drop(guard);
        (0..50).for_each(|_| {
            limiter
                .admit(peer(1), at(0))
                .expect("a refunded admission must leave the full budget available")
                .refund();
        });
        (0..3).for_each(|_| {
            limiter
                .admit(peer(1), at(0))
                .expect("a shed request mustn't spend the rate budget it never used");
        });
        assert_eq!(
            limiter.admit(peer(1), at(0)).err(),
            Some(Rejection::RateLimited),
            "a dropped guard without a refund keeps its token spent"
        );
    }

    #[test]
    fn a_budget_without_a_rate_never_rate_limits_and_keeps_no_idle_state() {
        let overflowing = MAX_TRACKED_PEERS as u64 + 1_000;

        let per_peer = limiter(LimitConfig::per_peer_only(PerPeerInflight::new(2)));
        (0..1_000).for_each(|_| {
            per_peer
                .admit(peer(1), at(0))
                .expect("a budget with no rate has nothing for a sequential flood to exhaust");
        });
        let concurrent: Vec<AdmitGuard> = (0..2)
            .map(|_| {
                per_peer
                    .admit(peer(1), at(0))
                    .expect("Limiter allows both concurrent operations from one peer")
            })
            .collect();
        assert_eq!(
            per_peer.admit(peer(1), at(0)).err(),
            Some(Rejection::Saturated),
            "only per-peer count turns requests away in this budget"
        );
        drop(concurrent);
        let guards: Vec<AdmitGuard> = (0..overflowing)
            .map(|index| {
                per_peer
                    .admit(rotating(index), at(0))
                    .expect("a budget that keeps no idle state has no table to overflow")
            })
            .collect();
        assert_eq!(tracked(&per_peer), guards.len());
        drop(guards);
        assert_eq!(
            tracked(&per_peer),
            0,
            "with no tokens to remember, an idle peer leaves no entry, \
                so address rotation mustn't fill the table and start shedding newcomers"
        );

        let global = limiter(LimitConfig {
            rate: None,
            per_peer_inflight: None,
            global_inflight: Some(GlobalInflight::new(1)),
        });
        let _saturating = global
            .admit(peer(1), at(0))
            .expect("Limiter allows first peer");
        (0..overflowing).for_each(|index| {
            assert_eq!(
                global.admit(rotating(index), at(0)).err(),
                Some(Rejection::Saturated)
            );
        });
        assert_eq!(
            tracked(&global),
            1,
            "rejection doesn't release its guard, entry it left behind would never be freed, and sweep that bounds table only reclaims idle rate state"
        );

        let unmetered = limiter(LimitConfig::unmetered());
        let guards: Vec<AdmitGuard> = (0..512)
            .map(|_| {
                unmetered
                    .admit(peer(1), at(0))
                    .expect("Unmetered budget allows every request from every peer")
            })
            .collect();
        drop(guards);
        assert_eq!(tracked(&unmetered), 0);
    }

    #[test]
    fn a_rate_budget_bounds_its_peer_map_and_sweeps_at_most_once_per_interval() {
        let limiter = limiter(LimitConfig {
            rate: rate(1, 1_000),
            per_peer_inflight: Some(PerPeerInflight::new(8)),
            global_inflight: Some(GlobalInflight::new(64)),
        });
        (0..MAX_TRACKED_PEERS as u64).for_each(|index| {
            let _ = limiter.admit(rotating(index), at(0));
        });
        assert_eq!(
            limiter
                .admit(peer(201), at(SWEEP_INTERVAL_MICROS - 1))
                .err(),
            Some(Rejection::Saturated),
            "inside the sweep interval a full map sheds unseen peers without rescanning"
        );
        assert!(
            limiter.admit(peer(202), at(SWEEP_INTERVAL_MICROS)).is_ok(),
            "once the interval elapses, sweep evicts replenished entries and readmits the newcomer"
        );
        (0..(MAX_TRACKED_PEERS as u64 + 50_000)).for_each(|index| {
            let _ = limiter.admit(
                rotating(MAX_TRACKED_PEERS as u64 + index),
                at(SWEEP_INTERVAL_MICROS + index),
            );
        });
        let tracked = tracked(&limiter);
        assert!(
            tracked <= MAX_TRACKED_PEERS,
            "a flood of distinct source addresses mustn't grow the peer map past its limit, saw {tracked}"
        );
    }

    #[test]
    fn a_pacer_spends_a_hosts_burst_at_once_then_spaces_it_and_leaves_every_other_host_alone() {
        let pacer = HostPacer::new(limit(3, 100));
        let plc = HostKey::new("plc.directory");
        let pds = HostKey::new("PDS.Nel.Pet");
        let waits: Vec<u128> = (0..5)
            .map(|_| pacer.reserve(&plc, at(0)).as_micros())
            .collect();
        assert_eq!(
            waits,
            vec![0, 0, 0, 100, 200],
            "a cold host takes its whole burst without waiting. Every visit after that is one \
                refill interval further out"
        );
        assert_eq!(
            pacer.reserve(&pds, at(0)),
            Duration::ZERO,
            "a knot whose accounts spread over many PDSes must fill at the sum of their rates, \
                so one busy host mustn't delay another"
        );
        assert_eq!(
            HostKey::new("PDS.Nel.Pet"),
            HostKey::new("pds.nel.pet"),
            "a PDS endpoint written in mixed case is the same host and must share its schedule"
        );
        assert_eq!(
            pacer.reserve(&plc, at(10_000)),
            Duration::ZERO,
            "a host the caller hasn't visited since its last turn is due immediately"
        );
    }

    #[test]
    fn a_turn_that_isnt_due_is_refused_without_pushing_the_schedule_further_out() {
        let pacer = SubjectPacer::new(limit(1, 1_000));
        let nel = did("nel");
        assert!(
            pacer.reserve_now(&nel, at(0)),
            "a subject the caller hasn't read takes its turn straight away"
        );
        assert!(
            !pacer.reserve_now(&nel, at(500)),
            "Caller that mustn't wait is turned away inside the interval"
        );
        assert!(
            !pacer.reserve_now(&nel, at(999)),
            "rejections must leave booking alone, or whoever keeps trying pushes their turn \
                further out every time and the knot never reads the subject again"
        );
        assert!(pacer.reserve_now(&nel, at(1_000)));
    }

    #[test]
    fn a_flood_of_distinct_hosts_doesnt_grow_the_schedule_past_its_limit_or_delay_a_newcomer() {
        let pacer = HostPacer::new(limit(1, 1_000_000));
        (0..MAX_PACED_KEYS as u64 + 5_000).for_each(|index| {
            let _ = pacer.reserve(&HostKey::new(&format!("{index}.nel.pet")), at(0));
        });
        let tracked = pacer.lock().turns.len();
        assert!(
            tracked <= MAX_PACED_KEYS,
            "a grant set spread over more did:web hosts than the schedule can track mustn't \
                grow it past its limit, saw {tracked}"
        );
        assert_eq!(
            pacer.reserve(&HostKey::new("plc.directory"), at(0)),
            Duration::from_micros(1_000_000),
            "a host the full schedule can't track waits one refill interval, so a caller that \
                outgrows the schedule slows itself down"
        );
        let settled = at(SWEEP_INTERVAL_MICROS + 2_000_000);
        assert_eq!(
            pacer.reserve(&HostKey::new("plc.directory"), settled),
            Duration::ZERO
        );
        assert_eq!(
            pacer.lock().turns.len(),
            1,
            "the sweep reclaims the schedule and tracks the newcomer once every booked turn \
                has passed"
        );
    }

    #[test]
    fn the_majority_counter_sees_a_rejection_from_a_full_peer_table() {
        let limiter = limiter(LimitConfig {
            rate: rate(1, 1_000),
            per_peer_inflight: Some(PerPeerInflight::new(8)),
            global_inflight: Some(GlobalInflight::new(64)),
        });
        (0..MAX_TRACKED_PEERS as u64).for_each(|index| {
            let _ = limiter.admit(rotating(index), at(0));
        });
        assert_eq!(
            limiter
                .admit(peer(201), at(SWEEP_INTERVAL_MICROS - 1))
                .err(),
            Some(Rejection::Saturated)
        );
        let inner = limiter.lock();
        assert_eq!(
            (
                inner.rejection_majority.peer,
                inner.rejection_majority.votes
            ),
            (peer(201), 1),
            "Peer shed by full table is what this warning exists for, and its rejection counts like any other"
        );
    }

    fn writes(burst: u32, refill_micros: u64) -> SubjectLimiter {
        SubjectLimiter::new(limit(burst, refill_micros))
    }

    fn did(suffix: &str) -> SubjectKey {
        SubjectKey::new(&AccountDid::new(format!("did:plc:{suffix}")).unwrap())
    }

    #[test]
    fn two_accounts_behind_one_address_spend_their_own_write_budgets() {
        let limiter = writes(2, 1_000);
        let (nel, olaren) = (did("nel"), did("olaren"));
        assert!(limiter.admit(&nel, at(0)).is_ok());
        assert!(limiter.admit(&nel, at(0)).is_ok());
        assert_eq!(
            limiter.admit(&nel, at(0)),
            Err(Rejection::RateLimited),
            "Third write inside one refill window is over burst"
        );
        assert!(
            limiter.admit(&olaren, at(0)).is_ok(),
            "Shared NAT is one address and two writers, and both still write"
        );
        assert!(
            limiter.admit(&nel, at(1_000)).is_ok(),
            "one refill interval later, first writer has its token again"
        );
    }

    #[test]
    fn one_account_keeps_one_bucket_and_two_dids_never_share_one() {
        let limiter = writes(1, 10_000);
        let nel = did("nel");
        assert!(limiter.admit(&nel, at(0)).is_ok());
        assert_eq!(
            limiter.admit(&nel, at(0)),
            Err(Rejection::RateLimited),
            "Key is account, not connection account arrived on"
        );
        let upper = SubjectKey::new(&AccountDid::new("did:web:knot.test:user:Nel").unwrap());
        let lower = SubjectKey::new(&AccountDid::new("did:web:knot.test:user:nel").unwrap());
        assert!(
            limiter.admit(&upper, at(0)).is_ok(),
            "two spellings are two accounts, did:web path is case-sensitive"
        );
        assert!(
            limiter.admit(&lower, at(0)).is_ok(),
            "and second spelling has its own budget to spend"
        );
    }

    #[test]
    fn a_clock_stepped_backwards_doesnt_mint_a_token_or_strand_a_bucket() {
        let limiter = writes(2, 1_000);
        let nel = did("nel");
        assert!(limiter.admit(&nel, at(5_000)).is_ok());
        assert!(
            limiter.admit(&nel, at(4_000)).is_ok(),
            "second token of burst is still there, when clock steps back"
        );
        assert_eq!(
            limiter.admit(&nel, at(4_000)),
            Err(Rejection::RateLimited),
            "and step back doesn't mint one"
        );
        assert!(
            limiter.admit(&nel, at(5_000)).is_ok(),
            "measuring refill from stepped-back clock keeps bucket from waiting for old future to come around again"
        );
    }

    #[test]
    fn a_flood_of_accounts_never_grows_the_write_map_without_bound() {
        let limiter = writes(1, 10_000);
        (0..MAX_METERED_SUBJECTS + 64).for_each(|index| {
            let _ = limiter.admit(&did(&format!("flood{index}")), at(0));
        });
        assert!(
            limiter.tracked() <= MAX_METERED_SUBJECTS,
            "stranger, with a fresh DID per request, would otherwise leak memory"
        );
    }

    #[test]
    fn a_full_table_sheds_a_newcomer_until_its_coldest_writer_has_been_quiet_for_a_refill() {
        let limiter = writes(1, 1_000_000);
        let squatters: Vec<SubjectKey> = (0..MAX_METERED_SUBJECTS)
            .map(|index| did(&format!("squatter{index}")))
            .collect();
        squatters.iter().enumerate().for_each(|(index, squatter)| {
            let _ = limiter.admit(squatter, at(index as u64));
        });
        assert_eq!(limiter.tracked(), MAX_METERED_SUBJECTS);

        assert_eq!(
            limiter.admit(&did("newcomer"), at(500_000)),
            Err(Rejection::Saturated),
            "every bucket in full table was spent inside its last refill. forgetting one would hand its account fresh burst, and knot sheds instead"
        );
        assert_eq!(
            limiter.admit(&squatters[MAX_METERED_SUBJECTS - 1], at(500_000)),
            Err(Rejection::RateLimited),
            "An account the table already meters is answered by its own bucket, not shed"
        );
        assert!(
            limiter.admit(&did("newcomer"), at(1_000_000)).is_ok(),
            "once coldest writer has been quiet for refill, its bucket makes room"
        );
        assert_eq!(
            limiter.tracked(),
            MAX_METERED_SUBJECTS,
            "Newcomer took evicted slot rather than growing table"
        );
    }

    #[test]
    fn a_social_budget_allows_a_write_that_fits_and_turns_away_the_one_past_it() {
        let budget = SocialBudgetBytes::new(1_000);
        let cases: &[(u64, u64, bool)] = &[
            (0, 1_000, true),
            (900, 100, true),
            (900, 101, false),
            (1_000, 0, true),
            (1_000, 1, false),
            (u64::MAX, 1, false),
        ];
        cases.iter().for_each(|(current, adding, allowed)| {
            assert_eq!(
                budget.allows(SocialCharge {
                    current: StructureBytes::new(*current),
                    adding: StructureBytes::new(*adding),
                }),
                *allowed,
                "Repository with {current} bytes and taking {adding} more"
            );
        });
    }
}
