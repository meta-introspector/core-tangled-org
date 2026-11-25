//! Reads the old store: social and grant COBs and the old chain.

use std::collections::BTreeMap;

use jacquard_common::types::cid::IpldCid;
use jacquard_repo::BlockStore as _;
use knot_cob::{ChangePayload, CobStore, HistoryModel, parse_cob_ref};
use knot_cob2::Address;
use knot_git::Repo;
use knot_record::chain;
use knot_record::grant::GrantCollection;
use knot_record::manifest;
use knot_types::{ChangeId, CobId, Oid, RefName, TypeName, UnixSeconds};

use super::import::{Pending, Planned};
use super::{address_at, address_of};
use crate::Failure;

mod blocklist;
mod collaborators;
mod grant;
mod members;
mod registry;
mod social;

pub use blocklist::{Blocklist, BlocklistChange, BlocklistCob};
pub use collaborators::{CollaboratorsChange, CollaboratorsCob};
pub use grant::{Accept, Effect, Entry, Grant, GrantChange, GrantList, Invite, Removal};
pub use members::{Members, MembersChange, MembersCob};
pub use registry::{
    Policy, Registration, Registry, RegistryChange, Rename, RepoRecord, RepoRef, RepoRegistryCob,
    Retired,
};
pub use social::{Creation, Editing, Erasure, Ticket, TicketChange, TicketCob};
use social::{Root, Social, SocialObject, SocialState, decode_social, is_social};

const LEGACY_PREFIX: &str = "sh.tangled.";

#[derive(Clone, Copy)]
enum Source {
    Social(HistoryModel),
    Grant(GrantCollection),
}

fn source_of(type_name: &TypeName) -> Option<Source> {
    if is_social(type_name) {
        return Some(Source::Social(HistoryModel::Convergent));
    }
    [
        GrantCollection::Member,
        GrantCollection::Collaborator,
        GrantCollection::Block,
    ]
    .into_iter()
    .find(|grant| grant.nsid() == type_name.as_str())
    .map(Source::Grant)
}

/// Collections whose records exist only on the old chain (`org.tangled.git.refs`): copied from
/// its tip, since no COB holds them.
fn chain_only(collection: &str) -> bool {
    !collection.starts_with(LEGACY_PREFIX)
        && TypeName::new(collection).map_or(true, |type_name| source_of(&type_name).is_none())
}

pub(super) fn is_old_chain(name: &RefName) -> bool {
    name.as_str() == chain::CHAIN_REF
}

/// The old chain's tip rev, in microseconds.
pub(super) fn old_tip_rev(git: &Repo) -> Result<Option<u64>, Failure> {
    Ok(chain::tip(git)?.map(|tip| tip.rev.timestamp()))
}

/// Social and grant COB refs plus the old chain, with their tips.
pub(super) fn sources(git: &Repo) -> Result<BTreeMap<RefName, Oid>, Failure> {
    Ok(git
        .references()?
        .into_iter()
        .filter(|record| {
            is_old_chain(&record.name)
                || parse_cob_ref(&record.name)
                    .is_some_and(|(type_name, _)| source_of(&type_name).is_some())
        })
        .map(|record| (record.name, record.target))
        .collect())
}

pub(super) fn holds_manifest_cob(sources: &BTreeMap<RefName, Oid>) -> bool {
    sources.keys().any(|name| {
        parse_cob_ref(name)
            .is_some_and(|(type_name, _)| type_name.as_str() == manifest::MANIFEST_COLLECTION)
    })
}

/// Every change that moved the record, folded as `SocialState::apply` does.
fn social_versions(
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
    history: HistoryModel,
) -> Result<Vec<Pending>, Failure> {
    let mut state = SocialState::default();
    let mut versions = Vec::new();
    for change in store.changes_of(type_name, object, history, None)?.changes {
        let payload = decode_social(change.payload())?;
        let before = state.object().map(SocialObject::version);
        state = state.apply(&payload);
        let Some(live) = state.object() else {
            continue;
        };
        if before == Some(live.version()) {
            continue;
        }
        let write = match live.version() {
            Some(produces) => match change.record.into_body() {
                Some(body) if body.cid() == produces => Planned::Put(body.as_bytes().to_vec()),
                _ => {
                    return Err(
                        format!("change {} carries no body for {produces}", change.id).into(),
                    );
                }
            },
            None => Planned::Erase(Some(payload.emission().author().clone())),
        };
        versions.push(Pending {
            at: change.timestamp,
            change: change.id,
            address: address_of(live.address())?,
            write,
        });
    }
    Ok(versions)
}

/// Every change that moved a grant, folded as `GrantList` does; Accept never moves one.
fn grant_versions<C: GrantChange + ChangePayload>(
    store: &CobStore,
    type_name: &TypeName,
    object: CobId,
    collection: GrantCollection,
) -> Result<Vec<Pending>, Failure> {
    let mut list = GrantList::empty();
    let mut versions = Vec::new();
    for change in store
        .changes_of(type_name, object, HistoryModel::Linear, None)?
        .changes
    {
        let payload = C::decode(change.payload())?;
        if !list.would_change(&payload) {
            continue;
        }
        let write = match payload.effect() {
            Effect::Admit(grant) => {
                knot_record::grant::bodies([(&grant.subject, grant.created_at)], collection)
                    .into_values()
                    .next()
                    .map(|body| Planned::Put(body.as_bytes().to_vec()))
            }
            Effect::Revoke(_) => Some(Planned::Erase(None)),
            Effect::Noop(_) => None,
        };
        let key = knot_record::grant::record_key(payload.subject(), collection);
        list = list.apply_change(&payload);
        // the old path skips subjects that aren't valid record keys, too
        let (Some(write), Ok(key)) = (write, key) else {
            continue;
        };
        versions.push(Pending {
            at: change.timestamp,
            change: change.id,
            address: address_at(key.as_str())?,
            write,
        });
    }
    Ok(versions)
}

/// Every version a social or grant COB ref holds; nothing for any other ref.
pub(super) fn cob_versions(store: &CobStore, name: &RefName) -> Result<Vec<Pending>, Failure> {
    let Some((type_name, object)) = parse_cob_ref(name) else {
        return Ok(Vec::new());
    };
    match source_of(&type_name) {
        Some(Source::Social(history)) => social_versions(store, &type_name, object, history),
        Some(Source::Grant(collection @ GrantCollection::Member)) => {
            grant_versions::<MembersChange>(store, &type_name, object, collection)
        }
        Some(Source::Grant(collection @ GrantCollection::Collaborator)) => {
            grant_versions::<CollaboratorsChange>(store, &type_name, object, collection)
        }
        Some(Source::Grant(collection @ GrantCollection::Block)) => {
            grant_versions::<BlocklistChange>(store, &type_name, object, collection)
        }
        None => Ok(Vec::new()),
    }
}

/// Chain-only records whose tip version differs between the old chain and `shadow`. They're
/// knot-managed, so the old chain's version overwrites whatever `shadow` holds, and one gone from
/// the old chain is hard-deleted.
pub(super) async fn chain_only_versions(
    git: &Repo,
    shadow: &BTreeMap<String, IpldCid>,
) -> Result<Vec<Pending>, Failure> {
    let Some(tip) = chain::tip(git)? else {
        return Ok(Vec::new());
    };
    let tree = chain::load_tree(git, &tip);
    let old: BTreeMap<String, IpldCid> = tree
        .leaves()
        .await?
        .into_iter()
        .map(|(key, cid)| (key.to_string(), cid))
        .filter(|(key, _)| {
            key.split_once('/')
                .is_some_and(|(collection, _)| chain_only(collection))
        })
        .collect();
    let at = UnixSeconds::new((tip.rev.timestamp() / 1_000_000) as i64);
    let change = ChangeId::new(tip.git);
    let mut versions = Vec::new();
    for (key, cid) in &old {
        if shadow.get(key) == Some(cid) {
            continue;
        }
        let bytes = tree
            .storage()
            .get(cid)
            .await?
            .ok_or_else(|| format!("the old chain lacks the block for {key}"))?;
        versions.push(Pending {
            at,
            change,
            address: address_at(key)?,
            write: Planned::Put(bytes.to_vec()),
        });
    }
    for key in shadow.keys() {
        let gone = key
            .split_once('/')
            .is_some_and(|(collection, _)| chain_only(collection))
            && !old.contains_key(key);
        if gone {
            versions.push(Pending {
                at,
                change,
                address: address_at(key)?,
                write: Planned::Delete,
            });
        }
    }
    Ok(versions)
}

/// The old chain's tip leaves, legacy collections aside.
pub(super) async fn chain_leaves(git: &Repo) -> Result<BTreeMap<String, IpldCid>, Failure> {
    Ok(chain::leaves(git)
        .await?
        .into_iter()
        .map(|(key, cid)| (key.as_str().to_owned(), cid))
        .filter(|(key, _)| !key.starts_with(LEGACY_PREFIX))
        .collect())
}

/// The root record address of every social COB among `sources`.
pub(super) fn social_roots(
    git: &Repo,
    sources: &BTreeMap<RefName, Oid>,
) -> Result<Vec<Address>, Failure> {
    let cobs = CobStore::new(git);
    let mut roots = Vec::new();
    for name in sources.keys() {
        let Some((type_name, object)) = parse_cob_ref(name) else {
            continue;
        };
        if !is_social(&type_name) {
            continue;
        }
        if let Some(root) = cobs.root_address::<Root>(object)? {
            roots.push(address_of(&root)?);
        }
    }
    Ok(roots)
}
