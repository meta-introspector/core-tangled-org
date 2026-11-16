use std::path::Path;
use std::sync::atomic::AtomicBool;

use gix::refs::FullName;
use gix_hash::ObjectId;
use jacquard_common::types::did::Did;
use jacquard_identity::resolver::IdentityResolver as _;
use knotmirror_db::RepoRow;
use knotmirror_git::layout::Layout;
use knotmirror_types::jacquard_ext::DidDocumentExt as _;
use knotmirror_types::{KnotHost, KnotPolicy, KnotRepoUrl as _};
use thiserror::Error;
use tracing::debug;

use crate::Directory;
use crate::admission::BackfillAdmission;

const AGENT: &str = concat!("knotmirror/", env!("CARGO_PKG_VERSION"));
const LISTED_PREFIXES: [&str; 4] = ["refs/heads/", "refs/tags/", "refs/cobs/", "refs/tngl/keep/"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskDisposition {
    Finished {
        default_branch_commit: Option<ObjectId>,
    },
    Deferred,
}

#[derive(Debug, Error)]
pub enum BackfillError {
    #[error("resolve {0}: {1}")]
    Resolve(Did, String),
    #[error("{0} declares no knot service")]
    NoKnotEndpoint(Did),
    #[error("{0} declares an unusable knot endpoint: {1}")]
    UnsafeKnotEndpoint(Did, &'static str),
    #[error("malformed refs record: {0}")]
    MalformedRefs(String),
    #[error("git: {0}")]
    Git(#[from] BackfillGitError),
    #[error("fetch task panicked")]
    Panicked,
}

#[derive(Debug, Error)]
pub enum BackfillGitError {
    #[error("init repo: {0}")]
    Init(#[from] gix::init::Error),
    #[error("repo: {0}")]
    Repo(#[from] knot_git::GitError),
    #[error("write: {0}")]
    Write(#[from] knot_resource::FsError),
    #[error("peel: {0}")]
    Peel(#[from] gix::object::find::existing::Error),
    #[error("decode tag: {0}")]
    DecodeTag(#[from] gix_object::decode::Error),
    #[error("connect host: {0}")]
    Connect(#[from] gix_transport::client::blocking_io::connect::Error),
    #[error("handshake host: {0}")]
    Handshake(#[from] gix_protocol::handshake::Error),
    #[error("list cob refs: {0}")]
    LsRefs(#[from] gix_protocol::ls_refs::Error),
    #[error("fetch repo: {0}")]
    Fetch(#[from] gix_protocol::fetch::Error),
    #[error("authenticate: {0}")]
    Authenticate(#[from] gix_transport::client::Error),
    #[error("configure transport: {0}")]
    Configure(Box<dyn std::error::Error + Send + Sync>),
    #[error("unsupported object format: {0}")]
    ObjectFormat(String),
    #[error("object format mismatch: local {local}, knot {remote}")]
    ObjectFormatMismatch {
        local: gix_hash::Kind,
        remote: gix_hash::Kind,
    },
}

/// syncs git repository
pub async fn did_task(
    _http: &reqwest::Client,
    directory: &Directory,
    layout: &Layout,
    policy: KnotPolicy,
    repo: &RepoRow,
    admission: &BackfillAdmission,
    _permit: tokio::sync::OwnedSemaphorePermit,
) -> Result<TaskDisposition, BackfillError> {
    // git-fetch is usually done in three steps:
    // 1. handshake (host capability check)
    // 2. advertisement (ls-refs)
    // 3. git-upload-pack
    //
    // The handshake result will be cached per-host, and we already know the refs list (in db).
    // So we can go straight to git-upload-pack call.

    let knot = knot_host(directory, &repo.did, policy).await?;
    let knot_url = knot.url();
    tracing::Span::current().record("knot", knot_url.as_str());

    let Some(_knot_permit) = admission.try_acquire(knot_url).await else {
        return Ok(TaskDisposition::Deferred);
    };

    let default_branch = FullName::try_from(format!("refs/heads/{}", repo.refs.default_branch))
        .map_err(|e| BackfillError::MalformedRefs(e.to_string()))?;

    let url = knot.repo_url(repo.did.as_str());
    let path = layout.repo_path(&repo.did);
    let refs = repo.refs.refs.clone();
    let default_branch_commit = tokio::task::spawn_blocking(move || {
        fetch_into(&url, &path, Some(&refs), default_branch, None)
    })
    .await
    .map_err(|_| BackfillError::Panicked)??;

    Ok(TaskDisposition::Finished {
        default_branch_commit,
    })
}

/// The repo's own knot, from its DID document. Re-resolved every task: a repo can migrate.
pub(crate) async fn knot_host(
    directory: &Directory,
    did: &Did,
    policy: KnotPolicy,
) -> Result<KnotHost, BackfillError> {
    let document = directory
        .resolve_did_doc_owned(did)
        .await
        .map_err(|e| BackfillError::Resolve(did.clone(), e.to_string()))?;

    let endpoint = document
        .knot_endpoint()
        // TODO(post-1.0): remove legacy `#atproto_pds` fallback
        .or_else(|| document.pds_endpoint())
        .ok_or_else(|| BackfillError::NoKnotEndpoint(did.clone()))?;

    let host = policy
        .safe_knot_host(endpoint.as_ref())
        .map_err(|_reason| {
            BackfillError::UnsafeKnotEndpoint(did.clone(), "is invalid knot service endpoint")
        })?;

    Ok(host)
}

fn parse_refs(
    blob: &[u8],
    kind: gix_hash::Kind,
) -> Result<Vec<(ObjectId, FullName)>, BackfillError> {
    let malformed = |e: &dyn std::fmt::Display| BackfillError::MalformedRefs(e.to_string());
    let mut refs = gix::refs::packed::Iter::new(blob, kind)
        .map_err(|e| malformed(&e))?
        .map(|entry| entry.map_err(|e| malformed(&e)))
        // only branches and tags; e.g. nixpkgs' 400k+ `refs/pull/*` overflow the fetch request
        .filter(|entry| {
            entry.as_ref().map_or(true, |entry| {
                let name = entry.name.as_bstr();
                name.starts_with(b"refs/heads/") || name.starts_with(b"refs/tags/")
            })
        })
        .map(|entry| entry.map(|entry| (entry.target(), entry.name.to_owned())))
        .collect::<Result<Vec<_>, BackfillError>>()?;
    refs.sort_by(|(_, a), (_, b)| a.cmp(b));
    if let Some(pair) = refs.windows(2).find(|pair| pair[0].1 == pair[1].1) {
        return Err(malformed(&format_args!("duplicate ref {}", pair[0].1)));
    }
    Ok(refs)
}

pub(crate) fn fetch_into(
    url: &str,
    path: &Path,
    refs: Option<&[u8]>,
    default_branch: FullName,
    token: Option<&str>,
) -> Result<Option<ObjectId>, BackfillError> {
    let mut transport = gix_transport::client::blocking_io::connect::connect(
        url,
        gix_transport::client::blocking_io::connect::Options {
            version: gix_transport::Protocol::V2,
            ssh: Default::default(),
            trace: false,
        },
    )
    .map_err(BackfillGitError::from)?;
    if let Some(token) = token {
        authenticate(&mut transport, token)?;
    }

    let mut progress = gix::progress::Discard;
    let should_interrupt = AtomicBool::new(false);

    // TODO: cache per knot. We ignore `handshake.refs` which will be None for v2 protocol anyhow
    let mut handshake = gix_protocol::handshake(
        &mut transport,
        gix_transport::Service::UploadPack,
        // no auth
        |_| Ok(None),
        Default::default(),
        &mut progress,
    )
    .map_err(BackfillGitError::from)?;

    let object_hash = match handshake
        .capabilities
        .capability("object-format")
        .and_then(|c| c.value())
    {
        Some(format) => format
            .to_string()
            .parse()
            .map_err(BackfillGitError::ObjectFormat)?,
        None => gix_hash::Kind::Sha1,
    };

    // TODO(pre-1.0): restore this just before the release
    let _refs = refs.map(|refs| parse_refs(refs, object_hash)).transpose()?;
    let mut refs: Vec<(ObjectId, FullName)> = Vec::new();
    // cob and keep refs aren't in the refs record; the knot lists them only on an explicit ref-prefix
    let mut prefixes = gix_protocol::ls_refs::RefPrefixes::new();
    prefixes.extend(LISTED_PREFIXES.map(Into::into));
    let ls_refs = gix_protocol::LsRefsCommand::new(
        Some(prefixes),
        &handshake.capabilities,
        ("agent", Some(AGENT.into())),
    )
    .invoke_blocking(&mut transport, &mut progress, false)
    .map_err(BackfillGitError::from)?;
    for remote_ref in &ls_refs {
        let (name, Some(oid), _) = remote_ref.unpack() else {
            continue;
        };
        if !LISTED_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix.as_bytes()))
        {
            continue;
        }
        let name = FullName::try_from(name.to_owned())
            .map_err(|e| BackfillError::MalformedRefs(e.to_string()))?;
        refs.push((oid.to_owned(), name));
    }
    refs.sort_by(|(_, a), (_, b)| a.cmp(b));
    let default_branch_commit = refs
        .iter()
        .find(|(_, name)| *name == default_branch)
        .map(|(oid, _)| *oid);

    if !path.join("HEAD").exists() {
        gix::ThreadSafeRepository::init(
            path,
            gix::create::Kind::Bare,
            gix::create::Options {
                object_hash: Some(object_hash),
                ..Default::default()
            },
        )
        .map_err(BackfillGitError::from)?;
    }
    let live = knot_git::Repo::open(path).map_err(BackfillGitError::from)?;
    if live.git().object_hash() != object_hash {
        return Err(BackfillGitError::ObjectFormatMismatch {
            local: live.git().object_hash(),
            remote: object_hash,
        }
        .into());
    }
    let staging = knot_git::Staging::new(&live).map_err(BackfillGitError::from)?;
    let repo = staging.repo().git();

    let pack_dir = staging.repo().objects_dir().join("pack");
    let odb = repo.objects.clone();

    let cache = live.git().commit_graph_if_enabled().ok().flatten();
    let mut negotiate = StoredRefs {
        repo,
        live: live.git(),
        wants: &refs,
        negotiator: gix_negotiate::Algorithm::Consecutive.into_negotiator(),
        graph: repo.revision_graph(cache.as_ref()),
    };

    gix_protocol::fetch(
        &mut negotiate,
        |pack, progress, should_interrupt| {
            gix_pack::Bundle::write_to_directory(
                pack,
                Some(&pack_dir),
                progress,
                should_interrupt,
                Some(odb.clone()),
                gix_pack::bundle::write::Options {
                    object_hash,
                    ..Default::default()
                },
            )
            .map(|_| true)
        },
        &mut progress,
        &should_interrupt,
        gix_protocol::fetch::Context {
            handshake: &mut handshake,
            transport: &mut transport,
            user_agent: ("agent", Some(AGENT.into())),
            trace_packetlines: false,
        },
        gix_protocol::fetch::Options {
            shallow_file: path.join("shallow"),
            shallow: &gix_protocol::fetch::Shallow::NoChange,
            tags: gix_protocol::fetch::Tags::None,
            reject_shallow_remote: true,
        },
    )
    .map_err(BackfillGitError::from)?;

    let packed_refs = packed_refs(repo, &refs)?;
    let head_file = format!("ref: {}\n", default_branch.as_bstr());
    live.with_ref_lock(|| {
        staging.migrate_into(&live)?;
        let git_dir = live.git().git_dir();
        let mode = knot_resource::FileMode::Inherited;
        knot_resource::atomic_write_bytes(&git_dir.join("packed-refs"), &packed_refs, mode)?;
        knot_resource::atomic_write_bytes(&git_dir.join("HEAD"), head_file.as_bytes(), mode)?;
        Ok::<_, BackfillGitError>(())
    })?;

    debug!(refs = refs.len(), "fetched and updated refs");
    Ok(default_branch_commit)
}

/// knots never challenge for a private repo, which is why the token goes with the first request.
/// redirects stay off or the token follows them to another host
fn authenticate(
    transport: &mut impl gix_transport::client::TransportWithoutIO,
    token: &str,
) -> Result<(), BackfillGitError> {
    use gix_transport::client::blocking_io::http;

    transport.set_identity(gix_transport::client::Account {
        username: "knotmirror".into(),
        password: token.into(),
        oauth_refresh_token: None,
    })?;
    let options = http::Options {
        follow_redirects: http::options::FollowRedirects::None,
        ..Default::default()
    };
    transport
        .configure(&options)
        .map_err(BackfillGitError::Configure)?;
    Ok(())
}

fn packed_refs(
    repo: &gix::Repository,
    refs: &[(ObjectId, FullName)],
) -> Result<Vec<u8>, BackfillGitError> {
    let mut out = b"# pack-refs with: peeled fully-peeled sorted \n".to_vec();
    for (oid, name) in refs {
        out.extend_from_slice(format!("{oid} {}\n", name.as_bstr()).as_bytes());
        if repo.find_header(*oid)?.kind() != gix::object::Kind::Tag {
            continue;
        }
        let mut object = repo.find_object(*oid)?;
        while object.kind == gix::object::Kind::Tag {
            let target = object.to_tag_ref_iter().target_id()?;
            object = repo.find_object(target)?;
        }
        out.extend_from_slice(format!("^{}\n", object.id).as_bytes());
    }
    Ok(out)
}

struct StoredRefs<'a, 'cache> {
    repo: &'a gix::Repository,
    live: &'a gix::Repository,
    wants: &'a [(ObjectId, FullName)],
    negotiator: Box<dyn gix_negotiate::Negotiator>,
    graph: gix_negotiate::Graph<'a, 'cache>,
}

impl gix_protocol::fetch::Negotiate for StoredRefs<'_, '_> {
    fn mark_complete_and_common_ref(
        &mut self,
    ) -> Result<gix_protocol::fetch::negotiate::Action, gix_protocol::fetch::negotiate::Error> {
        use gix::refs::file::ReferenceExt as _;
        use gix_object::Exists as _;
        use gix_protocol::fetch::negotiate::Action;

        let (repo, wants) = (self.repo, self.wants);
        if wants.is_empty() {
            return Ok(Action::NoChange);
        }

        let known: Vec<bool> = wants
            .iter()
            .map(|(oid, _)| repo.objects.exists(oid))
            .collect();
        if known.iter().all(|k| *k) {
            return Ok(Action::SkipToRefUpdate);
        }

        for (oid, _) in wants.iter().zip(&known).filter_map(|(w, k)| k.then_some(w)) {
            // TODO(boltless): load known commit to find max commit_time (used for cutoff_date)
            self.negotiator.known_common(*oid, &mut self.graph)?;
        }

        // TODO(boltless): walk parents back like
        // [`gix_protocol::fetch::negotiate::mark_recent_complete_commits`] does.
        let store = &self.live.refs;
        let packed = store.cached_packed_buffer()?;
        let mut tips = Vec::new();
        for local_ref in store.iter()?.all()? {
            let mut local_ref = local_ref?;
            let id = local_ref.peel_to_id_packed(
                store,
                &repo.objects,
                packed.as_ref().map(|b| &***b),
            )?;
            tips.push(id);
        }
        for tip in tips {
            self.negotiator.add_tip(tip, &mut self.graph)?;
        }

        Ok(Action::MustNegotiate {
            remote_ref_target_known: known,
        })
    }

    fn add_wants(
        &mut self,
        arguments: &mut gix_protocol::fetch::Arguments,
        remote_ref_target_known: &[bool],
    ) -> bool {
        let mut has_want = false;
        for (oid, _) in self
            .wants
            .iter()
            .zip(remote_ref_target_known)
            .filter_map(|(want, known)| (!known).then_some(want))
        {
            arguments.want(oid);
            has_want = true;
        }
        has_want
    }

    fn one_round(
        &mut self,
        state: &mut gix_protocol::fetch::negotiate::one_round::State,
        arguments: &mut gix_protocol::fetch::Arguments,
        previous_response: Option<&gix_protocol::fetch::Response>,
    ) -> Result<(gix_protocol::fetch::negotiate::Round, bool), gix_protocol::fetch::negotiate::Error>
    {
        gix_protocol::fetch::negotiate::one_round(
            &mut *self.negotiator,
            &mut self.graph,
            state,
            arguments,
            previous_response,
        )
    }
}
