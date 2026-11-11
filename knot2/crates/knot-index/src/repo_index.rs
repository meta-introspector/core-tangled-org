use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use knot_cob2::index::{MstIndex, OriginIndex};
use knot_cob2::{Address, Snapshot, Store};
use knot_cobs::StoredReaction;
use knot_git::{Layout, Repo};
use knot_record::reaction::{ReactionKind, reaction_collection};
use knot_record::ticket::ticket_collection;
use knot_resource::StructureBytes;
use knot_types::{
    AccountDid, Nsid, RecordAddress, RecordBody, RecordRkey, RepoDid, Rkey, SubjectNumber,
};

use crate::Resolved;
use crate::error::IndexError;

const RESIDENCY_BYTES: u64 = 256 * 1024 * 1024;
const BYTES_PER_RECORD: u64 = 256;

pub fn chain_address(address: &RecordAddress) -> Address {
    Address::new(
        Nsid::new_owned(address.collection().as_str()).expect("A record collection is an nsid"),
        Rkey::new_owned(address.rkey().as_str()).expect("A record rkey is an rkey"),
    )
}

pub struct RepoIndex {
    pub store: Store,
    pub mst: MstIndex,
    pub origins: OriginIndex,
    pub social: SocialIndex,
}

impl RepoIndex {
    fn load(git: &Repo) -> Result<Self, IndexError> {
        let dir = git.path();
        let store = Store::open(git.git().clone());
        let mut mst = MstIndex::default();
        futures::executor::block_on(mst.catch_up_to_tip(&store))?;
        let mut origins = OriginIndex::load(&OriginIndex::path(dir));
        origins.catch_up_to_tip(&store)?;
        let social = SocialIndex::build(&store, &mut mst)?;
        Ok(Self {
            store,
            mst,
            origins,
            social,
        })
    }

    pub fn tip_snapshot(&mut self) -> Result<Option<Snapshot>, IndexError> {
        Ok(futures::executor::block_on(
            self.store.verified_tip_snapshot(&mut self.mst),
        )?)
    }

    fn weight(&self) -> u64 {
        self.social
            .serving
            .saturating_add((self.social.sizes.len() as u64).saturating_mul(BYTES_PER_RECORD))
    }

    /// Saves the origin index, the one that's slow to rebuild.
    fn save(&self, git_dir: &Path) -> Result<(), IndexError> {
        Ok(self.origins.save(&OriginIndex::path(git_dir))?)
    }
}

#[derive(Default)]
pub struct SocialIndex {
    highest_ticket_id: Option<SubjectNumber>,
    reacted: BTreeMap<(RecordAddress, AccountDid, ReactionKind), BTreeSet<RecordRkey>>,
    sizes: HashMap<RecordAddress, u64>,
    serving: u64,
}

impl SocialIndex {
    fn build(store: &Store, mst: &mut MstIndex) -> Result<Self, IndexError> {
        let mut social = Self::default();
        let Some(snapshot) = futures::executor::block_on(store.verified_tip_snapshot(mst))? else {
            return Ok(social);
        };
        for collection in knot_cobs::social_collections() {
            let nsid = Nsid::new_owned(collection.as_str()).expect("A collection is an nsid");
            let listed = futures::executor::block_on(snapshot.list_collection(
                &nsid,
                None,
                usize::MAX,
                false,
            ))?;
            for (rkey, _) in listed {
                let address = RecordAddress::new(
                    collection.clone(),
                    RecordRkey::new(rkey.as_str())
                        .map_err(|error| IndexError::Chain(error.to_string()))?,
                );
                let bytes = store
                    .record_bytes_at_tip(&chain_address(&address))?
                    .ok_or_else(|| {
                        IndexError::Chain(format!("{address} is in the MST but not the tree"))
                    })?;
                let body =
                    RecordBody::new(bytes).map_err(|error| IndexError::Chain(error.to_string()))?;
                social.put(&address, None, &body);
            }
        }
        Ok(social)
    }

    fn reaction_key(body: &RecordBody) -> Option<(RecordAddress, AccountDid, ReactionKind)> {
        let StoredReaction {
            subject,
            reaction,
            editor,
        } = serde_ipld_dagcbor::from_slice(body.as_bytes()).ok()?;
        Some((subject, editor?, reaction))
    }

    pub fn put(&mut self, address: &RecordAddress, old: Option<&RecordBody>, body: &RecordBody) {
        let size = body.len() as u64;
        let was = self.sizes.insert(address.clone(), size).unwrap_or(0);
        self.serving = self.serving.saturating_sub(was).saturating_add(size);
        if address.collection() == &ticket_collection() {
            let number = address
                .rkey()
                .as_str()
                .parse()
                .ok()
                .and_then(SubjectNumber::new);
            self.highest_ticket_id = self.highest_ticket_id.max(number);
            return;
        }
        if address.collection() != &reaction_collection() {
            return;
        }
        let rkey = address.rkey();
        if let Some(key) = old.and_then(Self::reaction_key) {
            let emptied = self.reacted.get_mut(&key).is_some_and(|rkeys| {
                rkeys.remove(rkey);
                rkeys.is_empty()
            });
            if emptied {
                self.reacted.remove(&key);
            }
        }
        if let Some(key) = Self::reaction_key(body) {
            self.reacted.entry(key).or_default().insert(rkey.clone());
        }
    }

    pub fn serving_bytes(&self) -> StructureBytes {
        StructureBytes::new(self.serving)
    }

    pub fn bytes_at(&self, address: &RecordAddress) -> Option<StructureBytes> {
        self.sizes.get(address).copied().map(StructureBytes::new)
    }

    pub fn highest_ticket_id(&self) -> Option<SubjectNumber> {
        self.highest_ticket_id
    }

    pub fn reaction_of(
        &self,
        subject: &RecordAddress,
        actor: &AccountDid,
        kind: ReactionKind,
    ) -> Option<RecordAddress> {
        self.reacted
            .get(&(subject.clone(), actor.clone(), kind))?
            .first()
            .map(|rkey| RecordAddress::new(reaction_collection(), rkey.clone()))
    }
}

struct Resident {
    index: Arc<Mutex<RepoIndex>>,
    git_dir: PathBuf,
    touched: u64,
}

#[derive(Default)]
struct Residency {
    resident: Mutex<HashMap<RepoDid, Resident>>,
    clock: AtomicU64,
}

#[derive(Clone)]
pub struct RepoIndexes {
    knot: RepoDid,
    layout: Layout,
    residency: Arc<Residency>,
    meta: Arc<Mutex<Option<Arc<Mutex<RepoIndex>>>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl RepoIndexes {
    pub(crate) fn new(knot: RepoDid, layout: Layout) -> Self {
        Self {
            knot,
            layout,
            residency: Arc::default(),
            meta: Arc::default(),
        }
    }

    pub fn resident(&self, repo: &RepoDid) -> Resolved<Arc<Mutex<RepoIndex>>> {
        match self.residency.get(repo) {
            Some(index) => Resolved::Ready(index),
            None => Resolved::Warming,
        }
    }

    pub fn ensure(&self, repo: &RepoDid) -> Result<Arc<Mutex<RepoIndex>>, IndexError> {
        if let Some(index) = self.residency.get(repo) {
            return Ok(index);
        }
        self.residency.ensure(repo, &self.layout.open(repo)?)
    }

    pub fn meta(&self) -> Result<Arc<Mutex<RepoIndex>>, IndexError> {
        let mut meta = lock(&self.meta);
        if let Some(index) = &*meta {
            return Ok(Arc::clone(index));
        }
        let index = Arc::new(Mutex::new(RepoIndex::load(&Repo::open(
            self.layout.repo_path(&self.knot)?,
        )?)?));
        *meta = Some(Arc::clone(&index));
        Ok(index)
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn seed_record(
        &self,
        repo: &RepoDid,
        address: &RecordAddress,
        body: &RecordBody,
        signer: &knot_record::CommitSigner<'_>,
    ) -> Result<(), IndexError> {
        let did = knot_types::Did::new_owned(repo.as_str())
            .map_err(|error| IndexError::Chain(error.to_string()))?;
        let index = self.ensure(repo)?;
        let mut index = lock(&index);
        let RepoIndex { store, mst, .. } = &mut *index;
        futures::executor::block_on(async {
            let mut tx = store.begin(mst).await?;
            let address = chain_address(address);
            let at = tx.cid_after_this_write(&address)?;
            tx.put_bytes(address, at, body.as_bytes())?;
            tx.commit(
                &did,
                signer,
                |_| knot_types::Tid::now_0(),
                &knot_types::Datetime::now(),
            )
            .await?;
            Ok(())
        })
    }

    #[cfg(feature = "test-support")]
    fn writable(&self, repo: &RepoDid) -> Result<Arc<Mutex<RepoIndex>>, IndexError> {
        match *repo == self.knot {
            true => self.meta(),
            false => self.ensure(repo),
        }
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn write_records(
        &self,
        repo: &RepoDid,
        records: impl IntoIterator<Item = (RecordAddress, RecordBody)>,
    ) -> Result<(), IndexError> {
        let records: Vec<_> = records.into_iter().collect();
        // Off the caller's thread: the MST spawns tokio tasks a caller's runtime may never poll.
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let runtime = tokio::runtime::Runtime::new()
                        .map_err(|error| IndexError::Chain(error.to_string()))?;
                    let _runtime = runtime.enter();
                    self.write_records_here(repo, records)
                })
                .join()
                .expect("a test write doesn't panic")
        })
    }

    #[cfg(feature = "test-support")]
    fn write_records_here(
        &self,
        repo: &RepoDid,
        records: Vec<(RecordAddress, RecordBody)>,
    ) -> Result<(), IndexError> {
        use knot_types::{Datetime, Did, Tid};
        let index = self.writable(repo)?;
        let mut index = lock(&index);
        let RepoIndex {
            store, mst, social, ..
        } = &mut *index;
        let mut tx = futures::executor::block_on(store.begin(mst))?;
        let mut written = Vec::new();
        for (address, body) in records {
            let old = store
                .record_bytes_at_tip(&chain_address(&address))?
                .map(RecordBody::new)
                .transpose()
                .map_err(|error| IndexError::Chain(error.to_string()))?;
            tx.put_bytes(
                chain_address(&address),
                old.as_ref().map(|old| old.cid().cid()),
                body.as_bytes(),
            )?;
            written.push((address, old, body));
        }
        let signer = knot_runtime::K256Signer::generate(&knot_runtime::SeededEntropy::new(0));
        let did =
            Did::new_owned(repo.as_str()).map_err(|error| IndexError::Chain(error.to_string()))?;
        futures::executor::block_on(tx.commit(
            &did,
            &knot_record::CommitSigner::new(&signer),
            |prev| Tid::next_str(prev.cloned()).expect("a TID follows its parent"),
            &Datetime::now(),
        ))?;
        for (address, old, body) in &written {
            social.put(address, old.as_ref(), body);
        }
        Ok(())
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn set_collaborator(
        &self,
        repo: &RepoDid,
        subject: &AccountDid,
        granted: bool,
    ) -> Result<(), IndexError> {
        self.set_grant(
            repo,
            knot_record::grant::GrantCollection::Collaborator,
            subject,
            granted,
        )
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn set_grant(
        &self,
        repo: &RepoDid,
        collection: knot_record::grant::GrantCollection,
        subject: &AccountDid,
        granted: bool,
    ) -> Result<(), IndexError> {
        use knot_record::grant::{record_body, record_key};
        let key = record_key(subject, collection).map_err(IndexError::Chain)?;
        let address = RecordAddress::parse_path(key.as_str())
            .map_err(|error| IndexError::Chain(error.to_string()))?;
        let record = if granted {
            record_body(collection, knot_types::UnixSeconds::new(1), None)
                .map_err(IndexError::Chain)?
        } else {
            RecordBody::tombstone(None)
        };
        self.write_records(repo, [(address, record)])
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn delete_record(&self, repo: &RepoDid, address: &RecordAddress) -> Result<(), IndexError> {
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let runtime = tokio::runtime::Runtime::new()
                        .map_err(|error| IndexError::Chain(error.to_string()))?;
                    let _runtime = runtime.enter();
                    self.delete_record_here(repo, address)
                })
                .join()
                .expect("a test delete doesn't panic")
        })
    }

    #[cfg(feature = "test-support")]
    fn delete_record_here(
        &self,
        repo: &RepoDid,
        address: &RecordAddress,
    ) -> Result<(), IndexError> {
        use knot_types::{Datetime, Did, Tid};
        let index = self.writable(repo)?;
        let mut index = lock(&index);
        let RepoIndex { store, mst, .. } = &mut *index;
        let at = store
            .record_bytes_at_tip(&chain_address(address))?
            .map(RecordBody::new)
            .transpose()
            .map_err(|error| IndexError::Chain(error.to_string()))?
            .map(|old| old.cid().cid());
        let mut tx = futures::executor::block_on(store.begin(mst))?;
        tx.delete(chain_address(address), at)?;
        let signer = knot_runtime::K256Signer::generate(&knot_runtime::SeededEntropy::new(0));
        let did =
            Did::new_owned(repo.as_str()).map_err(|error| IndexError::Chain(error.to_string()))?;
        futures::executor::block_on(tx.commit(
            &did,
            &knot_record::CommitSigner::new(&signer),
            |prev| Tid::next_str(prev.cloned()).expect("a TID follows its parent"),
            &Datetime::now(),
        ))?;
        Ok(())
    }

    pub fn forget(&self, repo: &RepoDid) {
        self.residency.forget(repo);
    }

    pub fn save_all(&self) {
        self.residency.save_all();
        let meta = lock(&self.meta).clone();
        if let Some(index) = meta
            && let Err(error) = self
                .layout
                .repo_path(&self.knot)
                .map_err(IndexError::from)
                .and_then(|path| lock(&index).save(&path))
        {
            tracing::warn!(%error, "Saving the meta repo's indexes failed; the next load catches up");
        }
    }
}

impl Residency {
    fn get(&self, repo: &RepoDid) -> Option<Arc<Mutex<RepoIndex>>> {
        let stamp = self.clock.fetch_add(1, Ordering::Relaxed);
        let mut resident = lock(&self.resident);
        let entry = resident.get_mut(repo)?;
        entry.touched = stamp;
        Some(Arc::clone(&entry.index))
    }

    fn ensure(&self, repo: &RepoDid, git: &Repo) -> Result<Arc<Mutex<RepoIndex>>, IndexError> {
        if let Some(index) = self.get(repo) {
            return Ok(index);
        }
        let loaded = Arc::new(Mutex::new(RepoIndex::load(git)?));
        let stamp = self.clock.fetch_add(1, Ordering::Relaxed);
        let mut resident = lock(&self.resident);
        let index = Arc::clone(
            &resident
                .entry(repo.clone())
                .or_insert(Resident {
                    index: loaded,
                    git_dir: git.path().to_path_buf(),
                    touched: stamp,
                })
                .index,
        );
        Self::evict_past_budget(&mut resident, repo);
        Ok(index)
    }

    /// Drops least recently used repos nobody holds until the rest fit, saving each first.
    fn evict_past_budget(resident: &mut HashMap<RepoDid, Resident>, keeping: &RepoDid) {
        let mut total: u64 = resident
            .values()
            .filter_map(|entry| entry.index.try_lock().ok().map(|index| index.weight()))
            .sum();
        if total <= RESIDENCY_BYTES {
            return;
        }
        let mut idle: Vec<(u64, RepoDid)> = resident
            .iter()
            .filter(|(repo, entry)| *repo != keeping && Arc::strong_count(&entry.index) == 1)
            .map(|(repo, entry)| (entry.touched, repo.clone()))
            .collect();
        idle.sort_unstable();
        for (_, repo) in idle {
            if total <= RESIDENCY_BYTES {
                break;
            }
            let Some(entry) = resident.remove(&repo) else {
                continue;
            };
            let index = lock(&entry.index);
            total = total.saturating_sub(index.weight());
            if let Err(error) = index.save(&entry.git_dir) {
                tracing::warn!(%repo, %error, "Evicting a repo's indexes failed to save them; the next load catches up");
            }
        }
    }

    fn forget(&self, repo: &RepoDid) {
        lock(&self.resident).remove(repo);
    }

    fn save_all(&self) {
        let resident: Vec<(RepoDid, Arc<Mutex<RepoIndex>>, PathBuf)> = lock(&self.resident)
            .iter()
            .map(|(repo, entry)| {
                (
                    repo.clone(),
                    Arc::clone(&entry.index),
                    entry.git_dir.clone(),
                )
            })
            .collect();
        for (repo, index, git_dir) in resident {
            if let Err(error) = lock(&index).save(&git_dir) {
                tracing::warn!(%repo, %error, "Saving a repo's indexes failed; the next load catches up");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use knot_types::RecordCollection;
    use serde::Serialize;

    use super::*;

    #[derive(Serialize)]
    struct Reaction<'a> {
        subject: Subject,
        reaction: &'a str,
        #[serde(rename = "x-tngl-editor")]
        editor: &'a str,
    }

    #[derive(Serialize)]
    struct Subject {
        uri: String,
        cid: String,
    }

    #[test]
    fn a_forgotten_repo_is_no_longer_resident() {
        let dir = tempfile::tempdir().unwrap();
        let git = Repo::create(dir.path().join("repo.git")).unwrap();
        let repo = RepoDid::new("did:plc:repo").unwrap();
        let residency = Residency::default();
        residency.ensure(&repo, &git).unwrap();
        residency.forget(&repo);
        assert!(residency.get(&repo).is_none());
    }

    #[test]
    fn a_duplicate_reaction_still_dedupes_after_the_other_is_tombstoned() {
        let repo = RepoDid::new("did:plc:repo").unwrap();
        let subject = RecordAddress::new(
            RecordCollection::new("org.tangled.repo.issue").unwrap(),
            RecordRkey::new("3lubrptx57d22").unwrap(),
        );
        let actor = AccountDid::new("did:plc:actor").unwrap();
        let kind = ReactionKind::new("👍").unwrap();
        let body = RecordBody::new(
            serde_ipld_dagcbor::to_vec(&Reaction {
                subject: Subject {
                    uri: subject.at_uri(&repo).to_string(),
                    cid: RecordBody::tombstone(None).cid().to_string(),
                },
                reaction: kind.as_str(),
                editor: actor.as_str(),
            })
            .unwrap(),
        )
        .unwrap();
        let at = |rkey| RecordAddress::new(reaction_collection(), RecordRkey::new(rkey).unwrap());
        let mut social = SocialIndex::default();
        social.put(&at("a"), None, &body);
        social.put(&at("b"), None, &body);
        social.put(&at("b"), Some(&body), &RecordBody::tombstone(None));
        assert_eq!(social.reaction_of(&subject, &actor, kind), Some(at("a")));
        social.put(&at("a"), Some(&body), &RecordBody::tombstone(None));
        assert_eq!(social.reaction_of(&subject, &actor, kind), None);
    }

    #[test]
    fn the_highest_ticket_number_survives_its_tombstone_and_skips_non_numeric_rkeys() {
        let at = |rkey| RecordAddress::new(ticket_collection(), RecordRkey::new(rkey).unwrap());
        let body = RecordBody::tombstone(None);
        let mut social = SocialIndex::default();
        social.put(&at("3"), None, &body);
        social.put(&at("3lubrptx57d22"), None, &body);
        social.put(&at("1"), None, &body);
        social.put(&at("3"), Some(&body), &RecordBody::tombstone(None));
        assert_eq!(social.highest_ticket_id(), SubjectNumber::new(3));
    }
}
