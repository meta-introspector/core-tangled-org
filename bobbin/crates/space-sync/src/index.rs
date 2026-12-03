use std::any::Any;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use bobbin_edge_index::{ParsedCid, RecordOutcome, Settlement, Settlements, Watch};
use bobbin_languages::{LiveIndex, RepoHeads, default_branch_head, rank_languages};
use bobbin_resolver::MiniDoc;
use bobbin_runtime::{Clock, SystemClock};
use bobbin_types::{
    ids::nsid_static,
    org_tangled::git::refs::{Refs, RefsRecord},
    record::RecordBody,
};
use chrono::{DateTime, Utc};
use gix_hash::ObjectId;
use jacquard_common::DefaultStr;
use jacquard_common::IntoStatic;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::AtUri;
use jacquard_common::types::tid::Tid;
use jacquard_common::xrpc::XrpcResp as _;
use parking_lot::{Mutex, RwLock};
use tokio::sync::Notify;
use tokio::time::Instant;
use url::Url;

use crate::served::{self, admit};

pub(crate) const MAX_RECORDS_PER_SPACE: usize = 10_000;
const MAX_RECORDS_TOTAL: usize = 100_000;
const BOOTSTRAP_NOTICE_WINDOW: Duration = Duration::from_secs(10);
pub(crate) const MEMBERSHIP: [&str; 2] = [
    "org.tangled.repo.manifest",
    "org.tangled.graph.collaborator",
];

pub type LanguageSizes = Arc<[(SmolStr, i64)]>;

/// what a viewer may know of a repo, read under one lock so membership and home agree
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    Public,
    /// a member of a private repo, with the knot its did doc names
    Member {
        home: Url,
        doc: Option<Arc<MiniDoc>>,
        languages: Option<LanguageSizes>,
    },
    Refused,
}

#[derive(Clone, Debug)]
pub enum PrivateHit {
    Serve(Arc<RecordBody>),
    Deny,
    Missing,
}

pub struct PrivateFork {
    pub repo: Did<DefaultStr>,
    pub owner: Did<DefaultStr>,
}

type Derived = Arc<OnceLock<Arc<dyn Any + Send + Sync>>>;

pub type Claims = Vec<(Did<DefaultStr>, (Did<DefaultStr>, String))>;

type RecordTier = HashMap<Rkey<DefaultStr>, Arc<RecordBody>>;

#[derive(Debug)]
struct PrivateRecords {
    by_collection: BTreeMap<Nsid<DefaultStr>, RecordTier>,
    count: usize,
    slots: Arc<AtomicUsize>,
}

#[derive(Debug)]
pub struct RecordLimit;

impl PrivateRecords {
    fn new(slots: Arc<AtomicUsize>) -> Self {
        Self {
            by_collection: BTreeMap::new(),
            count: 0,
            slots,
        }
    }

    fn insert(
        &mut self,
        collection: Nsid<DefaultStr>,
        rkey: Rkey<DefaultStr>,
        body: Arc<RecordBody>,
    ) -> Result<(), RecordLimit> {
        if let Some(current) = self
            .by_collection
            .get_mut(&collection)
            .and_then(|tier| tier.get_mut(&rkey))
        {
            *current = body;
            return Ok(());
        }
        if self.count >= MAX_RECORDS_PER_SPACE {
            return Err(RecordLimit);
        }
        self.slots
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                left.checked_sub(1)
            })
            .map_err(|_| RecordLimit)?;
        self.count += 1;
        self.by_collection
            .entry(collection)
            .or_default()
            .insert(rkey, body);
        Ok(())
    }

    fn remove(&mut self, collection: &Nsid<DefaultStr>, rkey: &Rkey<DefaultStr>) {
        if let Some(tier) = self.by_collection.get_mut(collection)
            && tier.remove(rkey).is_some()
        {
            self.count -= 1;
            self.slots.fetch_add(1, Ordering::Relaxed);
            if tier.is_empty() {
                self.by_collection.remove(collection);
            }
        }
    }
}

impl Drop for PrivateRecords {
    fn drop(&mut self) {
        self.slots.fetch_add(self.count, Ordering::Relaxed);
    }
}

#[derive(Debug)]
struct PrivateSpace {
    repo: Did<DefaultStr>,
    origin: Url,
    doc: Option<Arc<MiniDoc>>,
    head: Option<ObjectId>,
    languages: Option<LanguageSizes>,
    expires_at: Option<DateTime<Utc>>,
    watermark: Option<Tid>,
    records: PrivateRecords,
    collaborators: BTreeSet<Did<DefaultStr>>,
    owner: Option<Did<DefaultStr>>,
    slug: Option<String>,
    fork_source: Option<Did<DefaultStr>>,
    claimed: Option<(Did<DefaultStr>, String)>,
    listed: BTreeSet<Did<DefaultStr>>,
    derived: Derived,
    noticed: u64,
    synced: u64,
    awaiting: Option<Tid>,
    /// gone spaces are not waited on. they stay locked until the worker drops them
    gone: bool,
    /// notices may be lost, so not even a pull settles it
    deaf: bool,
    synced_at: Option<Instant>,
    held: Vec<Settlement>,
}

impl PrivateSpace {
    fn new(
        repo: Did<DefaultStr>,
        origin: Url,
        expires_at: Option<DateTime<Utc>>,
        slots: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            repo,
            origin,
            doc: None,
            head: None,
            languages: None,
            expires_at,
            watermark: None,
            records: PrivateRecords::new(slots),
            collaborators: BTreeSet::new(),
            owner: None,
            slug: None,
            fork_source: None,
            claimed: None,
            listed: BTreeSet::new(),
            derived: Derived::default(),
            noticed: 0,
            synced: 0,
            awaiting: None,
            gone: false,
            deaf: false,
            synced_at: None,
            held: Vec::new(),
        }
    }

    // letting a viewer in marks the request, and a marked request is answered no-store
    fn member(&self, viewer: Option<&Did<DefaultStr>>, now: DateTime<Utc>) -> Option<Member<'_>> {
        if let Some(viewer) = viewer.filter(|_| self.updating(viewer, now)) {
            served::updating(&self.repo, viewer);
        }
        (self.readable(viewer, now) && admit()).then_some(Member(self))
    }

    /// a permitted viewer waits out a pending roster change, except on a gone space
    fn updating(&self, viewer: Option<&Did<DefaultStr>>, now: DateTime<Utc>) -> bool {
        self.may_wait(viewer, now) && !self.settled() && !self.gone
    }

    fn readable(&self, viewer: Option<&Did<DefaultStr>>, now: DateTime<Utc>) -> bool {
        self.may_wait(viewer, now) && self.settled()
    }

    /// rights as the index last read them. a pending change can still take them away
    fn may_wait(&self, viewer: Option<&Did<DefaultStr>>, now: DateTime<Utc>) -> bool {
        let permitted = match viewer.zip(self.owner.as_ref()) {
            Some((viewer, owner)) if viewer == owner => true,
            Some((viewer, _)) => self.collaborators.contains(viewer),
            None => false,
        };
        let live = self.expires_at.is_none_or(|expiry| expiry > now);
        permitted && live && self.claimed()
    }

    fn settled(&self) -> bool {
        !self.deaf && self.pulled()
    }

    // a roster change might be a removal. nobody reads until a pull gets past it
    fn pulled(&self) -> bool {
        self.watermark.is_some()
            && self.noticed == self.synced
            && self.awaiting.as_ref().is_none_or(|rev| self.read_past(rev))
    }

    fn read_past(&self, rev: &Tid) -> bool {
        self.watermark
            .as_ref()
            .is_some_and(|watermark| !watermark.older_than(rev))
    }

    fn release_held(&mut self, settlements: &Settlements, settled: &Notify) {
        if self.settled() {
            self.gone = false;
            self.held
                .drain(..)
                .for_each(|settlement| settlements.settle(settlement));
            settled.notify_waiters();
        }
    }

    fn settle(&mut self, settlements: &Settlements, settlement: Settlement) {
        match self.settled() {
            true => settlements.settle(settlement),
            false => self.held.push(settlement),
        }
    }

    // a knot's manifest can list anyone as owner without their consent
    fn claimed(&self) -> bool {
        match (&self.claimed, &self.owner, &self.slug) {
            (Some((owner, slug)), Some(manifest_owner), Some(manifest_slug)) => {
                owner == manifest_owner && slug == manifest_slug
            }
            _ => false,
        }
    }

    fn members(&self) -> BTreeSet<Did<DefaultStr>> {
        if !self.claimed() {
            return BTreeSet::new();
        }
        self.owner
            .iter()
            .chain(&self.collaborators)
            .cloned()
            .collect()
    }

    // clear on mismatch or changing the manifest back would reuse a stale claim
    fn forget_stale_claim(&mut self) {
        if !self.claimed() {
            self.claimed = None;
        }
    }

    fn claim(&mut self, owner: Did<DefaultStr>, slug: String) {
        if self.owner.as_ref() == Some(&owner) && self.slug.as_ref() == Some(&slug) {
            self.claimed = Some((owner, slug));
        }
    }

    fn unclaimed(&self) -> Option<(Did<DefaultStr>, String)> {
        if self.claimed() {
            return None;
        }
        self.owner.clone().zip(self.slug.clone())
    }

    fn derive(&mut self, collection: &Nsid<DefaultStr>, rkey: &Rkey<DefaultStr>, value: &[u8]) {
        if is_manifest(collection, rkey) {
            if let Ok(fields) = serde_json::from_slice::<serde_json::Value>(value) {
                self.owner = fields["declaration"]["owner"]
                    .as_str()
                    .and_then(|owner| Did::new_owned(owner).ok());
                self.slug = fields["declaration"]["name"]
                    .as_str()
                    .map(str::to_ascii_lowercase);
                let source = &fields["source"];
                self.fork_source = if source["$type"] == "org.tangled.repo.defs#sourceTangled" {
                    source["did"]
                        .as_str()
                        .and_then(|did| Did::new_owned(did).ok())
                } else {
                    None
                };
                self.forget_stale_claim();
            }
        } else if collection == &nsid_static("org.tangled.graph.collaborator")
            && let Some(collaborator) = Did::new_owned(rkey.as_ref()).ok()
        {
            self.collaborators.insert(collaborator);
        }
    }

    fn underive(&mut self, collection: &Nsid<DefaultStr>, rkey: &Rkey<DefaultStr>) {
        if is_manifest(collection, rkey) {
            self.owner = None;
            self.slug = None;
            self.fork_source = None;
            self.claimed = None;
        } else if collection == &nsid_static("org.tangled.graph.collaborator")
            && let Some(collaborator) = Did::new_owned(rkey.as_ref()).ok()
        {
            self.collaborators.remove(&collaborator);
        }
    }
}

fn is_refs(collection: &Nsid<DefaultStr>, rkey: &Rkey<DefaultStr>) -> bool {
    collection == &nsid_static(RefsRecord::NSID) && rkey.as_ref() == "self"
}

fn is_manifest(collection: &Nsid<DefaultStr>, rkey: &Rkey<DefaultStr>) -> bool {
    collection == &nsid_static("org.tangled.repo.manifest") && rkey.as_ref() == "self"
}

struct Member<'a>(&'a PrivateSpace);

impl<'a> Member<'a> {
    fn record(
        &self,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) -> Option<&'a Arc<RecordBody>> {
        self.0.records.by_collection.get(collection)?.get(rkey)
    }

    fn collection(
        &self,
        collection: &Nsid<DefaultStr>,
    ) -> Option<&'a HashMap<Rkey<DefaultStr>, Arc<RecordBody>>> {
        self.0.records.by_collection.get(collection)
    }

    fn records(&self) -> impl Iterator<Item = &'a Arc<RecordBody>> + use<'a> {
        self.0
            .records
            .by_collection
            .values()
            .flat_map(HashMap::values)
    }

    fn derived(&self) -> &'a Derived {
        &self.0.derived
    }
}

pub struct PrivateIndex {
    // leases expire on this clock. reads stop at expiry even before the sweep drops the space
    clock: Arc<dyn Clock>,
    spaces: RwLock<HashMap<Did<DefaultStr>, PrivateSpace>>,
    record_slots: Arc<AtomicUsize>,
    heads: OnceLock<RepoHeads>,
    by_member: RwLock<HashMap<Did<DefaultStr>, BTreeSet<Did<DefaultStr>>>>,
    /// keeps a deleted member from coming back on the next membership write
    deleted: RwLock<HashSet<Did<DefaultStr>>>,
    /// separate from the shared `Settlements` because non-members watch it
    settlements: Arc<Settlements>,
    settled: Notify,
    bootstrap_deadlines: Mutex<BTreeMap<Instant, usize>>,
    deaf: AtomicBool,
}

pub(crate) struct BootstrapPending {
    index: Arc<PrivateIndex>,
    deadline: Instant,
}

impl Drop for BootstrapPending {
    fn drop(&mut self) {
        let wake = {
            let mut deadlines = self.index.bootstrap_deadlines.lock();
            let latest = deadlines.last_key_value().map(|(&deadline, _)| deadline);
            let count = deadlines
                .get_mut(&self.deadline)
                .expect("pending bootstrap has a deadline");
            *count -= 1;
            if *count != 0 {
                return;
            }
            deadlines.remove(&self.deadline);
            latest == Some(self.deadline)
        };
        if wake {
            self.index.settled.notify_waiters();
        }
    }
}

impl Default for PrivateIndex {
    fn default() -> Self {
        Self::with_clock(Arc::new(SystemClock::new()))
    }
}

impl PrivateIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            spaces: RwLock::default(),
            record_slots: Arc::new(AtomicUsize::new(MAX_RECORDS_TOTAL)),
            heads: OnceLock::new(),
            by_member: RwLock::default(),
            deleted: RwLock::default(),
            settlements: Arc::default(),
            settled: Notify::new(),
            bootstrap_deadlines: Mutex::default(),
            deaf: AtomicBool::new(false),
        }
    }

    fn now(&self) -> DateTime<Utc> {
        DateTime::from_timestamp_micros(self.clock.now_unix_micros().raw() as i64)
            .expect("unix micros should fit into a datetime")
    }

    pub(crate) fn enable_languages(&self) {
        self.heads.get_or_init(RepoHeads::new);
    }

    pub(crate) fn language_heads(&self) -> Option<&RepoHeads> {
        self.heads.get()
    }

    pub(crate) fn language_rows(&self) -> impl LiveIndex + '_ {
        LanguageRows(self)
    }

    fn set_head(&self, space: &mut PrivateSpace, head: Option<ObjectId>) {
        if let Some(heads) = self.heads.get()
            && space.head != head
        {
            space.head = head;
            space.languages = None;
            heads.observe(space.repo.clone(), head);
        }
    }

    pub(crate) fn bootstrap_pending(self: &Arc<Self>) -> Arc<BootstrapPending> {
        let deadline = self.clock.now_instant() + BOOTSTRAP_NOTICE_WINDOW;
        *self.bootstrap_deadlines.lock().entry(deadline).or_default() += 1;
        Arc::new(BootstrapPending {
            index: Arc::clone(self),
            deadline,
        })
    }

    fn bootstrap_deadline(&self) -> Option<Instant> {
        let (&deadline, _) = self.bootstrap_deadlines.lock().last_key_value()?;
        (deadline > self.clock.now_instant()).then_some(deadline)
    }

    pub fn reader(self: &Arc<Self>) -> PrivateReader {
        PrivateReader(Arc::clone(self))
    }

    pub fn contains(&self, repo: &Did<DefaultStr>) -> bool {
        self.spaces.read().contains_key(repo)
    }

    pub fn permits(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        let now = self.now();
        self.spaces
            .read()
            .get(repo)
            .is_some_and(|space| space.member(viewer, now).is_some())
    }

    pub fn resolve(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) -> Option<PrivateHit> {
        let now = self.now();
        let spaces = self.spaces.read();
        let Some(member) = spaces.get(repo)?.member(viewer, now) else {
            return Some(PrivateHit::Deny);
        };
        Some(
            member
                .record(collection, rkey)
                .map(|body| PrivateHit::Serve(Arc::clone(body)))
                .unwrap_or(PrivateHit::Missing),
        )
    }

    pub fn repo_by_name(
        &self,
        owner: &Did<DefaultStr>,
        slug: &str,
        viewer: Option<&Did<DefaultStr>>,
    ) -> Option<Did<DefaultStr>> {
        let now = self.now();
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| {
                space.owner.as_ref() == Some(owner) && space.slug.as_deref() == Some(slug)
            })
            .find(|(_, space)| space.member(viewer, now).is_some())
            .map(|(repo, _)| repo)
            .cloned()
    }

    pub fn records(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        collection: &Nsid<DefaultStr>,
    ) -> Option<Vec<Arc<RecordBody>>> {
        let now = self.now();
        let spaces = self.spaces.read();
        let member = spaces.get(repo)?.member(viewer, now)?;
        Some(
            member
                .collection(collection)
                .map(|tier| {
                    let mut rows: Vec<(&Rkey<DefaultStr>, &Arc<RecordBody>)> =
                        tier.iter().collect();
                    rows.sort_by(|(left, _), (right, _)| right.as_ref().cmp(left.as_ref()));
                    rows.into_iter().map(|(_, body)| Arc::clone(body)).collect()
                })
                .unwrap_or_default(),
        )
    }

    pub fn derived<T: Any + Send + Sync>(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        build: impl FnOnce(Vec<Arc<RecordBody>>) -> T,
    ) -> Option<Arc<T>> {
        let now = self.now();
        let (slot, records) = {
            let spaces = self.spaces.read();
            let member = spaces.get(repo)?.member(viewer, now)?;
            let records = match member.derived().get() {
                Some(_) => Vec::new(),
                None => member.records().cloned().collect(),
            };
            (Arc::clone(member.derived()), records)
        };
        let made = slot.get_or_init(|| Arc::new(build(records)));
        Some(
            Arc::clone(made)
                .downcast()
                .expect("a space's records only ever derive one type"),
        )
    }

    /// a viewer without rights gets no watch. rights can also end while it waits, and
    /// [`PrivateReader::settles`] has to be asked once the record lands
    pub fn watch(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        uri: &AtUri<DefaultStr>,
        cid: Option<ParsedCid>,
    ) -> Option<Watch> {
        let now = self.now();
        let collection = uri.collection().map(Nsid::into_static)?;
        let rkey = uri.rkey().map(|r| r.convert::<DefaultStr>())?;
        let held = {
            let spaces = self.spaces.read();
            let space = spaces
                .get(repo)
                .filter(|space| space.may_wait(viewer, now))?;
            Member(space)
                .record(&collection, &rkey)
                .and_then(|body| body.cid.to_ipld().ok())
                .map(ParsedCid::from)
                .filter(|held| cid.is_none_or(|want| *held == want))
        };
        Some(match held {
            Some(held) => Watch::Settled(Settlement {
                source: uri.clone(),
                cid: Some(held),
                outcome: RecordOutcome::Indexed,
            }),
            // writes in the unlocked gap still hit because `Settlements` buffers recent ones
            None => self.settlements.watch(uri, cid),
        })
    }

    pub(crate) fn notice_base(
        &self,
        repo: &Did<DefaultStr>,
        origin: &Url,
        prev_rev: &Tid,
    ) -> Option<u64> {
        let now = self.now();
        let spaces = self.spaces.read();
        let space = spaces.get(repo)?;
        (!space.gone
            && &space.origin == origin
            && space.noticed == space.synced
            && space.expires_at.is_none_or(|expiry| now < expiry)
            && space.watermark.as_ref() == Some(prev_rev))
        .then_some(space.noticed)
    }

    pub fn watermark(&self, repo: &Did<DefaultStr>) -> Option<Tid> {
        self.spaces
            .read()
            .get(repo)
            .and_then(|s| s.watermark.clone())
    }

    pub fn unclaimed(&self) -> Vec<Did<DefaultStr>> {
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| space.unclaimed().is_some())
            .map(|(repo, _)| repo.clone())
            .collect()
    }

    pub fn unclaimed_manifest(&self, repo: &Did<DefaultStr>) -> Option<(Did<DefaultStr>, String)> {
        self.spaces.read().get(repo)?.unclaimed()
    }

    pub fn owned_by(
        &self,
        viewer: &Did<DefaultStr>,
        owner: &Did<DefaultStr>,
    ) -> Vec<Did<DefaultStr>> {
        self.member_repos(viewer, |repo, space| {
            (space.owner.as_ref() == Some(owner)).then_some(repo)
        })
    }

    pub fn shared_with(
        &self,
        viewer: &Did<DefaultStr>,
        subject: &Did<DefaultStr>,
    ) -> Vec<Did<DefaultStr>> {
        self.member_repos(viewer, |repo, space| {
            space.collaborators.contains(subject).then_some(repo)
        })
    }

    fn forks_of(&self, viewer: &Did<DefaultStr>, source: &Did<DefaultStr>) -> Vec<PrivateFork> {
        self.member_repos(viewer, |repo, space| {
            if space.fork_source.as_ref() != Some(source) {
                return None;
            }
            Some(PrivateFork {
                repo,
                owner: space.owner.clone()?,
            })
        })
    }

    fn member_repos<T>(
        &self,
        viewer: &Did<DefaultStr>,
        select: impl Fn(Did<DefaultStr>, &PrivateSpace) -> Option<T>,
    ) -> Vec<T> {
        let now = self.now();
        let Some(repos) = self.by_member.read().get(viewer).cloned() else {
            return Vec::new();
        };
        let spaces = self.spaces.read();
        repos
            .into_iter()
            .filter_map(|repo| {
                let space = spaces.get(&repo)?;
                let selected = select(repo, space)?;
                space.member(Some(viewer), now)?;
                Some(selected)
            })
            .collect()
    }

    fn unlist(&self, repo: &Did<DefaultStr>, space: &mut PrivateSpace) {
        space.claimed = None;
        self.relist(repo, space);
    }

    fn relist(&self, repo: &Did<DefaultStr>, space: &mut PrivateSpace) {
        let members = space.members();
        let mut by_member = self.by_member.write();
        for gone in space.listed.difference(&members) {
            let emptied = by_member.get_mut(gone).is_some_and(|repos| {
                repos.remove(repo);
                repos.is_empty()
            });
            if emptied {
                by_member.remove(gone);
            }
        }
        for added in members.difference(&space.listed) {
            by_member
                .entry(added.clone())
                .or_default()
                .insert(repo.clone());
        }
        space.listed = members;
    }

    // a declaration is for one repo, so proving one claim drops any other on its name
    pub fn claim(&self, repo: &Did<DefaultStr>, owner: Did<DefaultStr>, slug: String) {
        let mut spaces = self.spaces.write();
        let name = (owner, slug);
        for (other, space) in spaces.iter_mut() {
            if other != repo && space.claimed.as_ref() == Some(&name) {
                self.unlist(other, space);
            }
        }
        if let Some(space) = spaces.get_mut(repo) {
            space.claim(name.0, name.1);
            self.relist(repo, space);
        }
    }

    pub fn claimed(&self) -> Claims {
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| space.claimed())
            .filter_map(|(repo, space)| Some((repo.clone(), space.claimed.clone()?)))
            .collect()
    }

    pub fn unclaim(&self, repo: &Did<DefaultStr>, name: &(Did<DefaultStr>, String)) {
        if let Some(space) = self.spaces.write().get_mut(repo)
            && space.claimed.as_ref() == Some(name)
        {
            self.unlist(repo, space);
        }
    }

    pub fn set_watermark(&self, repo: &Did<DefaultStr>, rev: Tid) {
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.watermark = Some(rev);
            space.release_held(&self.settlements, &self.settled);
        }
    }

    pub fn note_space(
        &self,
        origin: Url,
        repo: &Did<DefaultStr>,
        expires_at: Option<DateTime<Utc>>,
    ) {
        self.remember_space(origin, repo, expires_at, None);
    }

    pub fn note_verified_space(
        &self,
        origin: Url,
        doc: MiniDoc,
        expires_at: Option<DateTime<Utc>>,
    ) {
        let repo = doc.did.clone();
        self.remember_space(origin, &repo, expires_at, Some(doc));
    }

    fn remember_space(
        &self,
        origin: Url,
        repo: &Did<DefaultStr>,
        expires_at: Option<DateTime<Utc>>,
        doc: Option<MiniDoc>,
    ) {
        let mut spaces = self.spaces.write();
        let space = spaces.entry(repo.clone()).or_insert_with(|| PrivateSpace {
            deaf: self.deaf.load(Ordering::Relaxed),
            ..PrivateSpace::new(
                repo.clone(),
                origin.clone(),
                expires_at,
                self.record_slots.clone(),
            )
        });
        if doc.is_some() || space.origin != origin {
            space.doc = doc.map(Arc::new);
        }
        space.origin = origin;
        space.expires_at = expires_at;
    }

    pub(crate) fn refresh_document(&self, home: &Url, doc: MiniDoc) {
        if let Some(space) = self.spaces.write().get_mut(&doc.did)
            && &space.origin == home
        {
            space.doc = Some(Arc::new(doc));
        }
    }

    pub fn put_record(&self, repo: &Did<DefaultStr>, body: RecordBody) -> Result<(), RecordLimit> {
        let head = self.refs_head(&body);
        if let Some(space) = self.spaces.write().get_mut(repo) {
            if self.store_record(space, body)? {
                self.refresh_members(repo, space);
            }
            if let Some(head) = head {
                self.set_head(space, head);
            }
        }
        Ok(())
    }

    fn refs_head(&self, body: &RecordBody) -> Option<Option<ObjectId>> {
        self.heads.get()?;
        is_refs(
            &body.uri.collection()?.into_static(),
            &body.uri.rkey()?.convert::<DefaultStr>(),
        )
        .then(|| {
            serde_json::from_slice::<Refs<DefaultStr>>(&body.value)
                .ok()
                .and_then(|refs| default_branch_head(refs.default_branch.as_str(), &refs.refs))
        })
    }

    fn store_record(
        &self,
        space: &mut PrivateSpace,
        body: RecordBody,
    ) -> Result<bool, RecordLimit> {
        let Some(collection) = body.uri.collection().map(Nsid::into_static) else {
            return Ok(false);
        };
        let Some(rkey) = body.uri.rkey().map(|r| r.convert::<DefaultStr>()) else {
            return Ok(false);
        };
        let settlement = Settlement {
            source: body.uri.clone(),
            cid: body.cid.to_ipld().ok().map(ParsedCid::from),
            outcome: RecordOutcome::Indexed,
        };
        let body = Arc::new(body);
        space
            .records
            .insert(collection.clone(), rkey.clone(), Arc::clone(&body))?;
        space.derive(&collection, &rkey, &body.value);
        space.derived = Derived::default();
        space.settle(&self.settlements, settlement);
        Ok(MEMBERSHIP.contains(&collection.as_str()))
    }

    fn refresh_members(&self, repo: &Did<DefaultStr>, space: &mut PrivateSpace) {
        let deleted = self.deleted.read();
        space
            .collaborators
            .retain(|member| !deleted.contains(member));
        self.relist(repo, space);
    }

    pub fn delete_record(
        &self,
        repo: &Did<DefaultStr>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) {
        let source = AtUri::<DefaultStr>::from_parts_owned(repo, collection, rkey);
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.underive(collection, rkey);
            space.derived = Derived::default();
            space.records.remove(collection, rkey);
            if is_refs(collection, rkey) {
                self.set_head(space, None);
            }
            if MEMBERSHIP.contains(&collection.as_str()) {
                self.relist(repo, space);
            }
            if let Ok(source) = source {
                let settlement = Settlement {
                    source,
                    cid: None,
                    outcome: RecordOutcome::Deleted,
                };
                space.settle(&self.settlements, settlement);
            }
        }
    }

    /// a change to who may read, made at `rev`. with no rev, a sync has to start after this
    /// call and land first
    pub fn notice(&self, repos: &[Did<DefaultStr>], rev: Option<&Tid>) {
        let mut spaces = self.spaces.write();
        for repo in repos {
            let Some(space) = spaces.get_mut(repo) else {
                continue;
            };
            match rev {
                Some(rev) if space.read_past(rev) => {}
                Some(rev) => {
                    if space
                        .awaiting
                        .as_ref()
                        .is_none_or(|awaiting| awaiting.older_than(rev))
                    {
                        space.awaiting = Some(rev.clone());
                    }
                }
                None => space.noticed += 1,
            }
        }
    }

    /// locks these spaces for everyone until they're dropped
    pub fn gone(&self, repos: &[Did<DefaultStr>]) {
        let mut spaces = self.spaces.write();
        for repo in repos {
            if let Some(space) = spaces.get_mut(repo) {
                space.noticed += 1;
                space.gone = true;
            }
        }
        self.settled.notify_waiters();
    }

    /// get this before a sync starts, then pass it to `caught_up` once the sync lands
    pub fn noticed(&self, repo: &Did<DefaultStr>) -> u64 {
        self.spaces
            .read()
            .get(repo)
            .map_or(0, |space| space.noticed)
    }

    pub fn caught_up(&self, repo: &Did<DefaultStr>, noticed: u64) {
        let now = self.clock.now_instant();
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.synced = space.synced.max(noticed);
            space.synced_at = Some(now);
            space.release_held(&self.settlements, &self.settled);
        }
    }

    pub(crate) fn lease_expired(&self, repo: &Did<DefaultStr>) -> bool {
        let now = self.now();
        self.spaces
            .read()
            .get(repo)
            .and_then(|space| space.expires_at)
            .is_some_and(|expiry| expiry <= now)
    }

    pub(crate) fn due_for_sync(&self, interval: Duration) -> Vec<Did<DefaultStr>> {
        let now = self.clock.now_instant();
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| space.synced_at.is_none_or(|at| at + interval <= now))
            .map(|(repo, _)| repo.clone())
            .collect()
    }

    /// no space settles until `hear_again`, because notices may be lost meanwhile
    pub fn deafen(&self) {
        let mut spaces = self.spaces.write();
        self.deaf.store(true, Ordering::Relaxed);
        spaces.values_mut().for_each(|space| space.deaf = true);
    }

    /// missed notices are only found by a pull that starts after this
    pub fn hear_again(&self) -> Vec<Did<DefaultStr>> {
        let mut spaces = self.spaces.write();
        self.deaf.store(false, Ordering::Relaxed);
        spaces
            .iter_mut()
            .map(|(repo, space)| {
                space.deaf = false;
                space.noticed += 1;
                repo.clone()
            })
            .collect()
    }

    /// spaces that still need a pull. a deaf space alone doesn't count
    pub fn unsettled(&self) -> Vec<Did<DefaultStr>> {
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| !space.pulled())
            .map(|(repo, _)| repo.clone())
            .collect()
    }

    pub fn drop_space(&self, repo: &Did<DefaultStr>) {
        if let Some(mut space) = self.spaces.write().remove(repo) {
            self.set_head(&mut space, None);
            self.unlist(repo, &mut space);
        }
        self.settled.notify_waiters();
    }

    pub fn origin(&self, repo: &Did<DefaultStr>) -> Option<Url> {
        self.spaces
            .read()
            .get(repo)
            .map(|space| space.origin.clone())
    }

    pub fn expired(&self, now: DateTime<Utc>) -> Vec<(Did<DefaultStr>, Url, DateTime<Utc>)> {
        self.spaces
            .read()
            .iter()
            .filter_map(|(repo, space)| {
                let expiry = space.expires_at.filter(|expiry| *expiry <= now)?;
                Some((repo.clone(), space.origin.clone(), expiry))
            })
            .collect()
    }

    pub fn sweep_expired(&self, now: DateTime<Utc>) -> Vec<Did<DefaultStr>> {
        let mut spaces = self.spaces.write();
        let expired: Vec<Did<DefaultStr>> = spaces
            .iter()
            .filter(|(_, space)| space.expires_at.is_some_and(|expiry| expiry <= now))
            .map(|(repo, _)| repo.clone())
            .collect();
        for repo in &expired {
            if let Some(mut space) = spaces.remove(repo) {
                self.set_head(&mut space, None);
                self.unlist(repo, &mut space);
            }
        }
        expired
    }

    /// in spaces they don't own only the membership goes, not the records
    pub fn account_deleted(&self, did: &Did<DefaultStr>) {
        let mut spaces = self.spaces.write();
        let mut listed = false;
        spaces.retain(|repo, space| {
            if space.owner.as_ref() == Some(did) {
                self.set_head(space, None);
                self.unlist(repo, space);
                return false;
            }
            if space.collaborators.remove(did) {
                listed = true;
                self.relist(repo, space);
            }
            true
        });
        if listed {
            self.deleted.write().insert(did.clone());
        }
        self.settled.notify_waiters();
    }

    pub(crate) fn begin_bootstrap(&self, repo: &Did<DefaultStr>) {
        if let Some(space) = self.spaces.write().get_mut(repo) {
            space.watermark = None;
            self.set_head(space, None);
        }
    }

    pub(crate) fn replace_roster(
        &self,
        repo: &Did<DefaultStr>,
        records: Vec<RecordBody>,
        deleted: &[Did<DefaultStr>],
    ) -> Result<(), RecordLimit> {
        if let Some(space) = self.spaces.write().get_mut(repo) {
            let claim = space.claimed.take();
            space.records = PrivateRecords::new(self.record_slots.clone());
            space.collaborators.clear();
            space.owner = None;
            space.slug = None;
            space.fork_source = None;
            space.held.clear();
            space.watermark = None;
            space.derived = Derived::default();
            let stored = records
                .into_iter()
                .try_for_each(|body| self.store_record(space, body).map(|_| ()));
            if stored.is_ok()
                && let Some((owner, slug)) = claim
            {
                space.claim(owner, slug);
            }
            self.deleted.write().extend(deleted.iter().cloned());
            self.refresh_members(repo, space);
            self.settled.notify_waiters();
            stored?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn reset_space(&self, repo: &Did<DefaultStr>) {
        self.replace_roster(repo, Vec::new(), &[]).unwrap();
    }

    pub fn spaces_on(&self, host_url: &Url) -> Vec<Did<DefaultStr>> {
        self.spaces
            .read()
            .iter()
            .filter(|(_, space)| space.origin == *host_url)
            .map(|(repo, _)| repo.clone())
            .collect()
    }

    pub fn space_dids(&self) -> Vec<Did<DefaultStr>> {
        self.spaces.read().keys().cloned().collect()
    }
}

struct LanguageRows<'a>(&'a PrivateIndex);

impl LiveIndex for LanguageRows<'_> {
    fn refresh(&self, repo: &Did, head: Option<ObjectId>) -> bool {
        head.is_some()
            && self
                .0
                .spaces
                .read()
                .get(repo)
                .is_some_and(|space| space.head == head && space.languages.is_none())
    }

    fn apply(&self, repo: &Did, head: ObjectId, mut sizes: Vec<(SmolStr, i64)>) {
        rank_languages(&mut sizes);
        if let Some(space) = self.0.spaces.write().get_mut(repo)
            && space.head == Some(head)
        {
            space.languages = Some(sizes.into());
        }
    }
}

/// what a request may ask of the index. every question says who is asking
#[derive(Clone, Default)]
pub struct PrivateReader(Arc<PrivateIndex>);

impl PrivateReader {
    pub fn forks_of(&self, viewer: &Did<DefaultStr>, source: &Did<DefaultStr>) -> Vec<PrivateFork> {
        self.0.forks_of(viewer, source)
    }

    pub fn permits(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        self.0.permits(repo, viewer)
    }

    pub fn contains(&self, repo: &Did<DefaultStr>) -> bool {
        self.0.contains(repo)
    }

    pub fn admission(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> Admission {
        let now = self.0.now();
        match self.0.spaces.read().get(repo) {
            None => Admission::Public,
            Some(space) if space.member(viewer, now).is_some() => Admission::Member {
                home: space.origin.clone(),
                doc: space.doc.clone(),
                languages: space.languages.clone(),
            },
            Some(_) => Admission::Refused,
        }
    }

    pub fn refuses(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        let now = self.0.now();
        self.0
            .spaces
            .read()
            .get(repo)
            .is_some_and(|space| space.member(viewer, now).is_none())
    }

    pub fn resolve(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        collection: &Nsid<DefaultStr>,
        rkey: &Rkey<DefaultStr>,
    ) -> Option<PrivateHit> {
        self.0.resolve(repo, viewer, collection, rkey)
    }

    pub fn repo_by_name(
        &self,
        owner: &Did<DefaultStr>,
        slug: &str,
        viewer: Option<&Did<DefaultStr>>,
    ) -> Option<Did<DefaultStr>> {
        self.0.repo_by_name(owner, slug, viewer)
    }

    pub fn owned_by(
        &self,
        viewer: &Did<DefaultStr>,
        owner: &Did<DefaultStr>,
    ) -> Vec<Did<DefaultStr>> {
        self.0.owned_by(viewer, owner)
    }

    pub fn shared_with(
        &self,
        viewer: &Did<DefaultStr>,
        subject: &Did<DefaultStr>,
    ) -> Vec<Did<DefaultStr>> {
        self.0.shared_with(viewer, subject)
    }

    pub fn records(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        collection: &Nsid<DefaultStr>,
    ) -> Option<Vec<Arc<RecordBody>>> {
        self.0.records(repo, viewer, collection)
    }

    pub fn derived<T: Any + Send + Sync>(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        build: impl FnOnce(Vec<Arc<RecordBody>>) -> T,
    ) -> Option<Arc<T>> {
        self.0.derived(repo, viewer, build)
    }

    pub fn watch(
        &self,
        repo: &Did<DefaultStr>,
        viewer: Option<&Did<DefaultStr>>,
        uri: &AtUri<DefaultStr>,
        cid: Option<ParsedCid>,
    ) -> Option<Watch> {
        self.0.watch(repo, viewer, uri, cid)
    }

    pub fn has_pending_bootstraps(&self) -> bool {
        self.0.bootstrap_deadline().is_some()
    }

    pub async fn wait_for_bootstraps(&self) {
        loop {
            let settled = self.0.settled.notified();
            tokio::pin!(settled);
            settled.as_mut().enable();
            let Some(deadline) = self.0.bootstrap_deadline() else {
                return;
            };
            tokio::select! {
                _ = settled => {}
                _ = self.0.clock.sleep_until(deadline) => {}
            }
        }
    }

    /// waits out a pending roster change, then says whether the viewer may read
    pub async fn settles(&self, repo: &Did<DefaultStr>, viewer: Option<&Did<DefaultStr>>) -> bool {
        loop {
            let settled = self.0.settled.notified();
            tokio::pin!(settled);
            settled.as_mut().enable();
            let space = {
                let spaces = self.0.spaces.read();
                spaces
                    .get(repo)
                    .filter(|space| space.may_wait(viewer, self.0.now()))
                    .map(PrivateSpace::settled)
            };
            match space {
                Some(true) => return true,
                Some(false) => settled.await,
                None => return false,
            }
        }
    }

    pub async fn updated(&self, repo: &Did<DefaultStr>, viewer: &Did<DefaultStr>) {
        loop {
            let settled = self.0.settled.notified();
            tokio::pin!(settled);
            settled.as_mut().enable();
            let updating = self
                .0
                .spaces
                .read()
                .get(repo)
                .is_some_and(|space| space.updating(Some(viewer), self.0.now()));
            if !updating {
                return;
            }
            settled.await;
        }
    }

    pub fn origin(&self, repo: &Did<DefaultStr>) -> Option<Url> {
        self.0.origin(repo)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::served::track_served;
    use bobbin_testkit::did;
    use bytes::Bytes;
    use jacquard_common::types::string::AtUri;

    const REPO: &str = "did:plc:reef";
    const OWNER: &str = "did:plc:nel";

    fn body(collection: &str, rkey: &str, value: serde_json::Value) -> RecordBody {
        body_in(REPO, collection, rkey, value)
    }

    fn body_in(repo: &str, collection: &str, rkey: &str, value: serde_json::Value) -> RecordBody {
        RecordBody {
            uri: AtUri::<DefaultStr>::from_parts_owned(repo, collection, rkey)
                .expect("AT-URI impl has seriously messed up"),
            cid: jacquard_common::types::string::Cid::new_owned(
                "bafyreibm4apufgtzs3h7sfpsgcgtgq4gscisstkhy5vp3t5ugprcofovgy".as_bytes(),
            )
            .unwrap(),
            value: Bytes::from(value.to_string()),
        }
    }

    #[test]
    fn a_language_result_only_lands_for_the_current_head() {
        let index = PrivateIndex::default();
        let repo = did(REPO);
        let origin = Url::parse("https://knot.example").unwrap();
        index.enable_languages();
        index.note_space(origin.clone(), &repo, None);
        let head = ObjectId::Sha1([1; 20]);
        let moved = ObjectId::Sha1([2; 20]);
        let set = |head| index.set_head(index.spaces.write().get_mut(&repo).unwrap(), Some(head));
        let apply = |head| {
            index
                .language_rows()
                .apply(&repo, head, vec![("Rust".into(), 1)])
        };
        let primary = || {
            index.spaces.read()[&repo]
                .languages
                .as_ref()
                .map(|row| row[0].0.clone())
        };
        set(head);
        apply(head);
        assert_eq!(primary().as_deref(), Some("Rust"));
        set(moved);
        apply(head);
        assert_eq!(primary(), None);
        apply(moved);
        assert_eq!(primary().as_deref(), Some("Rust"));
        index.drop_space(&repo);
        index.note_space(origin, &repo, None);
        apply(moved);
        assert_eq!(primary(), None);
        assert_eq!(index.language_heads().unwrap().take()[&repo], None);
    }

    #[test]
    fn no_going_over_the_limits_we_set() {
        let index = PrivateIndex::new();
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(REPO),
            None,
        );
        let ticket = |at| {
            body(
                "org.tangled.track.ticket",
                &format!("3zzzzzzzzzz{at:05}"),
                serde_json::json!({"title": "many"}),
            )
        };
        for at in 0..MAX_RECORDS_PER_SPACE {
            index.put_record(&did(REPO), ticket(at)).unwrap();
        }
        assert!(
            index
                .put_record(&did(REPO), ticket(MAX_RECORDS_PER_SPACE))
                .is_err()
        );
    }

    #[test]
    fn a_small_space_can_replace_its_record_when_the_shared_budget_is_full() {
        let index = PrivateIndex::new();
        index.record_slots.store(2, Ordering::Relaxed);
        let knot = Url::parse("https://knot.oyster.cafe").unwrap();
        let big = "did:plc:big";
        let newcomer = "did:plc:new";
        let ticket = |repo, title| {
            body_in(
                repo,
                "org.tangled.track.ticket",
                "3zzzzzzzzzz00",
                serde_json::json!({"title": title}),
            )
        };
        for repo in [REPO, big, newcomer] {
            index.note_space(knot.clone(), &did(repo), None);
        }
        index.put_record(&did(REPO), ticket(REPO, "one")).unwrap();
        index.put_record(&did(big), ticket(big, "two")).unwrap();
        assert!(
            index
                .put_record(&did(newcomer), ticket(newcomer, "new"))
                .is_err()
        );
        index
            .put_record(&did(REPO), ticket(REPO, "changed"))
            .unwrap();

        index.drop_space(&did(big));
        index
            .put_record(&did(newcomer), ticket(newcomer, "new"))
            .unwrap();
        assert_eq!(index.record_slots.load(Ordering::Relaxed), 0);
        index.reset_space(&did(newcomer));
        assert_eq!(index.record_slots.load(Ordering::Relaxed), 1);
    }

    async fn derive(index: &PrivateIndex, viewer: &str, builds: &AtomicUsize) -> Option<usize> {
        let read = async {
            index.derived(&did(REPO), Some(&did(viewer)), |records| {
                builds.fetch_add(1, Ordering::Relaxed);
                records.len()
            })
        };
        track_served(read).await.0.map(|count| *count)
    }

    #[tokio::test]
    async fn only_a_claimed_manifest_lets_anyone_in() {
        let index = PrivateIndex::new();
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(REPO),
            None,
        );
        let manifest = serde_json::json!({"declaration": {"owner": OWNER, "name": "Cove"}});
        index
            .put_record(
                &did(REPO),
                body("org.tangled.repo.manifest", "self", manifest),
            )
            .unwrap();
        let collaborator = body(
            "org.tangled.graph.collaborator",
            "did:plc:squid",
            serde_json::json!({}),
        );
        index.put_record(&did(REPO), collaborator).unwrap();
        let permits = |viewer: &str| {
            let viewer = did(viewer);
            let index = &index;
            async move {
                track_served(async move { index.permits(&did(REPO), Some(&viewer)) })
                    .await
                    .0
            }
        };
        assert!(!permits(OWNER).await);
        assert!(!permits("did:plc:squid").await);
        index.claim(&did(REPO), did(OWNER), "elsewhere".into());
        assert!(!permits(OWNER).await);
        index.claim(&did(REPO), did(OWNER), "cove".into());
        assert!(!permits(OWNER).await);
        index.set_watermark(&did(REPO), Tid::new("3zzzzzzzzzzz2").unwrap());
        assert!(permits(OWNER).await);
        assert!(permits("did:plc:squid").await);
        assert!(!permits("did:plc:stranger").await);
        let renamed = serde_json::json!({"declaration": {"owner": OWNER, "name": "Reef"}});
        index
            .put_record(
                &did(REPO),
                body("org.tangled.repo.manifest", "self", renamed),
            )
            .unwrap();
        assert!(!permits(OWNER).await);
        index.reset_space(&did(REPO));
        index
            .put_record(
                &did(REPO),
                body(
                    "org.tangled.repo.manifest",
                    "self",
                    serde_json::json!({"declaration": {"owner": OWNER, "name": "Cove"}}),
                ),
            )
            .unwrap();
        assert!(!permits(OWNER).await);
    }

    #[tokio::test]
    async fn only_the_manifest_at_self_names_the_owner() {
        let index = PrivateIndex::new();
        add_space(&index, REPO, OWNER, "Cove", &[]);
        let stray = serde_json::json!({"declaration": {"owner": SQUID, "name": "Reef"}});
        let manifest = "org.tangled.repo.manifest";
        index
            .put_record(&did(REPO), body(manifest, "other", stray))
            .unwrap();
        let other = Rkey::new_owned("other").unwrap();
        index.delete_record(&did(REPO), &nsid_static(manifest), &other);
        let owner = did(OWNER);
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, [REPO]);
    }

    const SQUID: &str = "did:plc:squid";
    const TIDE: &str = "did:plc:tide";
    const NOBODY: [&str; 0] = [];

    fn add_space(
        index: &PrivateIndex,
        repo: &str,
        owner: &str,
        name: &str,
        collaborators: &[&str],
    ) {
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(repo),
            None,
        );
        let manifest = serde_json::json!({"declaration": {"owner": owner, "name": name}});
        index
            .put_record(
                &did(repo),
                body_in(repo, "org.tangled.repo.manifest", "self", manifest),
            )
            .unwrap();
        for collaborator in collaborators {
            let record = body_in(
                repo,
                "org.tangled.graph.collaborator",
                collaborator,
                serde_json::json!({}),
            );
            index.put_record(&did(repo), record).unwrap();
        }
        index.claim(&did(repo), did(owner), name.to_ascii_lowercase());
        index.set_watermark(&did(repo), Tid::new("3zzzzzzzzzzz2").unwrap());
    }

    async fn seen(list: impl FnOnce() -> Vec<Did<DefaultStr>>) -> Vec<String> {
        let repos = track_served(async { list() }).await.0;
        repos.iter().map(|repo| repo.as_str().to_owned()).collect()
    }

    #[tokio::test]
    async fn a_member_is_listed_the_claimed_repos_they_are_in_and_nobody_else_is() {
        let index = PrivateIndex::new();
        add_space(&index, REPO, OWNER, "Cove", &[SQUID]);
        add_space(&index, TIDE, SQUID, "Reef", &[OWNER]);
        add_space(&index, "did:plc:kelp", OWNER, "Kelp", &[SQUID]);
        index.reset_space(&did("did:plc:kelp"));
        add_space(&index, "did:plc:moss", OWNER, "Moss", &[SQUID]);
        let manifest = serde_json::json!({"declaration": {"owner": OWNER, "name": "Fen"}});
        let renamed = body_in(
            "did:plc:moss",
            "org.tangled.repo.manifest",
            "self",
            manifest,
        );
        index.put_record(&did("did:plc:moss"), renamed).unwrap();
        let (owner, squid, stranger) = (did(OWNER), did(SQUID), did("did:plc:stranger"));

        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, [REPO]);
        assert_eq!(seen(|| index.owned_by(&squid, &owner)).await, [REPO]);
        assert_eq!(seen(|| index.owned_by(&owner, &squid)).await, [TIDE]);
        assert_eq!(seen(|| index.shared_with(&owner, &squid)).await, [REPO]);
        assert_eq!(seen(|| index.shared_with(&squid, &owner)).await, [TIDE]);
        assert_eq!(seen(|| index.owned_by(&stranger, &owner)).await, NOBODY);
        assert_eq!(seen(|| index.shared_with(&stranger, &squid)).await, NOBODY);

        let collaborator = nsid_static("org.tangled.graph.collaborator");
        index.delete_record(&did(REPO), &collaborator, &Rkey::new_owned(SQUID).unwrap());
        assert_eq!(seen(|| index.owned_by(&squid, &owner)).await, NOBODY);
        assert_eq!(seen(|| index.shared_with(&owner, &squid)).await, NOBODY);
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, [REPO]);

        let renamed = serde_json::json!({"declaration": {"owner": OWNER, "name": "Bay"}});
        let manifest = body("org.tangled.repo.manifest", "self", renamed);
        index.put_record(&did(REPO), manifest).unwrap();
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, NOBODY);
        index.claim(&did(REPO), owner.clone(), "bay".into());
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, [REPO]);

        index.drop_space(&did(REPO));
        index.drop_space(&did(TIDE));
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, NOBODY);
        assert!(index.by_member.read().is_empty());
    }

    #[tokio::test]
    async fn a_deleted_account_loses_the_spaces_it_owns_and_its_place_on_every_roster() {
        let index = PrivateIndex::new();
        add_space(&index, REPO, OWNER, "Cove", &[SQUID]);
        add_space(&index, TIDE, SQUID, "Reef", &[OWNER]);
        add_space(&index, "did:plc:kelp", SQUID, "Kelp", &[]);
        let (owner, squid) = (did(OWNER), did(SQUID));
        let permits = |repo: &str, viewer: &Did<DefaultStr>| {
            let (repo, viewer, index) = (did(repo), viewer.clone(), &index);
            async move {
                track_served(async move { index.permits(&repo, Some(&viewer)) })
                    .await
                    .0
            }
        };
        assert!(permits(REPO, &squid).await && permits(TIDE, &owner).await);

        index.account_deleted(&owner);
        assert!(!index.contains(&did(REPO)));
        assert!(!permits(REPO, &squid).await);
        assert!(!permits(TIDE, &owner).await);
        assert!(permits(TIDE, &squid).await);
        assert_eq!(seen(|| index.shared_with(&squid, &owner)).await, NOBODY);
        assert_eq!(
            seen(|| index.owned_by(&squid, &squid)).await,
            ["did:plc:kelp", TIDE]
        );
        let collaborators = track_served(async {
            index.records(
                &did(TIDE),
                Some(&squid),
                &nsid_static("org.tangled.graph.collaborator"),
            )
        })
        .await
        .0;
        assert_eq!(collaborators.map(|records| records.len()), Some(1));

        index.reset_space(&did(TIDE));
        add_space(&index, TIDE, SQUID, "Reef", &[OWNER]);
        assert!(!permits(TIDE, &owner).await);
        assert_eq!(seen(|| index.shared_with(&squid, &owner)).await, NOBODY);
        assert!(!index.by_member.read().contains_key(&owner));
    }

    #[tokio::test]
    async fn a_manifest_that_changes_back_is_not_claimed_again_without_a_declaration() {
        let index = PrivateIndex::new();
        add_space(&index, REPO, OWNER, "Cove", &[SQUID]);
        let owner = did(OWNER);
        let manifest = |name: &str| {
            let declaration = serde_json::json!({"declaration": {"owner": OWNER, "name": name}});
            body("org.tangled.repo.manifest", "self", declaration)
        };

        index.put_record(&did(REPO), manifest("Reef")).unwrap();
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, NOBODY);
        index.put_record(&did(REPO), manifest("Cove")).unwrap();
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, NOBODY);
        assert_eq!(index.unclaimed(), [did(REPO)]);

        index.claim(&did(REPO), owner.clone(), "reef".into());
        index.claim(&did(REPO), owner.clone(), "cove".into());
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, [REPO]);

        let manifest_nsid = nsid_static("org.tangled.repo.manifest");
        index.delete_record(
            &did(REPO),
            &manifest_nsid,
            &Rkey::new_owned("self").unwrap(),
        );
        index.put_record(&did(REPO), manifest("Cove")).unwrap();
        assert_eq!(seen(|| index.owned_by(&owner, &owner)).await, NOBODY);
    }

    #[tokio::test]
    async fn a_name_is_claimed_by_the_last_space_its_declaration_proved() {
        let index = PrivateIndex::new();
        add_space(&index, REPO, OWNER, "Cove", &[]);
        add_space(&index, TIDE, OWNER, "Cove", &[]);
        let owner = did(OWNER);
        let named = seen(|| {
            index
                .repo_by_name(&owner, "cove", Some(&owner))
                .into_iter()
                .collect()
        })
        .await;
        assert_eq!(named, [TIDE]);
        assert_eq!(index.unclaimed(), [did(REPO)]);
    }

    #[tokio::test]
    async fn a_copy_is_built_once_until_the_records_change() {
        let index = PrivateIndex::new();
        let builds = AtomicUsize::new(0);
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(REPO),
            None,
        );
        let manifest = serde_json::json!({"declaration": {"owner": OWNER, "name": "cove"}});
        index
            .put_record(
                &did(REPO),
                body("org.tangled.repo.manifest", "self", manifest),
            )
            .unwrap();
        index.claim(&did(REPO), did(OWNER), "cove".into());
        index.set_watermark(&did(REPO), Tid::new("3zzzzzzzzzzz2").unwrap());
        assert_eq!(derive(&index, OWNER, &builds).await, Some(1));
        assert_eq!(derive(&index, OWNER, &builds).await, Some(1));
        assert_eq!(derive(&index, "did:plc:stranger", &builds).await, None);
        assert_eq!(builds.load(Ordering::Relaxed), 1);
        let ticket = serde_json::json!({"title": "kelp"});
        index
            .put_record(
                &did(REPO),
                body("org.tangled.track.ticket", "3kelp", ticket),
            )
            .unwrap();
        assert_eq!(derive(&index, OWNER, &builds).await, Some(2));
        assert_eq!(builds.load(Ordering::Relaxed), 2);
        index.drop_space(&did(REPO));
        assert_eq!(derive(&index, OWNER, &builds).await, None);
    }

    #[tokio::test]
    async fn a_member_hears_a_record_land_and_nobody_else_does() {
        let index = PrivateIndex::new();
        index.note_space(
            Url::parse("https://knot.oyster.cafe").unwrap(),
            &did(REPO),
            None,
        );
        let manifest = serde_json::json!({"declaration": {"owner": OWNER, "name": "cove"}});
        index
            .put_record(
                &did(REPO),
                body("org.tangled.repo.manifest", "self", manifest),
            )
            .unwrap();
        index.claim(&did(REPO), did(OWNER), "cove".into());
        index.set_watermark(&did(REPO), Tid::new("3zzzzzzzzzzz2").unwrap());
        let ticket = body("org.tangled.track.ticket", "3kelp", serde_json::json!({}));
        let uri = ticket.uri.clone();
        let cid = ticket.cid.to_ipld().ok().map(ParsedCid::from);
        let (index, uri) = (&index, &uri);
        let watch = |viewer: &str| {
            let viewer = did(viewer);
            track_served(async move { index.watch(&did(REPO), Some(&viewer), uri, cid) })
        };
        assert!(watch("did:plc:stranger").await.0.is_none());
        let Some(Watch::Waiting(_waiting, landed)) = watch(OWNER).await.0 else {
            panic!("the record hasn't landed yet");
        };
        index.put_record(&did(REPO), ticket).unwrap();
        assert_eq!(landed.await.unwrap().outcome, RecordOutcome::Indexed);
        let Some(Watch::Settled(held)) = watch(OWNER).await.0 else {
            panic!("the space holds the record");
        };
        assert_eq!(held.cid, cid);
        assert!(watch("did:plc:stranger").await.0.is_none());
    }
}
