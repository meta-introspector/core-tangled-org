use std::sync::Arc;
use std::time::Duration;

use axum::response::Response;
use http::HeaderMap;
use knot_acl::Viewer;
use knot_cob::WriteContext;
use knot_cobs::{
    Creation, Editing, Erasure, IndexerAllow, IndexerAllowChange, IndexerBlocks,
    IndexerBlocksChange, Opening, SocialChange,
};
use knot_index::LeaseBounds;
use knot_record::indexers::{
    AllowRecord, BLOCKS_RKEY, BlocksRecord, allow_collection, allow_rkey, blocked_of,
    blocks_collection,
};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{
    AccountDid, Indexer, Nsid, RecordAddress, RecordRkey, RepoDid, ServiceDid, TypeName,
    UnixSeconds, Visibility,
};
use serde::Deserialize;

use super::{
    Doing, Ledger, Stamp, SwapInput, creator_session, decoded, kind_matches, next_number,
    object_at, on_repo, open_at, ready, session, standing, standing_origin, typed, wrote,
};
use crate::error::XrpcError;
use crate::{XrpcState, run_blocking};

const ENTRY_OWNER_ONLY: &str = "only the repository's owner can change an indexer's entry";

fn blocks_address() -> RecordAddress {
    RecordAddress::new(
        blocks_collection(),
        RecordRkey::new(BLOCKS_RKEY).expect("blocks rkey is a valid record key"),
    )
}

fn entry_address(indexer: &ServiceDid) -> Result<RecordAddress, XrpcError> {
    allow_rkey(indexer)
        .map(|rkey| RecordAddress::new(allow_collection(), rkey))
        .map_err(|_| XrpcError::invalid_request(format!("{indexer} doesn't fit as a record key")))
}

fn indexer_did(rkey: Option<RecordRkey>) -> Result<ServiceDid, XrpcError> {
    let rkey = rkey.ok_or_else(|| {
        XrpcError::invalid_request(
            "an indexer entry's record key is the indexer's DID, send that DID as the rkey",
        )
    })?;
    ServiceDid::new(rkey.as_str()).map_err(|_| {
        XrpcError::invalid_request(format!(
            "an indexer entry's record key is the indexer's DID, and {} isn't one",
            rkey.as_str()
        ))
    })
}

fn refresh_indexers<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
) -> Result<(), XrpcError> {
    ledger
        .state
        .index
        .refresh_indexers(ledger.repo())
        .map_err(|error| {
            XrpcError::internal(format!(
                "repo {} wrote its indexer records but the index couldn't read them back: {error}",
                ledger.repo()
            ))
        })
}

// the defaults go in as the owner's entries, and the blocks start empty
pub(crate) async fn open_indexer_lists<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: AccountDid,
    viewer: &Viewer,
    repo: RepoDid,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let blocks = BlocksRecord::new(Vec::new(), now, actor.clone())?.body()?;
    let opened = creator_session(state, actor.clone(), viewer, repo.clone(), now).await?;
    open_at(
        state,
        opened,
        blocks_address(),
        None,
        blocks,
        IndexerBlocks,
        |_, _| Ok(None),
    )
    .await?;
    for indexer in state.indexers.iter() {
        let record = AllowRecord::new(indexer, now, actor.clone())?.body()?;
        let opened = creator_session(state, actor.clone(), viewer, repo.clone(), now).await?;
        let address = entry_address(indexer.did())?;
        open_at(
            state,
            opened,
            address,
            None,
            record,
            IndexerAllow,
            |_, _| Ok(None),
        )
        .await?;
    }
    let index = Arc::clone(&state.index);
    run_blocking(move || {
        index.refresh_indexers(&repo).map_err(|error| {
            XrpcError::internal(format!(
                "repo {repo} has its indexer records but the index couldn't read them: {error}"
            ))
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    lxm: Vec<Nsid>,
    #[serde(default)]
    ttl: Option<u64>,
    #[serde(rename = "createdAt", default)]
    _created_at: Option<serde::de::IgnoredAny>,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
}

fn drafted_indexer(
    did: ServiceDid,
    draft: AllowDraft,
    bounds: LeaseBounds,
) -> Result<Indexer, XrpcError> {
    let unread = draft
        .lxm
        .iter()
        .find(|method| !crate::indexer_may_call(method.as_str()));
    if let Some(method) = unread {
        return Err(XrpcError::invalid_request(format!(
            "indexers can only be given read methods, and {method} isn't one"
        )));
    }
    let ttl = draft.ttl.map(Duration::from_secs);
    if let Some(ttl) = ttl
        && !bounds.contains(ttl)
    {
        return Err(XrpcError::invalid_request(format!(
            "a ttl is between {} and {} seconds on this knot, and {} isn't",
            bounds.min.get().as_secs(),
            bounds.max.get().as_secs(),
            ttl.as_secs()
        )));
    }
    Indexer::new(did, draft.lxm)
        .map(|indexer| indexer.with_ttl(ttl))
        .map_err(|error| XrpcError::invalid_request(error.to_string()))
}

async fn require_listening<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    did: &ServiceDid,
) -> Result<(), XrpcError> {
    match state.atproto.resolve_identity(&AccountDid::from(did)).await {
        Ok(identity) if identity.listens_as_indexer() => Ok(()),
        Ok(_) => Err(XrpcError::invalid_request(format!(
            "{did} publishes no #tangled_indexer service, so it can't be an indexer"
        ))),
        Err(error) => Err(XrpcError::invalid_request(format!(
            "{did} doesn't resolve to a did document: {error}"
        ))),
    }
}

pub(super) async fn allow_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    rkey: Option<RecordRkey>,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = allow_collection();
    let did = indexer_did(rkey)?;
    let draft = typed::<AllowDraft>(record, &collection)?;
    kind_matches(draft.kind.as_ref(), &collection)?;
    let indexer = drafted_indexer(did.clone(), draft, state.index.lease_bounds())?;
    let session = session(state, headers, method, repo).await?;
    if ready(state.index.visibility_of(session.repo()), "registry")? != Some(Visibility::Private) {
        return Err(XrpcError::invalid_request(
            "only a private repo has indexers to allow",
        ));
    }
    if !ready(
        state.index.can_access(session.repo(), &session.actor),
        "access",
    )? {
        return Err(crate::reads::repo_not_found());
    }
    require_listening(state, &did).await?;
    let address = entry_address(&did)?;
    let record = AllowRecord::new(&indexer, session.now, session.actor.clone())?.body()?;
    let produces = record.cid();
    on_repo(state, session, move |ledger, cx| {
        let blocked = ready(
            ledger.state.index.blocked_indexers(ledger.repo()),
            "indexer",
        )?;
        if blocked.contains(&did) {
            return Err(XrpcError::forbidden(format!(
                "{did} is blocked on this repo, and only the owner can unblock it"
            )));
        }
        match object_at(&ledger.social(), &address) {
            Ok(_) => {
                return Err(XrpcError::conflict(format!(
                    "{did} already has an entry at {}",
                    address.at_uri(ledger.repo())
                )));
            }
            Err(missing) if missing.status() == http::StatusCode::NOT_FOUND => {}
            Err(other) => return Err(other),
        }
        let number = next_number(&ledger.social(), address.collection())?;
        let change: IndexerAllowChange = SocialChange::Open {
            creation: Creation {
                address: address.clone(),
                author: cx.actor().clone(),
                number,
                parent: None,
                created_at: ledger.now,
                produces,
            },
            body: IndexerAllow,
        };
        let (_, tip, head) = ledger.write(cx, &address, change, Doing::Open { body: &record })?;
        refresh_indexers(ledger)?;
        Ok(wrote(ledger.repo(), &address, produces, &head).by(tip))
    })
    .await
}

pub(super) async fn allow_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = allow_collection();
    let (repo, rkey, from) = swap.edit_of(&collection)?;
    let did = indexer_did(Some(rkey))?;
    let draft = typed::<AllowDraft>(record, &collection)?;
    kind_matches(draft.kind.as_ref(), &collection)?;
    let indexer = drafted_indexer(did.clone(), draft, state.index.lease_bounds())?;
    let session = session(state, headers, method, repo).await?;
    if !Opening::Ownership.decide(session.permission()).is_allowed() {
        return Err(XrpcError::forbidden(ENTRY_OWNER_ONLY));
    }
    require_listening(state, &did).await?;
    let address = entry_address(&did)?;
    on_repo(state, session, move |ledger, cx| {
        let (object, live) = standing(ledger, &address)?;
        let record = AllowRecord::new(
            &indexer,
            decoded::<Stamp>(&standing_origin(ledger, &address)?)?.created_at(),
            cx.actor().clone(),
        )?
        .body()?;
        let produces = record.cid();
        if live.cid() == produces && from == produces {
            return Ok(wrote(ledger.repo(), &address, produces, &ledger.head()?));
        }
        let change: IndexerAllowChange = SocialChange::Edit {
            editing: Editing {
                author: cx.actor().clone(),
                from,
                produces,
                edited_at: ledger.now,
            },
            body: IndexerAllow,
        };
        let (_, tip, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        refresh_indexers(ledger)?;
        Ok(wrote(ledger.repo(), &address, produces, &head).by(tip))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BlocksDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    indexers: Vec<ServiceDid>,
    #[serde(rename = "createdAt", default)]
    _created_at: Option<serde::de::IgnoredAny>,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
}

pub(super) async fn blocks_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = blocks_collection();
    let (repo, rkey, from) = swap.edit_of(&collection)?;
    if rkey.as_str() != BLOCKS_RKEY {
        return Err(XrpcError::invalid_request(format!(
            "the indexer blocks' record key is `{BLOCKS_RKEY}`, not {rkey}"
        )));
    }
    let draft = typed::<BlocksDraft>(record, &collection)?;
    kind_matches(draft.kind.as_ref(), &collection)?;
    let blocked = blocked_of(draft.indexers)
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let session = session(state, headers, method, repo).await?;
    super::settings_authority(session.permission())?;
    on_repo(state, session, move |ledger, cx| {
        let address = blocks_address();
        let (object, live) = standing(ledger, &address)?;
        let cut_off = newly_blocked(ledger, &blocked)?;
        let record = BlocksRecord::new(
            blocked,
            decoded::<Stamp>(&standing_origin(ledger, &address)?)?.created_at(),
            cx.actor().clone(),
        )?
        .body()?;
        let produces = record.cid();
        if live.cid() == produces && from == produces {
            return Ok(wrote(ledger.repo(), &address, produces, &ledger.head()?));
        }
        let change: IndexerBlocksChange = SocialChange::Edit {
            editing: Editing {
                author: cx.actor().clone(),
                from,
                produces,
                edited_at: ledger.now,
            },
            body: IndexerBlocks,
        };
        let (_, tip, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        refresh_indexers(ledger)?;
        for (indexer, expiry) in cut_off {
            ledger.state.index.drop_lease(ledger.repo(), &indexer);
            if let Some(expiry) = expiry {
                ledger
                    .state
                    .notify
                    .dropped(&indexer, ledger.repo().clone(), expiry);
            }
        }
        Ok(wrote(ledger.repo(), &address, produces, &head).by(tip))
    })
    .await
}

// read before the write because a blocked indexer's lease stops showing once the block lands
fn newly_blocked<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    blocked: &[ServiceDid],
) -> Result<Vec<(ServiceDid, Option<UnixSeconds>)>, XrpcError> {
    let index = &ledger.state.index;
    let before = ready(index.blocked_indexers(ledger.repo()), "indexer")?;
    Ok(blocked
        .iter()
        .filter(|did| !before.contains(did))
        .map(|did| {
            let expiry = index.lease_expiry(ledger.repo(), did, ledger.now);
            (did.clone(), expiry)
        })
        .collect())
}

fn erase_allow<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    cx: &WriteContext<'_>,
    indexer: &ServiceDid,
) -> Result<(), XrpcError> {
    let address = entry_address(indexer)?;
    let (object, live) = standing(ledger, &address)?;
    let from = live.cid();
    let change: IndexerAllowChange = SocialChange::Erase {
        erasure: Erasure {
            author: cx.actor().clone(),
            from,
            erased_at: ledger.now,
        },
    };
    ledger.write(cx, &address, change, Doing::Erase { object, from })?;
    Ok(())
}

pub(super) fn erase_indexers_by<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    cx: &WriteContext<'_>,
    editor: &AccountDid,
) -> Result<(), XrpcError> {
    let index = &ledger.state.index;
    let entries = ready(index.indexer_entries_by(ledger.repo(), editor), "indexer")?;
    if entries.is_empty() {
        return Ok(());
    }
    let mut revoking = Vec::new();
    let erased = entries.iter().try_for_each(|indexer| {
        let did = indexer.did();
        let expiry = index.lease_expiry(ledger.repo(), did, ledger.now);
        revoking.push((did, expiry));
        erase_allow(ledger, cx, did)
    });
    let refreshed = refresh_indexers(ledger);
    for (did, expiry) in revoking {
        index.drop_lease(ledger.repo(), did);
        if let Some(expiry) = expiry {
            ledger
                .state
                .notify
                .dropped(did, ledger.repo().clone(), expiry);
        }
    }
    erased.and(refreshed)
}

// going public is one way, the indexer records just go and nobody gets a lapse notice
pub(super) fn erase_indexer_records<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    cx: &WriteContext<'_>,
) -> Result<(), XrpcError> {
    let index = &ledger.state.index;
    let entries = ready(index.indexer_entries(ledger.repo()), "indexer")?;
    for indexer in entries {
        erase_allow(ledger, cx, indexer.did())?;
    }
    let address = blocks_address();
    let (object, live) = standing(ledger, &address)?;
    let from = live.cid();
    let change: IndexerBlocksChange = SocialChange::Erase {
        erasure: Erasure {
            author: cx.actor().clone(),
            from,
            erased_at: ledger.now,
        },
    };
    ledger.write(cx, &address, change, Doing::Erase { object, from })?;
    refresh_indexers(ledger)?;
    index.drop_repo_leases(ledger.repo());
    Ok(())
}
