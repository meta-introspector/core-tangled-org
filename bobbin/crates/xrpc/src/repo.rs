use axum::{
    Json,
    response::{IntoResponse, Response},
};
use bobbin_resolver::MiniDoc;
use http::{HeaderValue, header::CACHE_CONTROL};
use jacquard_common::{DefaultStr, types::ident::AtIdentifier};
use serde::Serialize;

use crate::{
    AppState, Seen, XrpcError,
    auth::Admitted,
    authors, fetch,
    view::{self, build_profile_basic, build_repo_view_basic},
};
use bobbin_types::record::RecordBody;
use bobbin_types::{
    edges::ticket_editor,
    ids::owner_did_from_aturi,
    org_tangled::{
        git::refs::{Refs, RefsRecord},
        repo::{
            Language,
            manifest::{Manifest, ManifestRecord},
        },
        temp::identity::resolve_actor::ResolveActorRequest,
        temp::repo::get_repo_by_name::{self, GitInfo},
        track::{
            TicketViewDetailed, TicketViewDetailedBody, TicketViewDetailedTangledLabelsItem,
            TicketViewDetailedTitle, get_ticket_view,
            ticket::{Ticket, TicketBody, TicketRecord, TicketTangledLabelsItem, TicketTitle},
        },
    },
};
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::types::did::Did;
use jacquard_common::types::value::to_data;

pub(crate) async fn get_repo_by_name(
    Seen(state): Seen,
    ExtractXrpc(params): ExtractXrpc<get_repo_by_name::GetRepoByNameRequest>,
) -> Result<XrpcResponse<get_repo_by_name::GetRepoByNameRequest>, XrpcError> {
    let repo_did = crate::repo_did(
        &state.claims,
        &state.edges,
        &params.owner,
        params.name.as_str(),
    )
    .ok_or(XrpcError::NotFound)?;
    let (repo, _) = repo_view(&state, &repo_did).await?;
    Ok(XrpcResponse(repo))
}

async fn repo_view(
    state: &AppState,
    repo_did: &Did<DefaultStr>,
) -> Result<(get_repo_by_name::GetRepoByNameOutput, Did<DefaultStr>), XrpcError> {
    let admitted = admit(state, repo_did)?;
    let (manifest_uri, refs_uri) = (view::manifest_uri(repo_did), view::refs_uri(repo_did));
    let (manifest, knot, refs) = tokio::join!(
        fetch::<ManifestRecord, Manifest>(state, &manifest_uri),
        admitted.knot(&state.identity),
        fetch::<RefsRecord, Refs>(state, &refs_uri),
    );
    let (body, manifest) = manifest?;
    let refs = match refs {
        Ok((_, refs)) => Some(refs),
        Err(XrpcError::NotFound) => None,
        Err(e) => return Err(e),
    };
    let owner = manifest.declaration.owner.clone();
    Ok((
        repo_name_output(state, repo_did, &body, &manifest, knot.ok().flatten(), refs)?,
        owner,
    ))
}

pub(super) fn admit(state: &AppState, did: &Did<DefaultStr>) -> Result<Admitted, XrpcError> {
    let viewer = state.edges.viewer();
    state
        .private
        .admit(did, viewer.as_ref())
        .ok_or(XrpcError::NotFound)
}

pub(super) fn repo_name_output(
    state: &AppState,
    repo_did: &Did,
    body: &RecordBody,
    manifest: &Manifest,
    knot: Option<String>,
    refs: Option<Refs>,
) -> Result<get_repo_by_name::GetRepoByNameOutput, XrpcError> {
    Ok(get_repo_by_name::GetRepoByNameOutput {
        uri: body.uri.clone(),
        cid: Some(body.cid.clone()),
        value: to_data(manifest).map_err(|e| XrpcError::Internal(e.to_string()))?,
        knot: knot.map(Into::into),
        git: refs.map(|refs| GitInfo {
            default_branch: refs.default_branch,
            is_empty: refs.refs.is_empty(),
            languages: repo_languages(state, repo_did),
            extra_data: Default::default(),
        }),
        extra_data: Default::default(),
    })
}

#[derive(Serialize)]
struct ResolvedActor {
    actor: MiniDoc,
    #[serde(skip_serializing_if = "Option::is_none")]
    repo: Option<get_repo_by_name::GetRepoByNameOutput>,
}

pub(crate) async fn resolve_actor(
    Seen(state): Seen,
    ExtractXrpc(params): ExtractXrpc<ResolveActorRequest>,
) -> Result<Response, XrpcError> {
    if let AtIdentifier::Did(did) = &params.identifier
        && catalogued_repo(&state, did)
    {
        if params.name.is_none() && shown(&state, did) {
            let (repo, owner, private) = visible_repo_view(&state, did).await?;
            let actor = identity_doc(&state, &AtIdentifier::Did(owner)).await?;
            return Ok(actor_response(actor, Some(repo), private));
        }
        identity_doc(&state, &params.identifier).await?;
        return Err(XrpcError::NotFound);
    }

    let actor = identity_doc(&state, &params.identifier).await?;
    if catalogued_repo(&state, &actor.did) {
        return Err(XrpcError::NotFound);
    }
    let Some(name) = params.name else {
        // repo dids have no handle, so a handle-less did hydrant can't place counts as a repo
        if actor.handle.as_str() == "handle.invalid"
            && state.identity.is_repo_did(&actor.did).await != Some(false)
        {
            return Err(XrpcError::NotFound);
        }
        return Ok(actor_response(actor, None, false));
    };
    let did = crate::repo_did(&state.claims, &state.edges, &actor.did, name.as_str())
        .ok_or(XrpcError::NotFound)?;
    let (repo, _, private) = visible_repo_view(&state, &did).await?;
    Ok(actor_response(actor, Some(repo), private))
}

pub(crate) async fn identity_doc(
    state: &AppState,
    identifier: &AtIdentifier<DefaultStr>,
) -> Result<MiniDoc, XrpcError> {
    if let AtIdentifier::Did(did) = identifier {
        if let Ok(admitted) = admit(state, did) {
            return Ok(admitted.minidoc(&state.identity).await?);
        }
        // keep the same upstream errors as an unknown did without returning its document
        state.identity.resolve_minidoc(identifier).await?;
        return Err(XrpcError::NotFound);
    }

    let doc = state.identity.resolve_minidoc(identifier).await?;
    if state.private.contains(&doc.did) {
        return Err(XrpcError::NotFound);
    }
    Ok(doc)
}

fn catalogued_repo(state: &AppState, did: &Did<DefaultStr>) -> bool {
    state.private.contains(did) || state.claims.is_claimed(&view::manifest_uri(did))
}

fn shown(state: &AppState, did: &Did<DefaultStr>) -> bool {
    if state.private.contains(did) {
        state.private.permits(did, state.edges.viewer().as_ref())
    } else {
        state.claims.is_claimed(&view::manifest_uri(did))
    }
}

async fn visible_repo_view(
    state: &AppState,
    did: &Did<DefaultStr>,
) -> Result<(get_repo_by_name::GetRepoByNameOutput, Did<DefaultStr>, bool), XrpcError> {
    if !shown(state, did) {
        return Err(XrpcError::NotFound);
    }
    let private = state.private.contains(did);
    let (repo, owner) = repo_view(state, did).await.map_err(|error| match error {
        XrpcError::Refused => XrpcError::NotFound,
        error => error,
    })?;
    Ok((repo, owner, private))
}

fn actor_response(
    actor: MiniDoc,
    repo: Option<get_repo_by_name::GetRepoByNameOutput>,
    private: bool,
) -> Response {
    let mut response = Json(ResolvedActor { actor, repo }).into_response();
    if private {
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    }
    response
}

fn repo_languages(state: &AppState, repo_did: &Did) -> Option<Vec<Language>> {
    let languages = state.languages.languages(repo_did)?;
    Some(
        languages
            .into_iter()
            .map(|(language, size)| Language {
                name: language.name,
                size,
                extra_data: Default::default(),
            })
            .collect(),
    )
}

pub(crate) async fn get_ticket_view(
    Seen(state): Seen,
    ExtractXrpc(params): ExtractXrpc<get_ticket_view::GetTicketViewRequest>,
) -> Result<XrpcResponse<get_ticket_view::GetTicketViewRequest>, XrpcError> {
    let (body, ticket) = fetch::<TicketRecord, Ticket>(&state, &params.uri).await?;

    let viewer = None;

    let repo_did = owner_did_from_aturi(&params.uri)
        .ok_or_else(|| XrpcError::InvalidParams("ticket uri authority must be a did".into()))?;
    let repo = build_repo_view_basic(&state, viewer, &repo_did).await?;

    let author_did = authors::ticket_author(&state, &params.uri, ticket_editor(&ticket))
        .await
        .unwrap_or_else(|| repo_did.clone());
    let author = build_profile_basic(&state, viewer, &author_did).await;

    Ok(XrpcResponse(get_ticket_view::GetTicketViewOutput {
        value: TicketViewDetailed {
            uri: body.uri.clone(),
            cid: body.cid.clone(),
            repo,
            author,
            title: match ticket.title {
                TicketTitle::MarkdownInline(t) => TicketViewDetailedTitle::MarkdownInline(t),
                TicketTitle::Unknown(d) => TicketViewDetailedTitle::Unknown(d),
            },
            body: ticket.body.map(|b| match b {
                TicketBody::Markdown(b) => TicketViewDetailedBody::Markdown(b),
                TicketBody::Unknown(d) => TicketViewDetailedBody::Unknown(d),
            }),
            state: ticket.state,
            tangled_labels: ticket.tangled_labels.map(|labels| {
                labels
                    .into_iter()
                    .map(|l| match l {
                        TicketTangledLabelsItem::LabelToken(t) => {
                            TicketViewDetailedTangledLabelsItem::LabelToken(t)
                        }
                        TicketTangledLabelsItem::Unknown(d) => {
                            TicketViewDetailedTangledLabelsItem::Unknown(d)
                        }
                    })
                    .collect()
            }),
            assignees: ticket.assignees,
            target_branch: ticket.target_branch,
            created_at: ticket.created_at,
            extra_data: Default::default(),
        },
        extra_data: Default::default(),
    }))
}

// pub(crate) async fn list_pull_views(
//     State(state): State<AppState>,
//     ExtractXrpc(params): ExtractXrpc<list_pull_views::ListPullViewsRequest>,
// ) -> Result<XrpcResponse<list_pull_views::ListPullViewsRequest>, XrpcError> {
//     let q = TypedListQuery {
//         subject: SubjectQuery::Did(params.subject.clone()),
//         cursor: params.cursor.as_ref().map(|cursor| cursor.to_string()),
//         limit: params.limit.as_ref().map(|limit| *limit as u32),
//         order: Default::default(),
//         filter: params,
//     };
//
//     let (page, _nsid) = record_edge_page::<PullRecord, _>(&state, &q)?;
//
//     // Hydrate skeleton
//     let owned = state.clone();
//     let hydrated = stream::iter(
//         page.items
//             .iter()
//             .map(|it| hydrate_item(&owned, it))
//             .collect::<Vec<_>>(),
//     )
//     .buffered(HYDRATE_CONCURRENCY)
//     .collect::<Vec<_>>()
//     .await;
//
//     let mut pulls: Vec<PullView> = Vec::with_capacity(hydrated.len());
//     for (item, r) in page.items.iter().zip(hydrated) {
//         match r {
//             Ok(item) => pulls.push(item),
//             Err(e) => {
//                 tracing::warn!(uri = %item.uri, error = %e, "skipping pullView item, hydration failed")
//             }
//         }
//     }
//
//     Ok(XrpcResponse(list_pull_views::ListPullViewsOutput {
//         items: pulls,
//         cursor: None,
//         extra_data: Default::default(),
//     }))
// }
//
// async fn hydrate_item(state: &AppState, item: &EdgeItem) -> Result<PullView, XrpcError> {
//     todo!("Edge -> PullView")
// }
