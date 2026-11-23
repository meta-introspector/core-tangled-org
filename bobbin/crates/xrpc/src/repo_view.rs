use axum::{
    extract::State,
    http::{HeaderValue, header::CACHE_CONTROL},
    response::{Json, Response},
};
use bobbin_edge_index::TicketStateKind;
use bobbin_resolver::IdentityResolveError;
use bobbin_types::{
    edges::{REPO_SOURCE_EDGE_KIND, TICKET_ISSUE_KIND, TICKET_PULL_KIND},
    ids::{EdgeKey, SubjectRef, nsid_static},
    org_tangled::{
        feed::star::StarRecord,
        git::refs::{Refs, RefsRecord},
        graph::collaborator::CollaboratorRecord,
        repo::manifest::{Manifest, ManifestRecord, ManifestSource},
        temp::repo::get_repo_by_name::GetRepoByNameOutput,
        track::ticket::{Ticket, TicketRecord},
    },
};
use jacquard_axum::service_auth::ExtractOptionalServiceAuth;
use jacquard_common::{
    types::{did::Did, handle::Handle, ident::AtIdentifier, string::AtUri},
    xrpc::XrpcResp,
};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    AppState, SubjectQuery, XrpcError, XrpcQuery, auth_did, deserialize_record, fetch, records,
    repo::repo_name_output,
    repo_did, subscription_for_actor,
    view::{manifest_uri, refs_uri},
};

const INVALID_HANDLE: &str = "handle.invalid";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RepoViewQuery {
    owner: AtIdentifier,
    name: String,
    viewer: Option<Did>,
    #[serde(default)]
    canonical_only: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum RepoViewOutput {
    Redirect { redirect: Handle },
    View(Box<RepoDetails>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RepoDetails {
    owner: RepoOwner,
    repo: GetRepoByNameOutput,
    counts: RepoCounts,
    #[serde(flatten)]
    visibility: RepoVisibility,
    complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<RepoSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repo_pds: Option<Url>,
}

#[derive(Serialize)]
struct RepoVisibility {
    public: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    viewer: Option<RepoViewer>,
}

#[derive(Serialize)]
struct RepoOwner {
    did: Did,
    handle: Handle,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RepoSource {
    owner_handle: AtIdentifier,
    name: String,
}

#[derive(Serialize)]
struct RepoCounts {
    stars: u64,
    issues: u64,
    pulls: u64,
    forks: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RepoViewer {
    #[serde(skip_serializing_if = "Option::is_none")]
    star_rkey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subscription_rkey: Option<String>,
    role: RepoRole,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum RepoRole {
    Owner,
    Collaborator,
    None,
}

pub(super) async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    response
}

pub(super) async fn get_repo_view(
    State(state): State<AppState>,
    ExtractOptionalServiceAuth(auth): ExtractOptionalServiceAuth,
    XrpcQuery(q): XrpcQuery<RepoViewQuery>,
) -> Result<Json<RepoViewOutput>, XrpcError> {
    load_repo_view(&state, auth_did(&auth).as_ref(), q)
        .await
        .map(Json)
}

struct RepoAccess<'a> {
    state: &'a AppState,
    did: Did,
    verified: Option<&'a Did>,
    private: bool,
}

impl<'a> RepoAccess<'a> {
    fn resolve(
        state: &'a AppState,
        owner: &Did,
        name: &str,
        verified: Option<&'a Did>,
    ) -> Result<Self, XrpcError> {
        let did = repo_did(&state.claims, &state.private, owner, name, verified)
            .ok_or(XrpcError::NotFound)?;
        let mut access = Self {
            state,
            did,
            verified,
            private: false,
        };
        access.check()?;
        Ok(access)
    }

    fn check(&mut self) -> Result<(), XrpcError> {
        if self.state.private.contains(&self.did) {
            self.private = true;
            if !self.state.private.permits(&self.did, self.verified) {
                return Err(XrpcError::NotFound);
            }
        }
        Ok(())
    }

    fn record_actor(&self) -> Option<&Did> {
        // a public read must stay anonymous if the repo turns private during the fetch
        self.verified.filter(|_| self.private)
    }

    fn finish(
        mut self,
        requested: Option<&Did>,
        owner: &Did,
        stars: &EdgeKey,
    ) -> Result<RepoVisibility, XrpcError> {
        self.check()?;
        let viewer = requested
            .filter(|viewer| !self.private || Some(*viewer) == self.verified)
            .map(|viewer| repo_viewer(self.state, &self.did, owner, stars, viewer, self.private));
        Ok(RepoVisibility {
            public: !self.private,
            viewer,
        })
    }
}

async fn load_repo_view(
    state: &AppState,
    verified: Option<&Did>,
    q: RepoViewQuery,
) -> Result<RepoViewOutput, XrpcError> {
    let owner = state.identity.resolve_minidoc(&q.owner).await?;
    let mut access = RepoAccess::resolve(state, &owner.did, &q.name, verified)?;
    let (body, manifest) =
        fetch::<ManifestRecord, Manifest>(state, access.record_actor(), &manifest_uri(&access.did))
            .await?;
    access.check()?;
    if q.canonical_only
        && owner.handle.as_str() != INVALID_HANDLE
        && !q.owner.as_str().eq_ignore_ascii_case(owner.handle.as_str())
    {
        return Ok(RepoViewOutput::Redirect {
            redirect: owner.handle,
        });
    }

    let repo_identifier = AtIdentifier::Did(access.did.clone());
    let (refs, knot, repo_doc, source) = tokio::join!(
        async {
            fetch::<RefsRecord, Refs>(state, access.record_actor(), &refs_uri(&access.did))
                .await
                .map(|(_, refs)| refs)
        },
        state.identity.resolve_repo_knot(&access.did),
        state.identity.resolve_minidoc(&repo_identifier),
        fork_source(state, &manifest),
    );
    access.check()?;
    let refs = match refs {
        Ok(refs) => Some(refs),
        Err(XrpcError::NotFound) => None,
        Err(error) => return Err(error),
    };
    let (doc, doc_ok) = optional(repo_doc.map_err(Into::into));
    let (source, source_ok) = optional(source);
    let complete = knot.is_ok() && doc_ok && source_ok;
    let repo = repo_name_output(
        state,
        &access.did,
        &body,
        &manifest,
        knot.ok().flatten(),
        refs,
    )?;

    let subject = SubjectRef::Did(access.did.clone());
    let stars = EdgeKey::new(nsid_static(StarRecord::NSID), subject);
    let counts = repo_counts(&mut access, &stars)?;
    let visibility = access.finish(q.viewer.as_ref(), &owner.did, &stars)?;

    Ok(RepoViewOutput::View(Box::new(RepoDetails {
        owner: RepoOwner {
            did: owner.did,
            handle: owner.handle,
        },
        repo,
        complete,
        counts,
        visibility,
        source: source.flatten(),
        repo_pds: doc.and_then(|doc| doc.pds),
    })))
}

fn optional<T>(result: Result<T, XrpcError>) -> (Option<T>, bool) {
    match result {
        Ok(value) => (Some(value), true),
        Err(XrpcError::NotFound) => (None, true),
        Err(_) => (None, false),
    }
}

async fn fork_source(
    state: &AppState,
    manifest: &Manifest,
) -> Result<Option<RepoSource>, XrpcError> {
    let Some(ManifestSource::SourceTangled(source)) = &manifest.source else {
        return Ok(None);
    };
    let (_, upstream) =
        fetch::<ManifestRecord, Manifest>(state, None, &manifest_uri(&source.did)).await?;
    let owner = AtIdentifier::Did(upstream.declaration.owner);
    let owner_handle = match state.identity.resolve_minidoc(&owner).await {
        Ok(doc) if doc.handle.as_str() != INVALID_HANDLE => AtIdentifier::Handle(doc.handle),
        Ok(doc) => AtIdentifier::Did(doc.did),
        Err(IdentityResolveError::NotFound) => owner,
        Err(error) => return Err(error.into()),
    };
    Ok(Some(RepoSource {
        owner_handle,
        name: upstream.declaration.name.0.as_str().to_owned(),
    }))
}

fn repo_counts(access: &mut RepoAccess<'_>, stars: &EdgeKey) -> Result<RepoCounts, XrpcError> {
    let state = access.state;
    let did = &access.did;
    let subject = SubjectRef::Did(did.clone());
    let (issues, pulls) = match records(
        state,
        access.verified,
        &SubjectQuery::Did(did.clone()),
        &nsid_static(TicketRecord::NSID),
    )? {
        Some(rows) => {
            access.private = true;
            let mut issues = 0;
            let mut pulls = 0;
            for row in rows {
                let ticket = deserialize_record::<Ticket>(&row.value)?;
                if TicketStateKind::from_ticket(ticket.state.as_ref()).unwrap_or_default()
                    == TicketStateKind::Open
                {
                    if ticket.target_branch.is_some() {
                        pulls += 1;
                    } else {
                        issues += 1;
                    }
                }
            }
            (issues, pulls)
        }
        None => {
            let open_count = |kind| {
                let key = EdgeKey::new(nsid_static(kind), subject.clone());
                state
                    .edges
                    .count_ticket_state(&key, TicketStateKind::Open)
                    .count
                    .get()
            };
            (open_count(TICKET_ISSUE_KIND), open_count(TICKET_PULL_KIND))
        }
    };
    let forks = EdgeKey::new(nsid_static(REPO_SOURCE_EDGE_KIND), subject);
    Ok(RepoCounts {
        stars: state.edges.count_distinct_authors(stars),
        issues,
        pulls,
        forks: state.edges.count(&forks),
    })
}

fn repo_viewer(
    state: &AppState,
    did: &Did,
    owner: &Did,
    stars: &EdgeKey,
    viewer: &Did,
    private: bool,
) -> RepoViewer {
    let role = if viewer == owner {
        RepoRole::Owner
    } else if is_collaborator(state, did, viewer, private) {
        RepoRole::Collaborator
    } else {
        RepoRole::None
    };
    let subject = SubjectRef::Did(did.clone());
    RepoViewer {
        star_rkey: state
            .edges
            .viewer_source(stars, viewer)
            .and_then(|uri| uri.rkey().map(|rkey| rkey.as_str().to_owned())),
        subscription_rkey: subscription_for_actor(&state.edges, &subject, viewer)
            .and_then(|sub| sub.uri.rkey().map(|rkey| rkey.as_str().to_owned())),
        role,
    }
}

fn is_collaborator(state: &AppState, repo: &Did, viewer: &Did, private: bool) -> bool {
    if private {
        return state.private.permits(repo, Some(viewer));
    }
    let collection = CollaboratorRecord::NSID;
    let key = EdgeKey::new(nsid_static(collection), SubjectRef::Did(repo.clone()));
    AtUri::from_parts_owned(repo.as_str(), collection, viewer.as_str())
        .is_ok_and(|source| state.edges.has_source(&key, &source))
}

#[cfg(test)]
mod tests;
