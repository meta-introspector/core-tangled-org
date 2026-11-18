use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use axum::extract::{RawQuery, State};
use axum::response::Response;
use bobbin_query::{Term, Text};
use bobbin_resolver::{NormalizeRepoRefs, decode_record};
use bobbin_search::{
    Facet, FacetKind, RepoIndex, SearchCursor, SearchError, SearchFilters, SearchHit, SearchOffset,
    SearchRequest, Sort, StateCounts, TextTerm, TicketKind,
};
use bobbin_types::edges::ticket_editor;
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static};
use bobbin_types::search::SearchableRecord;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::{AtUri, Cid};
use serde::Serialize;
use url::form_urlencoded;

use crate::auth::{OptionalAuth, Verified};
use crate::copy::PrivateCopy;
use crate::{
    AppState, HitProvenance, XrpcError, authors, drop_unhydratable, hydrate_stream, json_stream,
    parse_limit, resolve_for_view,
};

const TICKET_NSID: &str = "org.tangled.track.ticket";
const REPO_NSID: &str = "org.tangled.repo.manifest";
const COMMENT_NSID: &str = "org.tangled.feed.comment";
const MAX_LABEL_PARAMS: usize = 16;

/// the params of org.tangled.search.query
#[derive(Debug, Default, PartialEq)]
pub(crate) struct SearchParams {
    q: Option<String>,
    nsid: Option<Nsid<DefaultStr>>,
    author: Option<Did<DefaultStr>>,
    repo: Option<Did<DefaultStr>>,
    since: Option<String>,
    until: Option<String>,
    kind: Option<String>,
    label: Vec<String>,
    sort: Option<String>,
    cursor: Option<String>,
    offset: Option<String>,
    limit: Option<String>,
}

impl SearchParams {
    pub(crate) fn parse(raw: Option<&str>) -> Result<Self, XrpcError> {
        let mut p = Self::default();
        for (key, value) in form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
            let value = value.into_owned();
            let slot = match key.as_ref() {
                "q" => &mut p.q,
                "nsid" => {
                    if p.nsid.is_some() {
                        return Err(XrpcError::InvalidParams(format!(
                            "{key} was supplied more than once"
                        )));
                    }
                    p.nsid = Some(Nsid::new_owned(&value).map_err(|e| invalid("nsid", e))?);
                    continue;
                }
                "author" => {
                    if p.author.is_some() {
                        return Err(XrpcError::InvalidParams(format!(
                            "{key} was supplied more than once"
                        )));
                    }
                    p.author = Some(Did::new_owned(&value).map_err(|e| invalid("author", e))?);
                    continue;
                }
                "repo" => {
                    if p.repo.is_some() {
                        return Err(XrpcError::InvalidParams(format!(
                            "{key} was supplied more than once"
                        )));
                    }
                    p.repo = Some(Did::new_owned(&value).map_err(|e| invalid("repo", e))?);
                    continue;
                }
                "since" => &mut p.since,
                "until" => &mut p.until,
                "kind" => &mut p.kind,
                "sort" => &mut p.sort,
                "cursor" => &mut p.cursor,
                "offset" => &mut p.offset,
                "limit" => &mut p.limit,
                "label" => {
                    p.label.push(value);
                    continue;
                }
                _ => continue,
            };
            if slot.replace(value).is_some() {
                return Err(XrpcError::InvalidParams(format!(
                    "{key} given more than once"
                )));
            }
        }
        if p.label.len() > MAX_LABEL_PARAMS {
            return Err(XrpcError::InvalidParams(format!(
                "label takes at most {MAX_LABEL_PARAMS} values"
            )));
        }
        Ok(p)
    }
}

pub(crate) async fn search_query(
    State(state): State<AppState>,
    OptionalAuth(auth): OptionalAuth,
    RawQuery(raw): RawQuery,
) -> Result<Response, XrpcError> {
    let params = SearchParams::parse(raw.as_deref())?;
    let permit = state.heavy_permit()?;
    let verified = crate::auth_did(&auth);
    let scope = Scope::of(&state, params.repo.as_ref(), verified.as_ref()).await?;
    let request = build_request(&state, &scope, params).await?;
    let page = match &scope {
        Scope::Shared => state.search.search(request).await.map_err(map_search_err)?,
        Scope::Refused => nothing().search(&request).map_err(map_search_err)?,
        Scope::Copy(copy) => {
            let copy = Arc::clone(copy);
            blocking(move || index_of(&copy)?.search(&request).map_err(map_search_err)).await?
        }
    };
    let next = page.next.as_ref().and_then(SearchCursor::encode_token);
    let tail = search_tail(next.as_deref(), page.total, page.state_counts);
    // only a private repo's own hits resolve as the viewer, the shared index stays public
    let reader = verified.filter(|_| matches!(scope, Scope::Copy(_)));
    let owned = state.seen_by(reader.as_ref());
    let hits = hydrate_stream(page.hits, move |hit| {
        let owned = owned.clone();
        let reader = reader.clone();
        let uri = hit.uri.clone();
        let nsid = hit.nsid.clone();
        async move {
            let result = hydrate_search_hit(&owned, reader.as_ref(), hit).await;
            drop_unhydratable(HitProvenance::Indexed, &nsid, &uri, result)
        }
    });
    Ok(json_stream::<SearchHitView, _>("hits", hits, tail, permit))
}

/// the index a search reads
enum Scope {
    Shared,
    /// a private repo the viewer isn't in, which answers like a repo nobody indexed
    Refused,
    /// a private repo the viewer is in, searched over its own records
    Copy(Arc<PrivateCopy>),
}

impl Scope {
    async fn of(
        state: &AppState,
        repo: Option<&Did<DefaultStr>>,
        viewer: Option<&Verified>,
    ) -> Result<Self, XrpcError> {
        let Some(repo) = repo else {
            return Ok(Self::Shared);
        };
        if state.private.refuses(repo, viewer) {
            return Ok(Self::Refused);
        }
        let Some(copy) = state.private.copy(repo, viewer) else {
            return Ok(Self::Shared);
        };
        let built = Arc::clone(&copy);
        blocking(move || index_of(&built).map(|_| ())).await?;
        Ok(Self::Copy(copy))
    }
}

/// a refused viewer searches an index that holds nothing, which fails every check a missing
/// repo's search fails
fn nothing() -> &'static RepoIndex {
    static NOTHING: OnceLock<RepoIndex> = OnceLock::new();
    NOTHING.get_or_init(|| RepoIndex::build([]).expect("an empty index builds"))
}

/// the first search after a private repo's records change builds its index
fn index_of(copy: &PrivateCopy) -> Result<&RepoIndex, XrpcError> {
    copy.search()
        .map_err(|e| XrpcError::Internal(format!("search: {e}")))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, XrpcError> + Send + 'static,
) -> Result<T, XrpcError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| XrpcError::Internal(format!("search: {e}")))?
}

/// the label names of one facet before resolution
struct PendingLabels {
    negated: bool,
    names: Vec<String>,
}

async fn build_request(
    state: &AppState,
    scope: &Scope,
    p: SearchParams,
) -> Result<SearchRequest, XrpcError> {
    let query = bobbin_query::parse(p.q.as_deref().unwrap_or_default())
        .map_err(|e| XrpcError::InvalidQuery(e.to_string()))?;
    let cursor = match (p.cursor.as_deref(), p.offset.as_deref()) {
        (Some(_), Some(_)) => {
            return Err(XrpcError::InvalidParams(
                "cursor and offset are mutually exclusive".into(),
            ));
        }
        (Some(c), None) => SearchCursor::from_token(Some(c))
            .map_err(|e| XrpcError::InvalidParams(format!("cursor: {e}")))?,
        (None, Some(o)) => SearchCursor::At(SearchOffset::new(o.parse::<u32>().map_err(|_| {
            XrpcError::InvalidParams(format!("offset: expected an integer, got {o}"))
        })?)),
        (None, None) => SearchCursor::Start,
    };
    let limit = parse_limit(
        p.limit
            .as_deref()
            .map(|l| {
                l.parse::<u32>().map_err(|_| {
                    XrpcError::InvalidParams(format!("limit: expected an integer, got {l}"))
                })
            })
            .transpose()?,
    )?;

    let mut filters = SearchFilters {
        nsid: p.nsid,
        author: p.author,
        repo: p.repo,
        since: p.since.as_deref().map(rfc3339("since")).transpose()?,
        until: p.until.as_deref().map(rfc3339("until")).transpose()?,
        facets: Vec::new(),
    };
    if let (Some(s), Some(u)) = (filters.since, filters.until)
        && s > u
    {
        return Err(XrpcError::InvalidParams("since must be <= until".into()));
    }

    let mut ticket_scoped = false;
    if let Some(kind) = p.kind.as_deref() {
        let kind = TicketKind::parse(kind)
            .ok_or_else(|| XrpcError::InvalidParams(format!("kind: unknown value {kind}")))?;
        filters.facets.push(Facet::is(FacetKind::Kind(vec![kind])));
        ticket_scoped = true;
    }
    let mut labels: Vec<PendingLabels> = p
        .label
        .into_iter()
        .map(|name| PendingLabels {
            negated: false,
            names: vec![name],
        })
        .collect();

    let query_sort = query.sort();
    ticket_scoped |= query.targets_tickets();
    let repo_scoped = query.targets_repos();
    let mut text = Vec::new();
    let mut languages: Vec<Vec<String>> = Vec::new();
    let mut excluded_languages = Vec::new();
    for clause in query.clauses {
        let negated = clause.negated;
        match clause.term {
            Term::Text(t) => {
                let prefix = matches!(t, Text::Word(_));
                let (Text::Word(t) | Text::Phrase(t)) = t;
                text.push(TextTerm {
                    text: t,
                    negated,
                    prefix,
                });
            }
            Term::State(states) => filters.facets.push(Facet {
                negated,
                kind: FacetKind::State(states),
            }),
            Term::Kind(kinds) => filters.facets.push(Facet {
                negated,
                kind: FacetKind::Kind(kinds),
            }),
            Term::Label(names) => labels.push(PendingLabels { negated, names }),
            Term::Author(ids) => filters.facets.push(Facet {
                negated,
                kind: FacetKind::Author(ids),
            }),
            Term::Assignee(ids) => filters.facets.push(Facet {
                negated,
                kind: FacetKind::Assignee(ids),
            }),
            Term::Language(names) if negated => excluded_languages.extend(names),
            Term::Language(names) => languages.push(names),
            Term::Sort(_) => {}
        }
    }
    if !languages.is_empty() {
        let repos = state.languages.repos_with_primary_in_all(
            languages
                .iter()
                .map(|names| names.iter().map(String::as_str)),
        );
        filters.facets.push(Facet::is(FacetKind::Repo(repos)));
    }
    if !excluded_languages.is_empty() {
        filters
            .facets
            .push(Facet::not(primary_language(state, &excluded_languages)));
    }

    if !labels.is_empty() {
        let Some(repo) = filters.repo.clone() else {
            return Err(XrpcError::InvalidQuery(
                "label names need a repo to resolve against".into(),
            ));
        };
        let names: Vec<String> = labels
            .iter()
            .flat_map(|l| l.names.iter().cloned())
            .collect();
        let keys = match scope {
            Scope::Copy(copy) => index_of(copy)?.label_keys(&repo, &names),
            Scope::Shared | Scope::Refused => state.search.label_keys(repo, names).await,
        }
        .map_err(map_search_err)?;
        for PendingLabels { negated, names } in labels {
            filters.facets.push(Facet {
                negated,
                kind: FacetKind::Label(label_rkeys(&keys, &names)),
            });
        }
        ticket_scoped = true;
    }

    let ticket_nsid = nsid_static(TICKET_NSID);
    match &filters.nsid {
        None if ticket_scoped => filters.nsid = Some(ticket_nsid),
        None if repo_scoped => filters.nsid = Some(nsid_static(REPO_NSID)),
        Some(n) if *n == ticket_nsid => ticket_scoped = true,
        _ => {}
    }

    let has_text = text.iter().any(|t| !t.negated && !t.text.trim().is_empty());
    if !has_text && filters.is_empty() {
        return Err(XrpcError::InvalidParams(
            "q or at least one filter is required".into(),
        ));
    }
    let sort = match (query_sort, p.sort.as_deref()) {
        (Some(s), _) => s,
        (None, Some(raw)) => Sort::parse(raw)
            .ok_or_else(|| XrpcError::InvalidParams(format!("sort: unknown value {raw}")))?,
        (None, None) if has_text => Sort::Relevance,
        (None, None) => Sort::CreatedDesc,
    };

    Ok(SearchRequest {
        text,
        filters,
        sort,
        cursor,
        limit: limit.get(),
        state_counts: ticket_scoped,
    })
}

fn primary_language(state: &AppState, names: &[String]) -> FacetKind {
    FacetKind::Repo(
        state
            .languages
            .repos_with_primary(names.iter().map(String::as_str)),
    )
}

fn label_rkeys(
    keys: &HashMap<String, Vec<Rkey<DefaultStr>>>,
    names: &[String],
) -> Vec<Rkey<DefaultStr>> {
    names
        .iter()
        .filter_map(|n| keys.get(&n.to_lowercase()))
        .flatten()
        .cloned()
        .collect()
}

fn invalid(key: &str, e: impl std::fmt::Display) -> XrpcError {
    XrpcError::InvalidParams(format!("{key}: {e}"))
}

fn rfc3339(key: &'static str) -> impl Fn(&str) -> Result<i64, XrpcError> {
    move |raw| {
        chrono::DateTime::parse_from_rfc3339(raw)
            .map(|dt| dt.timestamp())
            .map_err(|e| invalid(key, format!("expected RFC3339, got {raw}: {e}")))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchTail<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<&'a str>,
    total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    state_counts: Option<StateCountsView>,
}

#[derive(Serialize)]
struct StateCountsView {
    open: u64,
    closed: u64,
    completed: u64,
}

impl From<StateCounts> for StateCountsView {
    fn from(c: StateCounts) -> Self {
        Self {
            open: c.open,
            closed: c.closed,
            completed: c.completed,
        }
    }
}

/// closes the hits array and adds the page metadata
fn search_tail(cursor: Option<&str>, total: u64, counts: Option<StateCounts>) -> Vec<u8> {
    let tail = SearchTail {
        cursor,
        total,
        state_counts: counts.map(Into::into),
    };
    let json = serde_json::to_string(&tail).unwrap_or_else(|_| format!("{{\"total\":{total}}}"));
    let fields = json.strip_prefix('{').unwrap_or(&json);
    format!("],{fields}").into_bytes()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchHitView {
    uri: AtUri<DefaultStr>,
    cid: Option<Cid<DefaultStr>>,
    nsid: Nsid<DefaultStr>,
    score: f32,
    value: SearchableRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<Did<DefaultStr>>,
}

async fn hydrate_search_hit(
    state: &AppState,
    reader: Option<&Verified>,
    hit: SearchHit,
) -> Result<Option<SearchHitView>, XrpcError> {
    let SearchHit { uri, nsid, score } = hit;
    let body = resolve_for_view(state, reader, &nsid, uri).await?;
    let record = decode_record(&nsid, &body.value)
        .map_err(|err| XrpcError::InvalidRecord(err.to_string()))?;
    let Some(value) = SearchableRecord::try_from_record(record) else {
        return Ok(None);
    };
    let Some(value) = value.normalize(&state.resolver).await else {
        return Ok(None);
    };
    let (ticket_state, comment_count) = match &value {
        SearchableRecord::Ticket(t) => (
            Some(t.state.as_str().to_owned()),
            Some(state.edges.count(&EdgeKey::new(
                nsid_static(COMMENT_NSID),
                SubjectRef::Uri(body.uri.clone()),
            ))),
        ),
        _ => (None, None),
    };
    let author = match &value {
        SearchableRecord::Ticket(t) => {
            authors::ticket_author(state, &body.uri, ticket_editor(t)).await
        }
        _ => None,
    };
    Ok(Some(SearchHitView {
        uri: body.uri.clone(),
        cid: Some(body.cid.clone()),
        nsid,
        score,
        value,
        state: ticket_state,
        comment_count,
        author,
    }))
}

fn map_search_err(err: SearchError) -> XrpcError {
    use SearchError as E;
    match err {
        e @ (E::WindowTooLarge | E::CursorSortMismatch) => XrpcError::InvalidParams(e.to_string()),
        e @ (E::Tantivy(_)
        | E::InvalidUri(_)
        | E::InvalidNsid(_)
        | E::MissingField(_)
        | E::Cancelled(_)) => XrpcError::Internal(format!("search: {e}")),
        E::Busy => XrpcError::overloaded(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::rkey;

    #[test]
    fn params_collect_repeated_array_keys() {
        let p = SearchParams::parse(Some(
            "q=kelp+is%3Aopen&label=bug&label=good%20first%20issue&limit=30",
        ))
        .unwrap();
        assert_eq!(p.q.as_deref(), Some("kelp is:open"));
        assert_eq!(p.label, vec!["bug", "good first issue"]);
        assert_eq!(p.limit.as_deref(), Some("30"));
    }

    #[test]
    fn params_reject_repeated_scalars_and_long_arrays() {
        assert!(matches!(
            SearchParams::parse(Some("q=a&q=b")),
            Err(XrpcError::InvalidParams(_))
        ));
        assert!(matches!(
            SearchParams::parse(Some(&vec!["label=x"; 17].join("&"))),
            Err(XrpcError::InvalidParams(_))
        ));
        assert_eq!(SearchParams::parse(None).unwrap(), SearchParams::default());
    }

    #[test]
    fn tail_closes_the_array_with_metadata() {
        let tail = search_tail(
            Some("k0"),
            7,
            Some(StateCounts {
                open: 1,
                closed: 2,
                completed: 3,
            }),
        );
        assert_eq!(
            String::from_utf8(tail).unwrap(),
            r#"],"cursor":"k0","total":7,"stateCounts":{"open":1,"closed":2,"completed":3}}"#
        );
        assert_eq!(
            String::from_utf8(search_tail(None, 0, None)).unwrap(),
            r#"],"total":0}"#
        );
    }

    #[test]
    fn label_rkeys_union_case_insensitively() {
        let keys = HashMap::from([
            ("bug".to_owned(), vec![rkey("3lbug")]),
            ("docs".to_owned(), vec![rkey("3ldocs"), rkey("3ldocs2")]),
        ]);
        assert_eq!(
            label_rkeys(&keys, &["Bug".into(), "docs".into(), "nope".into()]),
            vec![rkey("3lbug"), rkey("3ldocs"), rkey("3ldocs2")]
        );
        assert!(label_rkeys(&keys, &["nope".into()]).is_empty());
    }
}
