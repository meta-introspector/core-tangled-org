use crate::{
    AppState, XrpcError, fetch,
    view::{build_profile_basic, build_repo_view_basic},
};
use axum::extract::State;
use bobbin_types::{
    edges::ticket_editor,
    ids::owner_did_from_aturi,
    org_tangled::{
        actor as org_actor,
        repo as org_repo,
        track::{
            TicketViewDetailed, get_ticket_view,
            ticket::{Ticket, TicketRecord},
        },
    },
    sh_tangled::{actor as sh_actor, repo as sh_repo},
};
use jacquard_axum::{ExtractXrpc, XrpcResponse};

pub(crate) async fn get_ticket_view(
    State(state): State<AppState>,
    ExtractXrpc(params): ExtractXrpc<get_ticket_view::GetTicketViewRequest>,
) -> Result<XrpcResponse<get_ticket_view::GetTicketViewRequest>, XrpcError> {
    let (body, ticket) = fetch::<TicketRecord, Ticket>(&state, &params.uri).await?;

    let viewer = None;

    let repo_did = owner_did_from_aturi(&params.uri)
        .ok_or_else(|| XrpcError::InvalidParams("ticket uri authority must be a did".into()))?;
    let repo = org_repo_view(build_repo_view_basic(&state, viewer, &repo_did).await?);

    let author_did = ticket_editor(&ticket).unwrap_or_else(|| repo_did.clone());
    let author = org_actor_view(build_profile_basic(&state, viewer, &author_did).await);

    Ok(XrpcResponse(get_ticket_view::GetTicketViewOutput {
        value: TicketViewDetailed {
            uri: body.uri.clone(),
            cid: body.cid.clone(),
            repo,
            author,
            title: ticket.title,
            body: ticket.body,
            state: ticket.state,
            tangled_labels: ticket.tangled_labels,
            target_branch: ticket.target_branch,
            created_at: ticket.created_at,
            extra_data: Default::default(),
        },
        extra_data: Default::default(),
    }))
}

fn org_actor_view(value: sh_actor::ProfileViewBasic) -> org_actor::ProfileViewBasic {
    org_actor::ProfileViewBasic {
        avatar: value.avatar,
        did: value.did,
        handle: value.handle,
        viewer: value.viewer.map(org_actor_viewer),
        extra_data: value.extra_data,
    }
}

fn org_actor_viewer(value: sh_actor::ViewerState) -> org_actor::ViewerState {
    org_actor::ViewerState {
        followed_by: value.followed_by,
        following: value.following,
        extra_data: value.extra_data,
    }
}

fn org_repo_view(value: sh_repo::RepoViewBasic) -> org_repo::RepoViewBasic {
    org_repo::RepoViewBasic {
        created_at: value.created_at,
        description: value.description,
        did: value.did,
        fork_count: value.fork_count,
        is_starred: value.is_starred,
        open_issue_count: value.open_issue_count,
        open_pull_count: value.open_pull_count,
        owner: org_actor_view(value.owner),
        slug: value.slug,
        star_count: value.star_count,
        viewer: value.viewer.map(org_repo_viewer),
        extra_data: value.extra_data,
    }
}

fn org_repo_viewer(value: sh_repo::ViewerState) -> org_repo::ViewerState {
    org_repo::ViewerState {
        fork: value.fork,
        star: value.star,
        extra_data: value.extra_data,
    }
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
