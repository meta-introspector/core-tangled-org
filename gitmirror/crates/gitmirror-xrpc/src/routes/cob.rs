use axum::extract::State;
use gix::bstr::ByteSlice as _;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::ToSmolStr as _;
use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::string::{Cid, Datetime, Did};
use knot_cob::{CobId, CobStore, HistoryModel, TypeName};
use knot_cobs::{Social as _, SocialChange};
use knot_types::Oid;
use lexicons::sh_tangled::repo::list_cob_versions;

use crate::{AppState, error::XrpcError, metrics::BlockingKind};

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;

fn internal(e: impl std::fmt::Display) -> XrpcError {
    XrpcError::Internal(e.to_string())
}

pub(crate) async fn list_cob_versions(
    State(state): State<AppState>,
    ExtractXrpc(args): ExtractXrpc<list_cob_versions::ListCobVersionsRequest>,
) -> Result<XrpcResponse<list_cob_versions::ListCobVersionsRequest>, XrpcError> {
    let uri = args.uri;
    let invalid = |m: &str| XrpcError::InvalidRequest(m.to_owned());
    let AtIdentifier::Did(did) = uri.authority() else {
        return Err(invalid("the URI's authority must be a DID"));
    };
    let did = Did::new_owned(did.as_str()).map_err(|_| invalid("invalid DID"))?;
    tracing::Span::current().record("repo", did.as_str());
    let (Some(collection), Some(rkey)) = (uri.collection(), uri.rkey()) else {
        return Err(invalid("the URI must name a record"));
    };
    if !knot_cobs::social_collections()
        .iter()
        .any(|social| social.as_str() == collection.as_str())
    {
        return Err(XrpcError::InvalidRequest(format!(
            "{collection} isn't a versioned collection"
        )));
    }
    let type_name = TypeName::new(collection.as_str()).map_err(internal)?;
    let rkey = rkey.as_str().to_owned();
    let newest_first = match args.order.as_deref() {
        None | Some("" | "asc") => false,
        Some("desc") => true,
        Some(_) => return Err(invalid("order must be 'asc' or 'desc'")),
    };
    let limit = args.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(XrpcError::InvalidRequest(format!(
            "limit must be between 1 and {MAX_LIMIT}"
        )));
    }
    let limit = limit as usize;
    let offset = args
        .cursor
        .as_deref()
        .map(|cursor| {
            cursor
                .parse::<usize>()
                .map_err(|_| XrpcError::InvalidRequest(format!("invalid cursor {cursor:?}")))
        })
        .transpose()?
        .unwrap_or(0);
    let path = state.layout.repo_path(&did);
    if !path.exists() {
        return Err(XrpcError::RepoNotFound {
            detail: format!("no mirror at {}", path.display()),
        });
    }

    crate::metrics::blocking(BlockingKind::Git, move || {
        let repo = knot_git::Repo::open(&path).map_err(|e| XrpcError::RepoNotFound {
            detail: e.to_string(),
        })?;
        let object = object_at(&repo, &type_name, &rkey)?
            .ok_or_else(|| XrpcError::NotFound(format!("no record at {}", uri.as_str())))?;
        let changes = CobStore::new(&repo)
            .changes_of(&type_name, object, HistoryModel::Convergent, None)
            .map_err(internal)?
            .changes;
        let total = changes.len();
        let end = offset.saturating_add(limit).min(total);
        let versions = (offset.min(end)..end)
            .map(|at| &changes[if newest_first { total - 1 - at } else { at }])
            .map(|change| {
                let payload = knot_cobs::decode_social(change.payload()).map_err(internal)?;
                let emission = payload.emission();
                Ok(list_cob_versions::Version {
                    change_id: change.id.to_smolstr(),
                    cid: emission.produces().map(|cid| Cid::ipld(cid.cid())),
                    created_at: Datetime::new(
                        chrono::DateTime::from_timestamp(emission.at().get(), 0)
                            .unwrap_or_default()
                            .fixed_offset(),
                    ),
                    editor: Did::new_owned(emission.author().as_str()).map_err(internal)?,
                    extra_data: Default::default(),
                })
            })
            .collect::<Result<Vec<_>, XrpcError>>()?;
        Ok(list_cob_versions::ListCobVersionsOutput {
            cursor: (end < total).then(|| end.to_smolstr()),
            total: Some(total as i64),
            uri,
            versions,
            extra_data: Default::default(),
        })
    })
    .await
    .map_err(internal)?
    .map(XrpcResponse)
}

/// The object the knot serves at `collection/rkey`: among roots that open that address,
/// the lowest `(number, created_at, id)`, as knot-index's `RepoSocial::settle` picks.
fn object_at(
    repo: &knot_git::Repo,
    type_name: &TypeName,
    rkey: &str,
) -> Result<Option<CobId>, XrpcError> {
    let git = repo.git();
    let prefix = format!("refs/cobs/{}/", type_name.as_str());
    let refs = git.references().map_err(internal)?;
    let mut best = None;
    for reference in refs.prefixed(prefix.as_str()).map_err(internal)? {
        let reference = reference.map_err(internal)?;
        let name = reference.name().as_bstr();
        let Some(object) = name
            .strip_prefix(prefix.as_bytes())
            .and_then(|hex| Oid::from_hex(hex.to_str().ok()?).ok())
            .map(CobId::new)
        else {
            continue;
        };
        let Some(SocialChange::Open { creation, .. }) = root_payload(git, object)? else {
            continue;
        };
        if creation.address.rkey().as_str() != rkey {
            continue;
        }
        let key = (creation.number, creation.created_at, object);
        if best.is_none_or(|best| key < best) {
            best = Some(key);
        }
    }
    Ok(best.map(|(.., object)| object))
}

/// The root change's payload; the object's id is its root commit.
fn root_payload(
    git: &gix::Repository,
    object: CobId,
) -> Result<Option<knot_cobs::AnySocialChange>, XrpcError> {
    let Some(commit) = git
        .find_object(object.oid().object_id())
        .ok()
        .and_then(|found| found.try_into_commit().ok())
    else {
        return Ok(None);
    };
    let tree = commit.tree().map_err(internal)?;
    let Some(entry) = tree.find_entry("payload") else {
        return Ok(None);
    };
    let blob = entry.object().map_err(internal)?;
    Ok(knot_cobs::decode_social(&blob.data).ok())
}
