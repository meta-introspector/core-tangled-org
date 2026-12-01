use axum::{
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
    },
};
use jacquard_common::{
    types::{did::Did, handle::Handle, ident::AtIdentifier, string::AtUri},
    xrpc::XrpcResp,
};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    AppState, Seen, XrpcError, XrpcQuery, fetch, private_forks_of,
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
    Seen(state): Seen,
    XrpcQuery(q): XrpcQuery<RepoViewQuery>,
) -> Result<Json<RepoViewOutput>, XrpcError> {
    load_repo_view(&state, q).await.map(Json)
}

struct RepoAccess<'a> {
    state: &'a AppState,
    did: Did,
    private: bool,
}

impl<'a> RepoAccess<'a> {
    fn resolve(state: &'a AppState, owner: &Did, name: &str) -> Result<Self, XrpcError> {
        let did = repo_did(&state.claims, &state.edges, owner, name).ok_or(XrpcError::NotFound)?;
        let mut access = Self {
            state,
            did,
            private: false,
        };
        access.check()?;
        Ok(access)
    }

    // checked again after every await, so a viewer dropped mid-load hears not found and a
    // repo that turns private stays private
    fn check(&mut self) -> Result<(), XrpcError> {
        let viewer = self.state.edges.viewer();
        if self.state.private.refuses(&self.did, viewer.as_ref()) {
            return Err(XrpcError::NotFound);
        }
        self.private |= self.state.private.knot(&self.did).is_some();
        Ok(())
    }

    fn finish(
        mut self,
        requested: Option<&Did>,
        owner: &Did,
        stars: &EdgeKey,
    ) -> Result<RepoVisibility, XrpcError> {
        self.check()?;
        let verified = self.state.edges.viewer();
        let viewer = requested
            .filter(|viewer| !self.private || verified.as_ref().map(|v| v.did()) == Some(*viewer))
            .map(|viewer| repo_viewer(self.state, &self.did, owner, stars, viewer, self.private));
        Ok(RepoVisibility {
            public: !self.private,
            viewer,
        })
    }
}

async fn load_repo_view(state: &AppState, q: RepoViewQuery) -> Result<RepoViewOutput, XrpcError> {
    let owner = state.identity.resolve_minidoc(&q.owner).await?;
    let mut access = RepoAccess::resolve(state, &owner.did, &q.name)?;
    let (body, manifest) =
        fetch::<ManifestRecord, Manifest>(state, &manifest_uri(&access.did)).await?;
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
            fetch::<RefsRecord, Refs>(state, &refs_uri(&access.did))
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

    let stars = EdgeKey::new(
        nsid_static(StarRecord::NSID),
        SubjectRef::Did(access.did.clone()),
    );
    let counts = repo_counts(state, &access.did, &stars);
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

/// a refused record is an absence too, so a hidden fork source reads like a missing one
fn optional<T>(result: Result<T, XrpcError>) -> (Option<T>, bool) {
    match result {
        Ok(value) => (Some(value), true),
        Err(XrpcError::NotFound | XrpcError::Refused) => (None, true),
        Err(_) => (None, false),
    }
}

// read as the viewer, so a private source is only named to its members
async fn fork_source(
    state: &AppState,
    manifest: &Manifest,
) -> Result<Option<RepoSource>, XrpcError> {
    let Some(ManifestSource::SourceTangled(source)) = &manifest.source else {
        return Ok(None);
    };
    let (_, upstream) =
        fetch::<ManifestRecord, Manifest>(state, &manifest_uri(&source.did)).await?;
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

fn repo_counts(state: &AppState, did: &Did, stars: &EdgeKey) -> RepoCounts {
    let subject = SubjectRef::Did(did.clone());
    let open_count = |kind| {
        let key = EdgeKey::new(nsid_static(kind), subject.clone());
        state
            .edges
            .count_ticket_state(&key, TicketStateKind::Open)
            .count
            .get()
    };
    let forks = EdgeKey::new(nsid_static(REPO_SOURCE_EDGE_KIND), subject.clone());
    RepoCounts {
        stars: state.edges.count_distinct_authors(stars),
        issues: open_count(TICKET_ISSUE_KIND),
        pulls: open_count(TICKET_PULL_KIND),
        forks: state.edges.count(&forks) + private_forks_of(state, &subject).len() as u64,
    }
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

// a private repo's members come from the private index, not from public collaborator records
fn is_collaborator(state: &AppState, repo: &Did, viewer: &Did, private: bool) -> bool {
    if private {
        return state.private.permits(repo, state.edges.viewer().as_ref());
    }
    let collection = CollaboratorRecord::NSID;
    let key = EdgeKey::new(nsid_static(collection), SubjectRef::Did(repo.clone()));
    AtUri::from_parts_owned(repo.as_str(), collection, viewer.as_str())
        .is_ok_and(|source| state.edges.sources_for(&key).contains(&source))
}

#[cfg(test)]
mod tests;
