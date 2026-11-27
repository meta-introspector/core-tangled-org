use std::path::Path;

use serde::{Deserialize, Serialize};
use url::Url;

use knot_acl::{ReadGrant, Viewer};
use knot_git::{Filter, Haves, RefUpdate, Repo, Wants};
use knot_index::Resolved;
use knot_pack::{FetchError, HaveOids, MaxWireBytes, UpstreamRefs, WantOids};
use knot_runtime::{Clock, HttpTransport};
use knot_types::{
    ObjectFormat, Oid, OriginUrl, OwnerDid, RefName, RepoDid, RepoName, RepoRkey, Visibility,
};

use crate::body::{Source, SourceUrl};
use crate::error::XrpcError;
use crate::git_credentials::GitCredentials;
use crate::query::RepoArg;
use crate::reads::{repo_not_found, require_hosted, resolve_repo, warming};
use crate::{XrpcState, run_blocking};

#[derive(Clone)]
pub(crate) enum Upstream {
    Local(ReadGrant, Visibility),
    Remote(Url, Option<Box<GitCredentials>>),
}

impl Upstream {
    pub(crate) fn into_credentials(self) -> Option<GitCredentials> {
        match self {
            Self::Remote(_, credentials) => credentials.map(|auth| *auth),
            Self::Local(..) => None,
        }
    }
}

enum LocalPath {
    Did(RepoDid),
    Named { owner: OwnerDid, name: RepoName },
}

impl LocalPath {
    fn from_segments(segments: &[&str]) -> Result<Self, &'static str> {
        match segments {
            [did] => RepoDid::new(*did)
                .map(Self::Did)
                .map_err(|_| "path isn't a DID"),
            [owner, name] => OwnerDid::new(*owner)
                .map_err(|_| "owner segment isn't a DID")
                .and_then(|owner| Self::named(owner, name)),
            _ => Err("path must be /did or /owner/name"),
        }
    }

    fn named(owner: OwnerDid, name: &str) -> Result<Self, &'static str> {
        let name = name.strip_suffix(".git").unwrap_or(name);
        RepoName::new(name)
            .map(|name| Self::Named { owner, name })
            .map_err(|_| "name segment isn't a valid repo name")
    }
}

pub(crate) fn resolve_by_name<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    owner: &OwnerDid,
    name: &RepoName,
    viewer: &Viewer,
) -> Result<ReadGrant, XrpcError> {
    let rkey = RepoRkey::new(name.as_str()).map_err(|_| repo_not_found())?;
    let owner = owner.clone();
    resolve_repo(state, &RepoArg::OwnerRkey { owner, rkey }, viewer)
}

fn resolve_local<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    path: &LocalPath,
    viewer: &Viewer,
) -> Result<Upstream, XrpcError> {
    let grant = match path {
        LocalPath::Did(did) => require_hosted(state, did.clone(), viewer),
        LocalPath::Named { owner, name } => resolve_by_name(state, owner, name, viewer),
    }?;
    match state.index.visibility_of(grant.repo()) {
        Resolved::Ready(Some(visibility)) => Ok(Upstream::Local(grant, visibility)),
        Resolved::Ready(_) => Err(repo_not_found()),
        Resolved::Warming => Err(warming()),
    }
}

pub(crate) fn resolve_public_upstream<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    source: &SourceUrl,
) -> Result<Upstream, XrpcError> {
    match resolve_upstream(state, source, &Viewer::anonymous())? {
        Upstream::Local(_, Visibility::Private) => Err(repo_not_found()),
        upstream => Ok(upstream),
    }
}

fn resolve_upstream<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    source: &SourceUrl,
    viewer: &Viewer,
) -> Result<Upstream, XrpcError> {
    let url = source.as_url();
    let authority = state.knot_authority();
    let host = url.host_str().unwrap_or_default();
    let same_knot = match url.port() {
        None => authority == host,
        Some(port) => authority.strip_prefix(host).is_some_and(|rest| {
            rest.strip_prefix(':')
                .is_some_and(|digits| digits.parse::<u16>().is_ok_and(|parsed| parsed == port))
        }),
    };
    if same_knot {
        let segments: Vec<&str> = url
            .path_segments()
            .map(|segments| segments.filter(|segment| !segment.is_empty()).collect())
            .unwrap_or_default();
        return LocalPath::from_segments(&segments)
            .map_err(|reason| XrpcError::invalid_request(format!("fork source {reason}")))
            .and_then(|path| resolve_local(state, &path, viewer));
    }
    Ok(Upstream::Remote(url.clone(), None))
}

pub(crate) fn authenticated_upstream(
    source: &SourceUrl,
    credentials: Option<GitCredentials>,
) -> Result<Upstream, XrpcError> {
    let auth = credentials
        .filter(|auth| auth.is_for(source.as_url()))
        .ok_or_else(|| {
            XrpcError::invalid_request("the source needs a fresh git url with credentials")
        })?;
    Ok(Upstream::Remote(
        source.as_url().clone(),
        Some(Box::new(auth)),
    ))
}

pub(crate) struct ForkSource {
    pub(crate) origin: SourceUrl,
    pub(crate) upstream: Upstream,
    pub(crate) refs: UpstreamRefs,
}

impl ForkSource {
    pub(crate) async fn resolve<H: HttpTransport, C: Clock>(
        state: &XrpcState<H, C>,
        source: &Source,
        viewer: &Viewer,
        destination: Visibility,
    ) -> Result<Self, XrpcError> {
        let upstream = match source.kind {
            SourceKind::Fork => resolve_upstream(state, &source.url, viewer),
            SourceKind::Import => resolve_public_upstream(state, &source.url),
            SourceKind::Authenticated if destination == Visibility::Private => {
                authenticated_upstream(&source.url, source.credentials.clone())
            }
            SourceKind::Authenticated => Err(XrpcError::invalid_request(
                crate::repos::PRIVATE_CREDENTIALS_REQUIRED,
            )),
        }?;
        let private = matches!(&upstream, Upstream::Local(_, Visibility::Private));
        if private && destination != Visibility::Private {
            return Err(XrpcError::invalid_request(
                "a fork of a private repository has to be private",
            ));
        }
        Self::discover(state, &source.url, upstream)
            .await
            .map_err(|error| if private { repo_not_found() } else { error })
    }

    pub(crate) fn private_source(&self) -> Option<&RepoDid> {
        match &self.upstream {
            Upstream::Local(grant, Visibility::Private) => Some(grant.repo()),
            _ => None,
        }
    }

    pub(crate) async fn discover<H: HttpTransport, C: Clock>(
        state: &XrpcState<H, C>,
        origin: &SourceUrl,
        upstream: Upstream,
    ) -> Result<Self, XrpcError> {
        let prefixes = ["HEAD", "refs/heads/", "refs/tags/"]
            .iter()
            .map(|prefix| prefix.to_string())
            .collect();
        let refs = upstream_refs(state, &upstream, prefixes).await?;
        Ok(Self {
            origin: origin.clone(),
            upstream,
            refs,
        })
    }
}

pub(crate) fn map_fetch(error: FetchError) -> XrpcError {
    match error {
        FetchError::PackTooLarge { limit } => XrpcError::request_too_large(format!(
            "upstream exceeded this knot's limit of {} bytes",
            limit.get()
        )),
        FetchError::Pack(inner) => {
            XrpcError::bad_gateway(format!("upstream sent an unusable pack: {inner}"))
        }
        other => XrpcError::bad_gateway(other.to_string()),
    }
}

fn pack_too_large(byte_limit: MaxWireBytes) -> XrpcError {
    XrpcError::request_too_large(format!(
        "upstream pack exceeds this knot's limit of {} bytes",
        byte_limit.get()
    ))
}

fn remote_fetch_error(credentialed: bool, error: FetchError) -> XrpcError {
    if credentialed && !matches!(error, FetchError::PackTooLarge { .. }) {
        XrpcError::bad_gateway(
            "the authenticated source could not be read; retry with fresh credentials",
        )
    } else {
        map_fetch(error)
    }
}

pub(crate) async fn upstream_refs<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    upstream: &Upstream,
    prefixes: Vec<String>,
) -> Result<UpstreamRefs, XrpcError> {
    match upstream {
        Upstream::Local(grant, _) => {
            let repos = state.repos.clone();
            let grant = grant.clone();
            run_blocking(move || {
                let repo = repos.open(&grant)?;
                let prefixes: Vec<&str> = prefixes.iter().map(String::as_str).collect();
                knot_pack::local_refs(&repo, &prefixes).map_err(XrpcError::from)
            })
            .await
        }
        Upstream::Remote(url, credentials) => {
            let prefixes: Vec<&str> = prefixes.iter().map(String::as_str).collect();
            let http = credentials.as_ref().map_or_else(
                || std::sync::Arc::clone(&state.git_http),
                |auth| auth.transport(std::sync::Arc::clone(&state.git_http)),
            );
            knot_pack::remote_refs(http.as_ref(), url, &prefixes)
                .await
                .map_err(|error| remote_fetch_error(credentials.is_some(), error))
        }
    }
}

pub(crate) async fn fetch_pack_into<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    upstream: &Upstream,
    wants: WantOids,
    haves: HaveOids,
    // must be what the upstream advertised, or a sha256 source refuses the request
    object_format: ObjectFormat,
    byte_limit: MaxWireBytes,
    pack_path: &Path,
) -> Result<(), XrpcError> {
    match upstream {
        Upstream::Local(grant, _) => {
            let repos = state.repos.clone();
            let grant = grant.clone();
            let pack_path = pack_path.to_path_buf();
            run_blocking(move || {
                let repo = repos.open(&grant)?;
                let mut out = std::fs::File::create(&pack_path)
                    .map_err(|error| XrpcError::internal(error.to_string()))?;
                knot_pack::local_pack_to(&repo, &wants, &haves, byte_limit, &mut out).map_err(
                    |error| match error {
                        FetchError::PackTooLarge { .. } => pack_too_large(byte_limit),
                        other => XrpcError::internal(other.to_string()),
                    },
                )
            })
            .await
        }
        Upstream::Remote(url, credentials) => {
            let http = credentials.as_ref().map_or_else(
                || std::sync::Arc::clone(&state.git_http),
                |auth| auth.transport(std::sync::Arc::clone(&state.git_http)),
            );
            let mut out = std::fs::File::create(pack_path)
                .map_err(|error| XrpcError::internal(error.to_string()))?;
            knot_pack::remote_pack_streamed(
                http.as_ref(),
                url,
                &wants,
                &haves,
                object_format,
                byte_limit,
                &mut out,
            )
            .await
            .map_err(|error| remote_fetch_error(credentials.is_some(), error))
        }
    }
}

pub(crate) fn connected(
    repo: &Repo,
    wants: Wants<'_>,
    haves: Haves<'_>,
) -> Result<bool, XrpcError> {
    repo.select_pack_objects_filtered(wants, haves, Filter::None, knot_pack::selection_budget())
        .map(|selection| selection.send.iter().all(|oid| repo.contains(*oid)))
        .map_err(XrpcError::from)
}

pub(crate) fn ingest_pack(
    repo: &Repo,
    pack: &Path,
    wants: &[Oid],
    haves: &[Oid],
) -> Result<(), XrpcError> {
    let staging =
        knot_git::Staging::new(repo).map_err(|error| XrpcError::internal(error.to_string()))?;
    knot_pack::ingest_pack_file(
        &staging.repo().objects_dir(),
        pack,
        &knot_pack::PackLimits::default(),
        repo.object_format().kind(),
    )
    .map_err(|error| XrpcError::bad_gateway(format!("fork source pack is unusable: {error}")))?;
    if !connected(staging.repo(), Wants::new(wants), Haves::new(haves))? {
        return Err(XrpcError::bad_gateway(
            "fork source sent an incomplete pack",
        ));
    }
    staging
        .migrate_into(repo)
        .map_err(|error| XrpcError::internal(error.to_string()))
}

pub(crate) async fn pull_objects<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    upstream: &Upstream,
    grant: &ReadGrant,
    wants: Vec<Oid>,
    haves: Vec<Oid>,
    object_format: ObjectFormat,
) -> Result<(), XrpcError> {
    let scratch = state.repos.scratch_dir().to_path_buf();
    std::fs::create_dir_all(&scratch).map_err(|error| XrpcError::internal(error.to_string()))?;
    let pack = tempfile::Builder::new()
        .prefix("pull-pack.")
        .tempfile_in(&scratch)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    fetch_pack_into(
        state,
        upstream,
        WantOids::new(wants.clone()),
        HaveOids::new(haves.clone()),
        object_format,
        MaxWireBytes::new(state.byte_limits.import_pack.get() as usize),
        pack.path(),
    )
    .await?;
    let repos = state.repos.clone();
    let target = grant.clone();
    run_blocking(move || ingest_pack(&repos.open(&target)?, pack.path(), &wants, &haves)).await
}

pub(crate) async fn fetch_commit<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    grant: &ReadGrant,
    source: &RepoDid,
    commit: Oid,
) -> Result<(), XrpcError> {
    let origin = crate::repos::source_of(
        state,
        &knot_record::manifest::ManifestSource::Tangled {
            did: source.clone(),
        },
    )
    .await?
    .url;
    let upstream = resolve_public_upstream(state, &origin)?;
    let repos = state.repos.clone();
    let target = grant.clone();
    let (haves, object_format) = run_blocking(move || {
        let repo = repos.open(&target)?;
        let haves: Vec<Oid> = repo
            .branches()?
            .into_iter()
            .map(|branch| branch.target)
            .collect();
        Ok((haves, repo.object_format()))
    })
    .await?;
    pull_objects(state, &upstream, grant, vec![commit], haves, object_format).await
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SourceKind {
    Fork,
    Import,
    #[serde(alias = "linked")]
    Authenticated,
}

pub(crate) fn apply_source_refs(
    repo: &Repo,
    refs: &UpstreamRefs,
    origin: &SourceUrl,
    kind: SourceKind,
) -> Result<(), XrpcError> {
    let placed = repo.references()?;
    let placed: std::collections::HashMap<&RefName, Oid> = placed
        .iter()
        .map(|have| (&have.name, have.target))
        .collect();
    let updates: Vec<RefUpdate> = refs
        .refs
        .iter()
        .filter_map(|record| match placed.get(&record.name) {
            None => Some(RefUpdate::Create {
                name: record.name.clone(),
                new: record.target,
            }),
            Some(&old) => (old != record.target).then(|| RefUpdate::Update {
                name: record.name.clone(),
                old,
                new: record.target,
            }),
        })
        .collect();
    if !updates.is_empty() {
        repo.update_refs(&updates)?;
    }
    let head = refs
        .head_symref
        .as_ref()
        .and_then(|head| head.branch_name())
        .or_else(|| {
            refs.head_target.and_then(|target| {
                refs.refs
                    .iter()
                    .find(|record| {
                        record.name.as_str().starts_with("refs/heads/") && record.target == target
                    })
                    .and_then(|record| record.name.branch_name())
            })
        });
    if let Some(head) = head {
        repo.set_head(&head)?;
    }
    // the appview's fork links read the upstream, so an import must not set it
    if kind == SourceKind::Fork {
        repo.set_origin_url(&OriginUrl::new(origin.as_str()))
            .map_err(XrpcError::from)?;
    }
    Ok(())
}
