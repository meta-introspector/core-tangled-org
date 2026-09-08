use std::sync::Arc;

use axum::Json;
use axum::extract::{FromRequestParts, Query, State};
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use http::request::Parts;
use serde::{Deserialize, Serialize};

use knot_index::{EffectiveSince, Entry, EntryState, Resolved};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, KnotId, RepoDid, UnixSeconds};

use crate::XrpcState;
use crate::error::XrpcError;
use crate::out::rfc3339;
use crate::query::{Limit, Offset, Order, Total, ValidatedQuery, next_cursor};

pub(crate) const LIST_MEMBERS_ROUTE: &str = "/xrpc/sh.tangled.knot.listMembers";
pub(crate) const LIST_COLLABORATORS_ROUTE: &str = "/xrpc/sh.tangled.repo.listCollaborators";
pub(crate) const LIST_MEMBER_INVITES_ROUTE: &str = "/xrpc/sh.tangled.knot.listMemberInvites";
pub(crate) const LIST_COLLABORATOR_INVITES_ROUTE: &str =
    "/xrpc/sh.tangled.repo.listCollaboratorInvites";

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 1000;

#[derive(Deserialize)]
pub(crate) struct Paging {
    #[serde(default)]
    limit: Limit<DEFAULT_LIMIT, MAX_LIMIT>,
    #[serde(default)]
    cursor: Offset,
    #[serde(default)]
    order: Order,
}

struct Window {
    offset: Offset,
    limit: Limit<DEFAULT_LIMIT, MAX_LIMIT>,
    descending: bool,
}

impl Paging {
    fn window(self) -> Window {
        Window {
            offset: self.cursor,
            limit: self.limit,
            descending: self.order.descending(),
        }
    }
}

#[derive(Deserialize)]
struct SubjectQuery {
    subject: Option<String>,
}

fn subject_param(parts: &Parts) -> Result<String, XrpcError> {
    Query::<SubjectQuery>::try_from_uri(&parts.uri)
        .map_err(|rejection| XrpcError::invalid_request(rejection.body_text()))?
        .0
        .subject
        .filter(|raw| !raw.is_empty())
        .ok_or_else(|| XrpcError::invalid_request("missing subject parameter"))
}

fn unnameable(name: &'static str, message: &'static str) -> XrpcError {
    XrpcError::named(StatusCode::BAD_REQUEST, name, message)
}

pub(crate) struct MemberSubject;

impl<H: HttpTransport, C: Clock> FromRequestParts<Arc<XrpcState<H, C>>> for MemberSubject {
    type Rejection = XrpcError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<XrpcState<H, C>>,
    ) -> Result<Self, Self::Rejection> {
        KnotId::new(subject_param(parts)?)
            .is_ok_and(|knot| knot == state.knot_did)
            .then_some(MemberSubject)
            .ok_or_else(|| unnameable("InvalidSubject", "subject must be this knot's DID"))
    }
}

pub(crate) struct CollaboratorRepo(RepoDid);

impl<S: Send + Sync> FromRequestParts<S> for CollaboratorRepo {
    type Rejection = XrpcError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        RepoDid::new(subject_param(parts)?)
            .map(CollaboratorRepo)
            .map_err(|_| unnameable("InvalidRepo", "subject must be a repo DID"))
    }
}

#[derive(Serialize)]
struct ItemWire {
    subject: AccountDid,
    #[serde(rename = "addedBy")]
    added_by: AccountDid,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "verifiedAt", skip_serializing_if = "Option::is_none")]
    verified_at: Option<String>,
    #[serde(rename = "effectiveSince", skip_serializing_if = "Option::is_none")]
    effective_since: Option<String>,
}

#[derive(Serialize)]
struct PageWire {
    items: Vec<ItemWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<crate::query::Cursor>,
}

fn invited(state: EntryState) -> bool {
    matches!(state, EntryState::Invited)
}

fn page(entries: Vec<(AccountDid, Entry)>, window: Window) -> Response {
    let mut rows: Vec<(UnixSeconds, AccountDid, Entry)> = entries
        .into_iter()
        .map(|(subject, entry)| {
            let at = entry
                .effective_since()
                .map_or(entry.created_at, EffectiveSince::seconds);
            (at, subject, entry)
        })
        .collect();
    rows.sort_by(|(left, earlier, _), (right, later, _)| {
        match window.descending {
            true => right.cmp(left),
            false => left.cmp(right),
        }
        .then_with(|| earlier.cmp(later))
    });
    let total = rows.len();
    let items = rows
        .into_iter()
        .skip(window.offset.get())
        .take(window.limit.get())
        .map(|(_, subject, entry)| {
            let since = entry.effective_since();
            ItemWire {
                subject,
                added_by: entry.added_by,
                created_at: rfc3339(entry.created_at.get(), 0),
                verified_at: entry.verified_at.map(|at| rfc3339(at.get(), 0)),
                effective_since: since.map(|since| rfc3339(since.seconds().get(), 0)),
            }
        })
        .collect();
    let cursor = next_cursor(window.offset, window.limit, Total::new(total));
    Json(PageWire { items, cursor }).into_response()
}

fn members_warming() -> XrpcError {
    XrpcError::warming("members projection is still warming")
}

fn collaborators_warming() -> XrpcError {
    XrpcError::warming("collaborators projection is still warming")
}

pub(crate) async fn list_members<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    _subject: MemberSubject,
    ValidatedQuery(paging): ValidatedQuery<Paging>,
) -> Result<Response, XrpcError> {
    let window = paging.window();
    match state.index.member_entries_where(EntryState::is_effective) {
        Resolved::Warming => Err(members_warming()),
        Resolved::Ready(entries) => Ok(page(entries, window)),
    }
}

pub(crate) async fn list_member_invites<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    _subject: MemberSubject,
    ValidatedQuery(paging): ValidatedQuery<Paging>,
) -> Result<Response, XrpcError> {
    let window = paging.window();
    match state.index.member_entries_where(invited) {
        Resolved::Warming => Err(members_warming()),
        Resolved::Ready(entries) => entries
            .into_iter()
            .map(|(subject, entry)| match state.index.is_blocked(&subject) {
                Resolved::Warming => Err(XrpcError::warming(
                    "blocklist projection is still warming, retry shortly",
                )),
                Resolved::Ready(true) => Ok(None),
                Resolved::Ready(false) => Ok(Some((subject, entry))),
            })
            .filter_map(Result::transpose)
            .collect::<Result<Vec<_>, _>>()
            .map(|open| page(open, window)),
    }
}

async fn collaborator_page<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
    window: Window,
    keep: fn(EntryState) -> bool,
) -> Result<Response, XrpcError> {
    match state.index.owner_of(repo) {
        Resolved::Warming => return Err(crate::reads::warming()),
        Resolved::Ready(None) => return Ok(page(Vec::new(), window)),
        Resolved::Ready(Some(_)) => {}
    }
    let index = Arc::clone(&state.index);
    let target = repo.clone();
    let entries = crate::run_blocking(move || {
        index
            .ensure_collaborators(&target)
            .map_err(|_| collaborators_warming())?;
        match index.collaborator_entries_where(&target, keep) {
            Resolved::Warming => Err(collaborators_warming()),
            Resolved::Ready(entries) => Ok(entries),
        }
    })
    .await?;
    Ok(page(entries, window))
}

pub(crate) async fn list_collaborators<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    CollaboratorRepo(repo): CollaboratorRepo,
    ValidatedQuery(paging): ValidatedQuery<Paging>,
) -> Result<Response, XrpcError> {
    let window = paging.window();
    collaborator_page(&state, &repo, window, EntryState::is_effective).await
}

pub(crate) async fn list_collaborator_invites<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    CollaboratorRepo(repo): CollaboratorRepo,
    ValidatedQuery(paging): ValidatedQuery<Paging>,
) -> Result<Response, XrpcError> {
    let window = paging.window();
    collaborator_page(&state, &repo, window, invited).await
}
