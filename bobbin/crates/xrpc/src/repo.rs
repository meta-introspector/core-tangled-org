#![allow(unused)]
use crate::{
    AppState, SubjectQuery, TypedListQuery, XrpcError, accept_state_source, fetch,
    filter::ListFilter,
    record_edge_page,
    view::{build_profile_basic, build_repo_view_basic},
};
use axum::extract::State;
use bobbin_edge_index::{EdgeItem, StateKind};
use bobbin_types::{
    ids::owner_did_from_aturi,
    sh_tangled::{
        markup::markdown::Markdown,
        pull::{self, PatchViewBuilder, PullView, get_pull_view, list_pull_views},
        repo::pull::{Pull, PullRecord},
    },
};
use futures::{StreamExt as _, stream};
use jacquard_axum::{ExtractXrpc, XrpcResponse};

const HYDRATE_CONCURRENCY: usize = 8;

// impl ListFilter for list_pull_views::ListPullViews {
//     fn predicate(
//         &self,
//         state: &AppState,
//         subject: &bobbin_types::ids::SubjectRef,
//     ) -> crate::filter::FilterPredicate {
//         // compose_state_filter::<PullStatusKind>(
//         //     self.author.clone(),
//         //     self.status.map(Into::into),
//         //     state.pull_statuses.clone(),
//         //     subject.as_did().cloned(),
//         // )
//         todo!()
//     }
//
//     fn is_identity(&self) -> bool {
//         self.state.is_none()
//     }
// }

pub(crate) async fn get_pull_view(
    State(state): State<AppState>,
    ExtractXrpc(params): ExtractXrpc<get_pull_view::GetPullViewRequest>,
) -> Result<XrpcResponse<get_pull_view::GetPullViewRequest>, XrpcError> {
    let (body, pull) = fetch::<PullRecord, Pull>(&state, &params.uri).await?;

    let viewer = None;

    let author_did = owner_did_from_aturi(&params.uri)
        .ok_or_else(|| XrpcError::InvalidParams("pull uri authority must be a did".into()))?;
    let author = build_profile_basic(&state, viewer, &author_did).await;

    let repo = build_repo_view_basic(&state, viewer, &pull.target.repo).await?;

    // TODO(cob): state will be embedded to ticket record.
    let pull_state = state
        .pull_statuses
        .latest_by(&params.uri, |src| {
            accept_state_source(src, Some(&author_did), &pull.target.repo)
        })
        .map(|(kind, _)| kind.wire().into());

    Ok(XrpcResponse(get_pull_view::GetPullViewOutput {
        value: pull::PullViewDetailed {
            uri: body.uri.clone(),
            cid: body.cid.clone(),
            repo,
            author,
            title: pull.title,
            body: pull.body.map(|body| Markdown {
                text: body,
                ..Default::default()
            }),
            created_at: pull.created_at,
            source: pull.source.map(|source| pull::Source {
                branch: source.branch,
                repo: None,
                extra_data: Default::default(),
            }),
            target_branch: pull.target.branch,
            versions: pull
                .versions
                .into_iter()
                .map(|version| {
                    PatchViewBuilder::new()
                        .base(version.base)
                        .head(version.head)
                        .created_at(version.created_at)
                        .build()
                })
                .collect(),
            state: pull_state,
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
