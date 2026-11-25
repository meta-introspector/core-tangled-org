use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use knot_cob2::index::{MstIndex, OriginIndex};
use knot_cob2::{Address, Store};
use knot_cobs::StoredReaction;
use knot_git::Repo;
use knot_record::reaction::{ReactionKind, reaction_collection};
use knot_record::ticket::ticket_collection;
use knot_resource::StructureBytes;
use knot_types::{
    AccountDid, Nsid, RecordAddress, RecordBody, RecordRkey, RepoDid, Rkey, SubjectNumber,
};

use crate::error::IndexError;

const RESIDENCY_BYTES: u64 = 256 * 1024 * 1024;
const REPO_LOCK_STRIPES: usize = 256;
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
        mst.catch_up_to_tip(&store)?;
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
        let Some(snapshot) = store.verified_tip_snapshot(mst)? else {
            return Ok(social);
        };
        for collection in knot_cobs::social_collections() {
            let nsid = Nsid::new_owned(collection.as_str()).expect("A collection is an nsid");
            let listed = snapshot.list_collection(&nsid, None, usize::MAX, false)?;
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
    weight: u64,
}

pub(crate) struct RepoIndexes {
    resident: Mutex<HashMap<RepoDid, Resident>>,
    loading: [Mutex<()>; REPO_LOCK_STRIPES],
    clock: AtomicU64,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl RepoIndexes {
    pub fn new() -> Self {
        Self {
            resident: Mutex::default(),
            loading: std::array::from_fn(|_| Mutex::new(())),
            clock: AtomicU64::new(0),
        }
    }

    pub(crate) fn get(&self, repo: &RepoDid) -> Option<Arc<Mutex<RepoIndex>>> {
        let stamp = self.clock.fetch_add(1, Ordering::Relaxed);
        let mut resident = lock(&self.resident);
        let entry = resident.get_mut(repo)?;
        entry.touched = stamp;
        Some(Arc::clone(&entry.index))
    }

    pub(crate) fn ensure(
        &self,
        repo: &RepoDid,
        git: &Repo,
    ) -> Result<Arc<Mutex<RepoIndex>>, IndexError> {
        if let Some(index) = self.get(repo) {
            return Ok(index);
        }
        let _loading = {
            let mut hasher = DefaultHasher::new();
            repo.as_str().hash(&mut hasher);
            lock(&self.loading[(hasher.finish() % REPO_LOCK_STRIPES as u64) as usize])
        };
        if let Some(index) = self.get(repo) {
            return Ok(index);
        }
        let loaded = RepoIndex::load(git)?;
        let weight = loaded.weight();
        let index = Arc::new(Mutex::new(loaded));
        let stamp = self.clock.fetch_add(1, Ordering::Relaxed);
        let evicted = {
            let mut resident = lock(&self.resident);
            resident.insert(
                repo.clone(),
                Resident {
                    index: Arc::clone(&index),
                    git_dir: git.path().to_path_buf(),
                    touched: stamp,
                    weight,
                },
            );
            Self::evict_past_budget(&mut resident, repo)
        };
        for (repo, entry) in evicted {
            if let Err(error) = lock(&entry.index).save(&entry.git_dir) {
                tracing::warn!(%repo, %error, "Evicting a repo's indexes failed to save them; the next load catches up");
            }
        }
        Ok(index)
    }

    fn evict_past_budget(
        resident: &mut HashMap<RepoDid, Resident>,
        keeping: &RepoDid,
    ) -> Vec<(RepoDid, Resident)> {
        for entry in resident.values_mut() {
            if let Ok(index) = entry.index.try_lock() {
                entry.weight = index.weight();
            }
        }
        let mut total: u64 = resident.values().map(|entry| entry.weight).sum();
        let mut evicted = Vec::new();
        if total <= RESIDENCY_BYTES {
            return evicted;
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
            total = total.saturating_sub(entry.weight);
            evicted.push((repo, entry));
        }
        evicted
    }

    pub(crate) fn forget(&self, repo: &RepoDid) {
        lock(&self.resident).remove(repo);
    }

    pub(crate) fn save_all(&self) {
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
        let indexes = RepoIndexes::new();
        indexes.ensure(&repo, &git).unwrap();
        indexes.forget(&repo);
        assert!(indexes.get(&repo).is_none());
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
