use std::collections::BTreeMap;
use std::sync::Arc;

use knot_acl::ReadGrant;
use knot_git::{RefClass, RefUpdate, Repo, RepoRefs};
use knot_record::chain;
use knot_runtime::{Clock, HttpTransport};
use knot_storage::{RefStore, RefUpdateError, StorageError};
use knot_types::{Oid, RefName, RepoDid, UnixSeconds};

use crate::XrpcState;
use crate::git::KEEP_PREFIX;

#[derive(Debug, thiserror::Error)]
pub enum MigrateError {
    #[error(transparent)]
    Cob(#[from] knot_cob::CobError),
    #[error(transparent)]
    Chain(#[from] chain::ChainError),
    #[error(transparent)]
    Git(#[from] knot_git::GitError),
    #[error(transparent)]
    Frames(#[from] crate::firehose::UnstampedFrames),
    #[error("the signing key wouldn't load for the legacy sweep: {0}")]
    Key(#[from] knot_secrets::SecretsError),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    RefUpdate(#[from] RefUpdateError),
}

const LEGACY_COLLECTIONS: [&str; 4] = [
    "sh.tangled.git.ref",
    "sh.tangled.knot.member",
    "sh.tangled.knot.block",
    "sh.tangled.repo.collaborator",
];

pub fn legacy_meta_refs(meta: &Repo) -> Result<usize, MigrateError> {
    Ok(knot_cob::migrate_legacy_refs(meta)?)
}

pub fn legacy_state<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
) -> Result<usize, MigrateError> {
    let meta = state.repos.open_meta(&state.knot_did)?;
    let mut swept = knot_cob::migrate_legacy_refs(&meta)?;
    swept += sweep_legacy_records(state, &meta, &state.knot_repo)?;
    swept += state
        .index
        .hosted_repos()
        .into_iter()
        .map(|repo| noted(state, repo))
        .sum::<usize>();
    Ok(swept)
}

fn noted<H: HttpTransport, C: Clock>(state: &Arc<XrpcState<H, C>>, repo: RepoDid) -> usize {
    match swept_repo(state, &repo) {
        Ok(count) => count,
        Err(error) => {
            tracing::warn!(
                repo = %repo,
                %error,
                "the legacy sweep left this repo alone; its records and refs stay as they are"
            );
            0
        }
    }
}

fn swept_repo<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<usize, MigrateError> {
    let refs = RepoRefs::shared(state.repos.open(&ReadGrant::internal(repo.clone()))?);
    let mut swept = refs.with_repo(knot_cob::migrate_legacy_refs)?;
    swept += normalize_keep_refs(&refs)?;
    swept += refs.with_repo(drop_hidden_refs)?;
    swept += refs.with_repo(|git| sweep_legacy_records(state, git, repo))?;
    Ok(swept)
}

fn sweep_legacy_records<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
) -> Result<usize, MigrateError> {
    if chain::tip(git)?.is_none() {
        return Ok(0);
    }
    let now: UnixSeconds = state.now();
    let records = chain::in_tree(BTreeMap::new());
    let collections: Vec<_> = LEGACY_COLLECTIONS
        .iter()
        .map(|nsid| knot_types::RecordCollection::new(*nsid).expect("literal NSID parses"))
        .collect();
    let signer = state.secrets.signer(&state.knot_did)?;
    let feed = crate::firehose::feed_of(state, did);
    let mut emit = feed.emit(did, now);
    let chunks = futures::executor::block_on(chain::settle(
        git,
        did,
        &collections,
        &records,
        &signer,
        &mut *emit,
        now,
    ))?;
    emit.finish()?;
    Ok(chunks.len())
}

fn normalize_keep_refs(refs: &RepoRefs) -> Result<usize, MigrateError> {
    let current: BTreeMap<RefName, Oid> = refs
        .list()?
        .into_iter()
        .map(|record| (record.name, record.target))
        .collect();
    let (renamed, updates) = knot_git::rename_updates(&current, normalized_keep_name);
    if !updates.is_empty() {
        refs.update(&updates)?;
    }
    Ok(renamed)
}

fn drop_hidden_refs(git: &Repo) -> Result<usize, MigrateError> {
    let deletes: Vec<_> = git
        .references()?
        .into_iter()
        .filter(|record| RefClass::of(&record.name) == RefClass::Hidden)
        .map(|record| RefUpdate::Delete {
            name: record.name,
            old: record.target,
        })
        .collect();
    if !deletes.is_empty() {
        git.update_refs(&deletes)?;
    }
    Ok(deletes.len())
}

fn normalized_keep_name(name: &RefName) -> Option<RefName> {
    let rest = name.as_str().strip_prefix(KEEP_PREFIX)?;
    let components: Vec<_> = rest
        .split('/')
        .map(modernized_component)
        .collect::<Option<_>>()?;
    let joined = components.join("/");
    (joined != rest)
        .then(|| format!("{KEEP_PREFIX}{joined}"))
        .and_then(|modern| RefName::new(modern).ok())
}

fn modernized_component(component: &str) -> Option<String> {
    let decoded = percent_decode(component)?;
    let modern = match knot_types::TypeName::new(&decoded) {
        Ok(type_name) => knot_cob::modernized_type_of(&type_name)
            .map(|modern| modern.as_str().to_string())
            .unwrap_or_else(|| {
                decoded
                    .strip_prefix("sh.tangled.")
                    .map(|rest| format!("org.tangled.{rest}"))
                    .unwrap_or(decoded.clone())
            }),
        Err(_) => decoded,
    };
    Some(crate::git::encode_ref_component(&modern))
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let pair = bytes.get(at + 1..at + 3)?;
                let high = (pair[0] as char).to_digit(16)?;
                let low = (pair[1] as char).to_digit(16)?;
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}
