mod disk;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use knot_runtime::Clock;
use knot_types::{RepoDid, UnixMicros};

pub use disk::{Entry as LoggedFrame, FrameLog, LogReader};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventCursor(i64);

impl EventCursor {
    pub const START: Self = Self(0);

    pub fn new(nanos: i64) -> Self {
        Self(nanos)
    }

    pub fn get(self) -> i64 {
        self.0
    }

    pub fn of_micros(micros: UnixMicros) -> Self {
        Self((micros.get() as i64).saturating_mul(1_000))
    }

    pub fn micros(self) -> UnixMicros {
        UnixMicros::new((self.0 / 1_000) as u64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayEvents(std::num::NonZeroUsize);

impl ReplayEvents {
    pub fn new(value: usize) -> Option<Self> {
        std::num::NonZeroUsize::new(value).map(Self)
    }

    pub fn get(self) -> usize {
        self.0.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayBytes(std::num::NonZeroUsize);

impl ReplayBytes {
    pub fn new(value: usize) -> Option<Self> {
        std::num::NonZeroUsize::new(value).map(Self)
    }

    pub fn get(self) -> usize {
        self.0.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayBounds {
    events: ReplayEvents,
    bytes: ReplayBytes,
}

impl ReplayBounds {
    pub fn new(events: ReplayEvents, bytes: ReplayBytes) -> Self {
        Self { events, bytes }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchEnd {
    CaughtUp,
    Bounded,
}

pub struct Replayed {
    pub events: Vec<Arc<Event>>,
    pub end: BatchEnd,
}

struct Entry {
    event: Arc<Event>,
    bytes: usize,
}

struct Ring {
    entries: VecDeque<Entry>,
    bytes: usize,
    last_micros: UnixMicros,
    pending: BTreeSet<EventCursor>,
    published: EventCursor,
    evicted_through: Option<EventCursor>,
}

impl Ring {
    fn insert(&mut self, event: Event) {
        let bytes = std::mem::size_of::<Event>() + event.frame.len();
        let position = self
            .entries
            .partition_point(|existing| existing.event.created < event.created);
        self.entries.insert(
            position,
            Entry {
                event: Arc::new(event),
                bytes,
            },
        );
        self.bytes += bytes;
    }

    fn stable_through(&self) -> EventCursor {
        let stable = match self.pending.first() {
            Some(horizon) => self
                .entries
                .partition_point(|entry| entry.event.created < *horizon),
            None => self.entries.len(),
        };
        stable
            .checked_sub(1)
            .map_or(self.published, |index| self.entries[index].event.created)
    }

    fn unpublished_through(&self, head: EventCursor) -> Vec<Arc<Event>> {
        self.entries
            .iter()
            .skip_while(|entry| entry.event.created <= self.published)
            .take_while(|entry| entry.event.created <= head)
            .map(|entry| Arc::clone(&entry.event))
            .collect()
    }

    fn publish(&mut self, head: EventCursor) {
        self.published = self.published.max(head);
    }

    fn discard_unpublished_through(&mut self, head: EventCursor) {
        let published = self.published;
        let mut freed = 0;
        self.entries.retain(|entry| {
            let kept = entry.event.created <= published || entry.event.created > head;
            if !kept {
                freed += entry.bytes;
            }
            kept
        });
        self.bytes -= freed;
        self.mark_lost(head);
    }

    fn mark_lost(&mut self, through: EventCursor) {
        self.evicted_through = self.evicted_through.max(Some(through));
    }

    fn over(&self, bounds: ReplayBounds) -> bool {
        self.entries.len() > bounds.events.get()
            || (self.bytes > bounds.bytes.get() && self.entries.len() > 1)
    }

    fn evict_published(&mut self, bounds: ReplayBounds) -> Option<EventCursor> {
        let mut evicted = None;
        while self.over(bounds)
            && self
                .entries
                .front()
                .is_some_and(|entry| entry.event.created <= self.published)
        {
            let oldest = self.entries.pop_front().expect("the front entry is there");
            self.bytes -= oldest.bytes;
            evicted = Some(oldest.event.created);
        }
        evicted
    }

    fn visible_after(&self, after: EventCursor) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |entry| {
            entry.event.created > after && entry.event.created <= self.published
        })
    }
}

struct Durable {
    dir: PathBuf,
    log: Mutex<FrameLog>,
}

struct Inner {
    bounds: ReplayBounds,
    ring: Mutex<Ring>,
    head: watch::Sender<EventCursor>,
    durable: Option<Durable>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Ring> {
        self.ring
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    // leave that guinness be, boy! it needs to
    fn settle(&self) {
        let mut writer = self.durable.as_ref().map(|durable| {
            durable
                .log
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        });
        let head = self.lock().stable_through();
        if let Some(log) = writer.as_deref_mut() {
            self.persist_through(log, head);
        }
        let mut ring = self.lock();
        ring.publish(head);
        let evicted = ring.evict_published(self.bounds);
        if let Some(evicted) = evicted {
            ring.mark_lost(evicted);
        }
        let published = ring.published;
        drop(ring);
        self.head
            .send_modify(|current| *current = published.max(*current));
    }

    fn persist_through(&self, log: &mut FrameLog, head: EventCursor) {
        let fresh = self.lock().unpublished_through(head);
        if let Err(error) = log.append(
            fresh
                .iter()
                .map(|event| (event.created.micros(), &event.did, event.frame.as_ref())),
        ) {
            tracing::error!(%error, frames = fresh.len(), "firehose frames wouldn't append to the frame log, so they are lost");
            self.lock().discard_unpublished_through(head);
        }
    }
}

pub struct EventLog<C> {
    clock: C,
    inner: Arc<Inner>,
}

impl<C: Clock> EventLog<C> {
    pub fn new(clock: C, bounds: ReplayBounds) -> Self {
        Self {
            clock,
            inner: Arc::new(Inner {
                bounds,
                ring: Mutex::new(Ring {
                    entries: VecDeque::new(),
                    bytes: 0,
                    last_micros: UnixMicros::new(0),
                    pending: BTreeSet::new(),
                    published: EventCursor::START,
                    evicted_through: None,
                }),
                head: watch::Sender::new(EventCursor::START),
                durable: None,
            }),
        }
    }

    pub fn with_frame_log(mut self, dir: &Path) -> std::io::Result<Self> {
        let log = FrameLog::open(dir)?;
        let last = log.last();
        Arc::get_mut(&mut self.inner)
            .expect("a new event log isn't shared yet")
            .durable = Some(Durable {
            dir: dir.to_owned(),
            log: Mutex::new(log),
        });
        Ok(match last {
            Some(last) => self.with_boot_floor(last),
            None => self,
        })
    }

    pub fn frame_log(&self) -> Option<&Path> {
        self.inner
            .durable
            .as_ref()
            .map(|durable| durable.dir.as_path())
    }

    pub fn with_boot_floor(self, floor: UnixMicros) -> Self {
        {
            let mut ring = self.inner.lock();
            ring.last_micros = ring.last_micros.max(floor);
            if ring.last_micros > UnixMicros::new(0) {
                let booted = EventCursor::of_micros(ring.last_micros);
                ring.mark_lost(booted);
            }
        }
        self
    }

    pub fn raise_floor(&self, floor: UnixMicros) {
        let mut ring = self.inner.lock();
        ring.last_micros = ring.last_micros.max(floor);
    }

    pub fn last_issued(&self) -> UnixMicros {
        self.inner.lock().last_micros
    }

    pub fn pending_horizon(&self) -> Option<UnixMicros> {
        self.inner
            .lock()
            .pending
            .first()
            .map(|cursor| cursor.micros())
    }

    fn next_cursor(&self, ring: &mut Ring) -> (UnixMicros, EventCursor) {
        let micros = self.clock.now_unix_micros().max(ring.last_micros.next());
        ring.last_micros = micros;
        (micros, EventCursor::of_micros(micros))
    }

    pub fn reserve(&self) -> Reservation {
        let mut ring = self.inner.lock();
        let (micros, cursor) = self.next_cursor(&mut ring);
        ring.pending.insert(cursor);
        drop(ring);
        Reservation {
            inner: Arc::clone(&self.inner),
            cursor,
            micros,
            fulfilled: false,
        }
    }

    pub fn replay(&self, after: EventCursor, bounds: ReplayBounds) -> Replayed {
        let ring = self.inner.lock();
        // The corresponding read side guarantee of `reserve`.
        let events: Vec<Arc<Event>> = ring
            .visible_after(after)
            .take(bounds.events.get())
            // Why the first event gets to ignore the byte bound?
            // Imagine a consumer whose next event is by itself wider
            // than the entire bound, right -
            // every batch it requests would come back empty,
            // its cursor would never advance,
            // it would ask again, repeat.
            // Sending that one event alone over the bound
            // is the only way.
            .scan(0usize, |spent, entry| {
                let first = *spent == 0;
                *spent += entry.bytes;
                (first || *spent <= bounds.bytes.get()).then(|| Arc::clone(&entry.event))
            })
            .collect();
        let end = match ring.visible_after(after).nth(events.len()) {
            Some(_) => BatchEnd::Bounded,
            None => BatchEnd::CaughtUp,
        };
        Replayed { events, end }
    }

    pub fn lost_before(&self, after: EventCursor) -> bool {
        let ring = self.inner.lock();
        matches!(ring.evicted_through, Some(frontier) if after < frontier)
    }

    pub fn subscribe(&self) -> watch::Receiver<EventCursor> {
        self.inner.head.subscribe()
    }
}

#[derive(Debug, Clone)]
pub struct Event {
    pub created: EventCursor,
    pub did: RepoDid,
    pub frame: bytes::Bytes,
}

pub struct Reservation {
    inner: Arc<Inner>,
    cursor: EventCursor,
    micros: UnixMicros,
    fulfilled: bool,
}

impl Reservation {
    pub fn cursor(&self) -> EventCursor {
        self.cursor
    }

    pub fn micros(&self) -> UnixMicros {
        self.micros
    }

    pub fn fulfill_frame(mut self, did: &RepoDid, frame: bytes::Bytes) {
        {
            let mut ring = self.inner.lock();
            ring.insert(Event {
                created: self.cursor,
                did: did.clone(),
                frame,
            });
            ring.pending.remove(&self.cursor);
        }
        self.inner.settle();
        self.fulfilled = true;
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if self.fulfilled {
            return;
        }
        self.inner.lock().pending.remove(&self.cursor);
        self.inner.settle();
    }
}

knot_types::scalar_newtype! {
    pub struct GlobalSubscriberLimit(usize);
    pub struct PerPeerSubscriberLimit(usize);
}

pub struct SubscriberAdmission {
    global: Arc<Semaphore>,
    per_peer_max: usize,
    peers: Mutex<HashMap<IpAddr, usize>>,
}

impl SubscriberAdmission {
    pub fn new(global_max: GlobalSubscriberLimit, per_peer_max: PerPeerSubscriberLimit) -> Self {
        Self {
            global: Arc::new(Semaphore::new(global_max.get().max(1))),
            per_peer_max: per_peer_max.get().max(1),
            peers: Mutex::new(HashMap::new()),
        }
    }

    pub fn try_admit(self: &Arc<Self>, peer: IpAddr) -> Option<SubscriberPermit> {
        let global = Arc::clone(&self.global).try_acquire_owned().ok()?;
        let mut peers = self
            .peers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let current = peers.get(&peer).copied().unwrap_or(0);
        if current >= self.per_peer_max {
            return None;
        }
        peers.insert(peer, current + 1);
        Some(SubscriberPermit {
            _global: global,
            admission: Arc::clone(self),
            peer,
        })
    }
}

pub struct SubscriberPermit {
    _global: OwnedSemaphorePermit,
    admission: Arc<SubscriberAdmission>,
    peer: IpAddr,
}

impl Drop for SubscriberPermit {
    fn drop(&mut self) {
        let mut peers = self
            .admission
            .peers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(count) = peers.get_mut(&self.peer) {
            *count -= 1;
            if *count == 0 {
                peers.remove(&self.peer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use knot_runtime::ManualClock;
    use knot_types::UnixMicros;

    fn did() -> RepoDid {
        RepoDid::new("did:plc:aaaaaaaaaaaaaaaaaaaaaaaa").unwrap()
    }

    fn bounds(events: usize, bytes: usize) -> ReplayBounds {
        ReplayBounds::new(
            ReplayEvents::new(events).unwrap(),
            ReplayBytes::new(bytes).unwrap(),
        )
    }

    fn log(capacity: usize) -> EventLog<ManualClock> {
        EventLog::new(
            ManualClock::new(UnixMicros::new(1_700_000_000_000_000)),
            bounds(capacity, 1 << 20),
        )
    }

    fn replay(log: &EventLog<ManualClock>, after: EventCursor, limit: usize) -> Vec<Arc<Event>> {
        log.replay(after, bounds(limit, 1 << 30)).events
    }

    fn stamp(log: &EventLog<ManualClock>, frame_bytes: usize) -> EventCursor {
        let reservation = log.reserve();
        let cursor = reservation.cursor();
        reservation.fulfill_frame(&did(), bytes::Bytes::from(vec![0xa5u8; frame_bytes]));
        cursor
    }

    #[test]
    fn a_frozen_clock_still_yields_strictly_increasing_cursors() {
        let log = log(8);
        let cursors: Vec<_> = (0..3).map(|_| stamp(&log, 16)).collect();
        assert!(cursors.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn the_ring_evicts_the_oldest_event_past_capacity() {
        let log = log(2);
        let first = stamp(&log, 16);
        stamp(&log, 16);
        stamp(&log, 16);
        let replayed = replay(&log, EventCursor::START, 8);
        assert_eq!(replayed.len(), 2);
        assert!(replayed.iter().all(|event| event.created > first));
    }

    #[test]
    fn an_evicting_ring_names_the_cursors_whose_events_are_gone() {
        let log = log(2);
        let first = stamp(&log, 16);
        assert!(!log.lost_before(EventCursor::START));
        let second = stamp(&log, 16);
        let third = stamp(&log, 16);
        assert!(log.lost_before(EventCursor::START));
        assert!(
            !log.lost_before(first),
            "a consumer at the evicted cursor still has every event after it"
        );
        assert!(!log.lost_before(second));
        assert!(!log.lost_before(third));
        let fourth = stamp(&log, 16);
        assert!(
            log.lost_before(first),
            "the second eviction takes an event the first consumer still needs"
        );
        assert!(!log.lost_before(fourth));
    }

    #[test]
    fn a_boot_floor_loses_every_cursor_below_it_and_survives_a_lower_floor() {
        let floor = UnixMicros::new(1_700_000_000_000_000);
        let low = UnixMicros::new(1_600_000_000_000_000);
        let at_floor = EventCursor::of_micros(floor);
        let booted = log(8).with_boot_floor(floor);
        assert!(
            booted.lost_before(EventCursor::START)
                && booted.lost_before(EventCursor::new(at_floor.get() - 1)),
            "a just-booted ring can't replay an event from below its floor"
        );
        assert!(
            !booted.lost_before(at_floor),
            "the floor is the highest seq issued, so a cursor there didn't miss an event"
        );
        let unbooted = log(8).with_boot_floor(UnixMicros::new(0));
        assert!(
            !unbooted.lost_before(EventCursor::START),
            "a knot that hasn't issued an event hasn't evicted one either"
        );
        let lowered = booted.with_boot_floor(low);
        assert!(
            lowered.lost_before(EventCursor::of_micros(low)),
            "lowering the floor after boot doesn't bring back events from before it"
        );
        assert_eq!(
            lowered.last_issued(),
            floor,
            "the higher floor is still the highest seq issued"
        );
    }

    #[test]
    fn a_wide_event_evicts_by_bytes_long_before_the_ring_fills() {
        let log = EventLog::new(
            ManualClock::new(UnixMicros::new(1_700_000_000_000_000)),
            bounds(1_024, 64 * 1_024),
        );
        (0..16).for_each(|_| {
            stamp(&log, 8 * 1_024);
        });
        let replayed = replay(&log, EventCursor::START, 1_024);
        assert!(
            (1..16).contains(&replayed.len()),
            "the byte maximum evicts before the event maximum does: {}",
            replayed.len()
        );

        let one = EventLog::new(
            ManualClock::new(UnixMicros::new(1_700_000_000_000_000)),
            bounds(1_024, 1),
        );
        let only = stamp(&one, 8 * 1_024);
        assert_eq!(
            replay(&one, EventCursor::START, 8)
                .iter()
                .map(|event| event.created)
                .collect::<Vec<EventCursor>>(),
            vec![only],
            "the ring keeps the one event wider than the whole byte maximum"
        );
    }

    #[test]
    fn a_frame_event_replays_its_bytes_and_advances_the_head() {
        let log = log(8);
        let head = log.subscribe();
        let reservation = log.reserve();
        let seq = reservation.micros();
        reservation.fulfill_frame(&did(), bytes::Bytes::from_static(b"header-and-payload"));
        let replayed = replay(&log, EventCursor::START, 8);
        assert_eq!(replayed.len(), 1);
        assert_eq!(
            replayed[0].frame.as_ref(),
            b"header-and-payload",
            "the ring holds the frame bytes verbatim, not a re-encoding"
        );
        assert!(head.has_changed().unwrap());
        assert_eq!(replayed[0].created.get() as u64, seq.get() * 1_000);
    }

    #[test]
    fn replay_honors_the_cursor_and_the_limit() {
        let log = log(8);
        let cursors: Vec<_> = (0..4).map(|_| stamp(&log, 16)).collect();
        let after_second = replay(&log, cursors[1], 8);
        assert_eq!(
            after_second
                .iter()
                .map(|event| event.created)
                .collect::<Vec<_>>(),
            cursors[2..].to_vec()
        );
        assert_eq!(replay(&log, EventCursor::START, 2).len(), 2);
        assert!(replay(&log, cursors[3], 8).is_empty());
    }

    #[test]
    fn a_replay_batch_stops_at_the_byte_maximum_and_reports_whether_more_remains() {
        let log = EventLog::new(
            ManualClock::new(UnixMicros::new(1_700_000_000_000_000)),
            bounds(1_024, 1 << 20),
        );
        assert_eq!(
            log.replay(EventCursor::START, bounds(8, 1 << 20)).end,
            BatchEnd::CaughtUp,
            "an empty ring has nothing left to send"
        );
        let cursors: Vec<EventCursor> = (0..8).map(|_| stamp(&log, 8 * 1_024)).collect();

        let batch = log.replay(EventCursor::START, bounds(1_024, 16 * 1_024));
        assert!(
            (1..8).contains(&batch.events.len()),
            "the byte maximum stops the batch before the event maximum does: {}",
            batch.events.len()
        );
        assert_eq!(batch.end, BatchEnd::Bounded);

        let rest = log.replay(
            batch.events.last().expect("the batch is nonempty").created,
            bounds(1_024, 1 << 30),
        );
        assert_eq!(rest.end, BatchEnd::CaughtUp);
        assert_eq!(
            batch.events.len() + rest.events.len(),
            cursors.len(),
            "the two batches together are every event, with none repeated or skipped"
        );
        let head = log.replay(cursors[7], bounds(8, 1 << 20));
        assert!(head.events.is_empty() && head.end == BatchEnd::CaughtUp);

        let single = log.replay(EventCursor::START, bounds(1_024, 1));
        assert_eq!(
            single.events.len(),
            1,
            "an event wider than the whole batch maximum is sent alone"
        );
        assert_eq!(single.end, BatchEnd::Bounded);
    }

    #[test]
    fn a_subscriber_observes_the_head_advance() {
        let log = log(8);
        let mut head = log.subscribe();
        assert_eq!(*head.borrow_and_update(), EventCursor::START);
        let created = stamp(&log, 16);
        assert!(head.has_changed().unwrap());
        assert_eq!(*head.borrow_and_update(), created);
    }

    fn peer(last: u8) -> IpAddr {
        IpAddr::V4(std::net::Ipv4Addr::new(127, 0, 0, last))
    }

    #[test]
    fn admission_enforces_limits_and_prunes() {
        let global = Arc::new(SubscriberAdmission::new(
            GlobalSubscriberLimit::new(2),
            PerPeerSubscriberLimit::new(8),
        ));
        let first = global
            .try_admit(peer(1))
            .expect("first subscriber is admitted");
        let _second = global
            .try_admit(peer(2))
            .expect("second subscriber is admitted");
        assert!(
            global.try_admit(peer(3)).is_none(),
            "third subscriber is refused once the global limit is reached"
        );
        drop(first);
        assert!(
            global.try_admit(peer(3)).is_some(),
            "freeing global slot admits waiting subscriber"
        );

        let per_peer = Arc::new(SubscriberAdmission::new(
            GlobalSubscriberLimit::new(16),
            PerPeerSubscriberLimit::new(2),
        ));
        let _socket = per_peer
            .try_admit(peer(1))
            .expect("first socket is admitted");
        let second = per_peer
            .try_admit(peer(1))
            .expect("second socket is admitted");
        assert!(
            per_peer.try_admit(peer(1)).is_none(),
            "third socket from same peer is refused at the per-peer limit"
        );
        assert!(
            per_peer.try_admit(peer(2)).is_some(),
            "different peer keeps its own budget"
        );
        drop(second);
        assert!(
            per_peer.try_admit(peer(1)).is_some(),
            "freed per-peer slot is reusable"
        );

        let prune = Arc::new(SubscriberAdmission::new(
            GlobalSubscriberLimit::new(16),
            PerPeerSubscriberLimit::new(2),
        ));
        let permit = prune.try_admit(peer(1)).expect("admitted");
        drop(permit);
        assert!(
            prune
                .peers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty(),
            "peer map prunes peer once its last socket closes"
        );
    }

    fn cursors(log: &EventLog<ManualClock>) -> Vec<EventCursor> {
        replay(log, EventCursor::START, 64)
            .iter()
            .map(|event| event.created)
            .collect()
    }

    #[test]
    fn a_reservation_holds_back_later_events_until_it_is_fulfilled() {
        let log = log(8);
        let early = stamp(&log, 16);
        let reservation = log.reserve();
        let later = stamp(&log, 16);
        assert!(reservation.cursor() > early && reservation.cursor() < later);
        assert_eq!(
            cursors(&log),
            vec![early],
            "event published after reservation waits behind it"
        );
        let mid = reservation.cursor();
        reservation.fulfill_frame(&did(), bytes::Bytes::from_static(b"mid"));
        assert_eq!(
            cursors(&log),
            vec![early, mid, later],
            "fulfilling reservation releases it and event queued behind it, in cursor order"
        );
    }

    #[test]
    fn out_of_order_fulfillment_still_replays_in_cursor_order() {
        let log = log(8);
        let first = log.reserve();
        let second = log.reserve();
        let (c1, c2) = (first.cursor(), second.cursor());
        assert!(c1 < c2);
        second.fulfill_frame(&did(), bytes::Bytes::from_static(b"second"));
        assert!(
            cursors(&log).is_empty(),
            "later reservation stays hidden while earlier one is outstanding"
        );
        first.fulfill_frame(&did(), bytes::Bytes::from_static(b"first"));
        assert_eq!(
            cursors(&log),
            vec![c1, c2],
            "both surface in cursor order regardless of fulfillment order"
        );
    }

    #[test]
    fn a_dropped_reservation_unblocks_the_horizon_without_an_event() {
        let log = log(8);
        let reservation = log.reserve();
        let later = stamp(&log, 16);
        assert!(
            cursors(&log).is_empty(),
            "later event waits behind unfulfilled reservation"
        );
        drop(reservation);
        assert_eq!(
            cursors(&log),
            vec![later],
            "dropping reservation surfaces queued event and leaves no gap"
        );
    }

    #[test]
    fn the_head_holds_at_the_last_stable_event_until_a_reservation_is_fulfilled() {
        let log = log(8);
        let mut head = log.subscribe();
        let early = stamp(&log, 16);
        assert_eq!(*head.borrow_and_update(), early);
        let reservation = log.reserve();
        let later = stamp(&log, 16);
        assert_eq!(
            *head.borrow_and_update(),
            early,
            "head holds while lower-cursor reservation is pending"
        );
        reservation.fulfill_frame(&did(), bytes::Bytes::from_static(b"fulfilled"));
        assert_eq!(
            *head.borrow_and_update(),
            later,
            "fulfilling reservation advances head past released events"
        );
    }

    fn logged(dir: &std::path::Path, after: UnixMicros) -> Vec<(UnixMicros, Vec<u8>)> {
        let (mut reader, _) = LogReader::seek(dir, after).unwrap().unwrap();
        let mut seen = Vec::new();
        loop {
            let batch = reader.next_batch(2, 1 << 20).unwrap();
            if batch.is_empty() {
                return seen;
            }
            seen.extend(
                batch
                    .into_iter()
                    .map(|entry| (entry.seq, entry.frame.to_vec())),
            );
        }
    }

    #[test]
    fn the_frame_log_holds_stable_frames_in_seq_order_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let log = log(1).with_frame_log(dir.path()).unwrap();
        let first = log.reserve();
        let second = log.reserve();
        let (one, two) = (first.micros(), second.micros());
        second.fulfill_frame(&did(), bytes::Bytes::from_static(b"second"));
        assert!(
            LogReader::seek(dir.path(), UnixMicros::new(0))
                .unwrap()
                .is_none(),
            "held behind the first"
        );
        first.fulfill_frame(&did(), bytes::Bytes::from_static(b"first"));
        let third = stamp(&log, 3).micros();
        let all = vec![
            (one, b"first".to_vec()),
            (two, b"second".to_vec()),
            (third, vec![0xa5; 3]),
        ];
        assert_eq!(logged(dir.path(), UnixMicros::new(0)), all);
        assert_eq!(logged(dir.path(), one), all[1..].to_vec());

        drop(log);
        let reopened =
            super::EventLog::new(ManualClock::new(UnixMicros::new(1)), bounds(8, 1 << 20))
                .with_frame_log(dir.path())
                .unwrap();
        assert!(
            reopened.reserve().micros() > third,
            "seqs resume above the log"
        );
    }

    #[test]
    fn a_torn_tail_is_cut_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let log = log(8).with_frame_log(dir.path()).unwrap();
        let kept = stamp(&log, 4).micros();
        drop(log);
        let segment = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&segment)
            .unwrap();
        std::io::Write::write_all(&mut file, &[0, 0, 0, 40, 1, 2]).unwrap();
        drop(file);
        let log = super::EventLog::new(ManualClock::new(UnixMicros::new(1)), bounds(8, 1 << 20))
            .with_frame_log(dir.path())
            .unwrap();
        let next = stamp(&log, 2).micros();
        assert_eq!(
            logged(dir.path(), UnixMicros::new(0)),
            vec![(kept, vec![0xa5; 4]), (next, vec![0xa5; 2])]
        );
    }

    #[test]
    fn a_flipped_byte_fails_its_checksum_and_is_cut_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let log = log(8).with_frame_log(dir.path()).unwrap();
        let kept = stamp(&log, 4).micros();
        stamp(&log, 4);
        drop(log);
        let segment = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut bytes = std::fs::read(&segment).unwrap();
        *bytes.last_mut().unwrap() ^= 0xff;
        std::fs::write(&segment, bytes).unwrap();
        let (mut reader, _) = LogReader::seek(dir.path(), UnixMicros::new(0))
            .unwrap()
            .unwrap();
        assert_eq!(
            reader
                .next_batch(8, 1 << 20)
                .err()
                .map(|error| error.kind()),
            Some(std::io::ErrorKind::InvalidData),
            "a reader refuses a frame whose bytes changed"
        );
        let log = super::EventLog::new(ManualClock::new(UnixMicros::new(1)), bounds(8, 1 << 20))
            .with_frame_log(dir.path())
            .unwrap();
        let next = stamp(&log, 2).micros();
        assert_eq!(
            logged(dir.path(), UnixMicros::new(0)),
            vec![(kept, vec![0xa5; 4]), (next, vec![0xa5; 2])]
        );
    }

    #[test]
    fn a_durable_ring_names_evicted_cursors_lost_while_the_frame_log_keeps_them() {
        let dir = tempfile::tempdir().unwrap();
        let log = log(1).with_frame_log(dir.path()).unwrap();
        let first = stamp(&log, 4);
        stamp(&log, 4);
        stamp(&log, 4);
        assert!(log.lost_before(first));
        assert_eq!(logged(dir.path(), UnixMicros::new(0)).len(), 3);
    }

    #[test]
    fn a_frame_that_wont_persist_is_lost_and_doesnt_hold_back_later_ones() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = log(8).with_frame_log(dir.path()).unwrap();
        let mut head = log.subscribe();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let dropped = stamp(&log, 4);
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            log.lost_before(EventCursor::START),
            "a frame that never reached the log is lost"
        );
        assert!(!log.lost_before(dropped));
        assert!(
            cursors(&log).is_empty(),
            "a frame that never reached the log never becomes visible"
        );
        assert_eq!(*head.borrow_and_update(), dropped);
        let kept = stamp(&log, 4);
        assert_eq!(cursors(&log), vec![kept]);
        assert_eq!(
            logged(dir.path(), UnixMicros::new(0))
                .into_iter()
                .map(|(seq, _)| seq)
                .collect::<Vec<_>>(),
            vec![kept.micros()]
        );
    }
}
