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

use self::import::{Pending, Planned};
use self::legacy::{Registry, RepoRegistryCob};
use crate::{Failure, Target};

const MISMATCHES_LOGGED: usize = 20;
const STAGING_REF: &str = "refs/hidden/cob2-upgrade";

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

impl Cob2 {
    pub fn migrate(&self, target: &Target) -> Result<UnixMicros, Failure> {
        let git = Repo::open(&target.git_dir)?;
        if Store::open(git.git().clone()).tip()?.is_none() {
            futures::executor::block_on(build(self, target, &git))?;
        }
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

async fn build(cob2: &Cob2, target: &Target, git: &Repo) -> Result<(), Failure> {
    let staging = RefName::new(STAGING_REF)?;
    if let Some(old) = git.find_ref(&staging)? {
        git.update_refs(&[RefUpdate::Delete {
            name: staging.clone(),
            old,
        }])?;
    }
    let sources = legacy::sources(git)?;
    let store = Store::open_at(git.git().clone(), STAGING_REF.try_into()?);
    let signer = &cob2.signer;
    let did = Did::new_owned(target.did.as_str())?;
    let mut mst = MstIndex::default();
    let cobs = CobStore::new(git);
    let queues = sources
        .keys()
        .filter(|name| !legacy::is_old_chain(name))
        .map(|name| legacy::cob_versions(&cobs, name))
        .collect::<Result<_, _>>()?;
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
    let tail = legacy::chain_only_versions(git).await?;
    import::append(&store, &mut mst, &did, signer, tail, &mut unedited).await?;
    let mut old = legacy::chain_leaves(git).await?;
    if let Some(manifest) = cob2.missing_manifest(target, &old, &sources)? {
        old.insert(manifest.address.to_string(), manifest.cid());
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
    if !unedited.is_empty() {
        tracing::info!(repo = %target.did, ?unedited, "migrated records without an editor, per collection");
    }

    let leaves = import::leaves(&store, &mut mst).await?;
    let mut origins = OriginIndex::default();
    origins.catch_up_to_tip(&store)?;
    let differing = import::mismatches(
        &store,
        &leaves,
        &old,
        &origins,
        &legacy::social_roots(git, &sources)?,
    )?;
    if !differing.is_empty() {
        return Err(format!(
            "{} paths differ from the old chain: {}",
            differing.len(),
            differing[..differing.len().min(MISMATCHES_LOGGED)].join(", ")
        )
        .into());
    }
    let Some(tip) = store.tip()?.map(Oid::from) else {
        return Ok(());
    };
    origins.save(&OriginIndex::path(&target.git_dir))?;
    let mut records = RecordIndex::default();
    records.catch_up_to_tip(&store)?;
    records.save(&RecordIndex::path(&target.git_dir))?;
    git.update_refs(&[
        RefUpdate::Create {
            name: RefName::new(knot_cob2::ATPROTO_REF)?,
            new: tip,
        },
        RefUpdate::Delete {
            name: staging,
            old: tip,
        },
    ])?;
    Ok(())
}
