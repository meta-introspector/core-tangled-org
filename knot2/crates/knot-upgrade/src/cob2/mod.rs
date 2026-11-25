mod import;
pub mod legacy;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use jacquard_common::types::cid::IpldCid;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use knot_cob::CobStore;
use knot_cob2::index::{MstIndex, OriginIndex, RecordIndex};
use knot_cob2::{Address, Store};
use knot_git::{RefUpdate, Repo};
use knot_record::manifest::{MANIFEST_COLLECTION, MANIFEST_RKEY, ManifestMeta, ManifestRecord};
use knot_runtime::K256Signer;
use knot_types::{AccountDid, ChangeId, Oid, RecordAddress, RefName, RepoDid, UnixMicros};
use serde::{Deserialize, Serialize};

use self::import::{Pending, Planned};
use self::legacy::{Registry, RepoRegistryCob};
use crate::{Failure, Migration, Outcome, Target};

const MISMATCHES_LOGGED: usize = 20;

pub struct Cob2 {
    signer: K256Signer,
    meta: PathBuf,
    registry: OnceLock<Option<Registered>>,
}

struct Registered {
    registry: Registry,
    tip: ChangeId,
}

impl Registered {
    fn read(meta: &Path) -> Result<Option<Self>, Failure> {
        let git = Repo::open(meta)?;
        let store = CobStore::new(&git);
        match store.list::<RepoRegistryCob>()?.as_slice() {
            [] => Ok(None),
            [object] => {
                let (registry, tip) = store.materialize::<RepoRegistryCob>(*object)?;
                Ok(Some(Self { registry, tip }))
            }
            objects => Err(format!("the meta repo holds {} repo registries", objects.len()).into()),
        }
    }
}

impl Cob2 {
    /// `signer` is the knot's key: it signs every new commit.
    pub fn new(signer: K256Signer, meta: PathBuf) -> Self {
        Self {
            signer,
            meta,
            registry: OnceLock::new(),
        }
    }

    fn registered(&self) -> Result<Option<&Registered>, Failure> {
        if let Some(registered) = self.registry.get() {
            return Ok(registered.as_ref());
        }
        let read = Registered::read(&self.meta)?;
        Ok(self.registry.get_or_init(|| read).as_ref())
    }

    fn registered_manifest(&self, repo: &RepoDid) -> Result<Option<Pending>, Failure> {
        let Some(Registered { registry, tip }) = self.registered()? else {
            return Ok(None);
        };
        let Some(record) = registry
            .record_of(repo)
            .filter(|record| record.retired_at.is_none())
        else {
            return Ok(None);
        };
        let body = ManifestRecord::new(
            record.owner.clone(),
            record.name.clone(),
            ManifestMeta {
                contribution_policy: Some(record.policy),
                ..Default::default()
            },
            record.created_at,
            AccountDid::from(record.owner.clone()),
        )?
        .body()?;
        Ok(Some(Pending {
            at: record.created_at,
            change: *tip,
            address: address(MANIFEST_COLLECTION, MANIFEST_RKEY)?,
            write: Planned::Put(body.as_bytes().to_vec()),
        }))
    }

    fn missing_manifest(
        &self,
        target: &Target,
        old: &BTreeMap<String, IpldCid>,
        sources: &BTreeMap<RefName, Oid>,
    ) -> Result<Option<Pending>, Failure> {
        let manifest_key = format!("{MANIFEST_COLLECTION}/{MANIFEST_RKEY}");
        if target.git_dir == self.meta
            || old.contains_key(&manifest_key)
            || legacy::holds_manifest_cob(sources)
        {
            return Ok(None);
        }
        let manifest = self.registered_manifest(&target.did)?;
        if manifest.is_none() {
            tracing::warn!(repo = %target.did, "the repo has no manifest and no live registry entry, so it migrates without one");
        }
        Ok(manifest)
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct State {
    #[serde(default)]
    processed: BTreeMap<RefName, Oid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shadow_tip: Option<Oid>,
}

impl Migration for Cob2 {
    const NAME: &'static str = "cob2";
    type State = State;

    fn warm(&self, target: &Target, state: &mut State) -> Result<Outcome, Failure> {
        let git = Repo::open(&target.git_dir)?;
        futures::executor::block_on(warm(self, target, &git, state, false))
    }

    fn cut_over(&self, target: &Target, state: &mut State) -> Result<UnixMicros, Failure> {
        let git = Repo::open(&target.git_dir)?;
        match futures::executor::block_on(warm(self, target, &git, state, true))? {
            Outcome::Warm => {}
            Outcome::Mismatch(error) => return Err(error.into()),
            Outcome::Unchanged | Outcome::Retry => {
                return Err("a source moved while the knot was starting".into());
            }
        }
        self.floor(target)
    }

    fn floor(&self, target: &Target) -> Result<UnixMicros, Failure> {
        let git = Repo::open(&target.git_dir)?;
        let new = Store::open(git.git().clone())
            .signed_tip()?
            .map(|(_, rev)| rev.timestamp());
        let old = legacy::old_tip_rev(&git)?;
        Ok(UnixMicros::new(new.max(old).unwrap_or(0)))
    }
}

fn address(collection: &str, rkey: &str) -> Result<Address, Failure> {
    Ok(Address::new(
        Nsid::new_owned(collection)?,
        Rkey::new_owned(rkey)?,
    ))
}

fn address_of(record: &RecordAddress) -> Result<Address, Failure> {
    address(record.collection().as_str(), record.rkey().as_str())
}

fn address_at(key: &str) -> Result<Address, Failure> {
    let (collection, rkey) = key
        .split_once('/')
        .ok_or_else(|| format!("MST key {key} has no collection"))?;
    address(collection, rkey)
}

fn reset(git: &Repo) -> Result<(), Failure> {
    let name = RefName::new(knot_cob2::ATPROTO_REF)?;
    if let Some(old) = git.find_ref(&name)? {
        git.update_refs(&[RefUpdate::Delete { name, old }])?;
    }
    for index in [OriginIndex::path(git.path()), RecordIndex::path(git.path())] {
        match std::fs::remove_file(index) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}

async fn warm(
    cob2: &Cob2,
    target: &Target,
    git: &Repo,
    state: &mut State,
    revalidate: bool,
) -> Result<Outcome, Failure> {
    let sources = legacy::sources(git)?;
    let store = Store::open(git.git().clone());
    let shadow = store.tip()?.map(Oid::from);
    if !revalidate && state.processed == sources && state.shadow_tip == shadow {
        return Ok(Outcome::Unchanged);
    }
    let removed = state
        .processed
        .keys()
        .any(|name| !sources.contains_key(name));
    if state.shadow_tip != shadow || removed {
        reset(git)?;
        state.processed.clear();
    }
    let signer = &cob2.signer;
    let did = Did::new_owned(target.did.as_str())?;
    let mut mst = MstIndex::default();
    let cobs = CobStore::new(git);
    let changed: Vec<&RefName> = sources
        .iter()
        .filter(|(name, tip)| state.processed.get(*name) != Some(*tip))
        .map(|(name, _)| name)
        .filter(|name| !legacy::is_old_chain(name))
        .collect();
    let mut queues = Vec::new();
    for name in changed {
        match import::unwritten(&store, legacy::cob_versions(&cobs, name)?)? {
            Some(versions) => queues.push(versions),
            None => {
                tracing::info!(repo = %target.did, cob = name.as_str(), "a COB moved under the new chain, so it's rebuilt");
                reset(git)?;
                state.processed.clear();
                mst = MstIndex::default();
                queues = sources
                    .keys()
                    .filter(|name| !legacy::is_old_chain(name))
                    .map(|name| legacy::cob_versions(&cobs, name))
                    .collect::<Result<_, _>>()?;
                break;
            }
        }
    }
    let mut unedited = BTreeMap::new();
    import::append(
        &store,
        &mut mst,
        &did,
        signer,
        import::merged(queues),
        &mut unedited,
    )
    .await?;
    let tail = legacy::chain_only_versions(git, &import::leaves(&store, &mut mst).await?).await?;
    import::append(&store, &mut mst, &did, signer, tail, &mut unedited).await?;
    let mut old = legacy::chain_leaves(git).await?;
    if let Some(manifest) = cob2.missing_manifest(target, &old, &sources)? {
        let key = manifest.address.to_string();
        let cid = manifest.cid()?;
        if import::leaves(&store, &mut mst).await?.get(&key) != Some(&cid) {
            import::append(
                &store,
                &mut mst,
                &did,
                signer,
                vec![manifest],
                &mut unedited,
            )
            .await?;
        }
        old.insert(key, cid);
    }
    if !unedited.is_empty() {
        tracing::info!(repo = %target.did, ?unedited, "migrated records without an editor, per collection");
    }

    let leaves = import::leaves(&store, &mut mst).await?;
    let origins_path = OriginIndex::path(&target.git_dir);
    let mut origins = OriginIndex::load(&origins_path);
    origins.catch_up_to_tip(&store)?;
    let differing = import::mismatches(
        &store,
        &leaves,
        &old,
        &origins,
        &legacy::social_roots(git, &sources)?,
    )?;
    state.shadow_tip = store.tip()?.map(Oid::from);
    if !differing.is_empty() {
        if legacy::sources(git)? != sources {
            return Ok(Outcome::Retry);
        }
        state.processed = sources;
        return Ok(Outcome::Mismatch(format!(
            "{} paths differ from the old chain: {}",
            differing.len(),
            differing[..differing.len().min(MISMATCHES_LOGGED)].join(", ")
        )));
    }
    origins.save(&origins_path)?;
    let blobs_path = RecordIndex::path(&target.git_dir);
    let mut blobs = RecordIndex::load(&blobs_path);
    blobs.catch_up_to_tip(&store)?;
    blobs.save(&blobs_path)?;
    state.processed = sources;
    Ok(Outcome::Warm)
}
