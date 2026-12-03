use std::io::{BufRead, Cursor, Read};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use gix::refs::FullName;
use gix_hash::ObjectId;
use jacquard_common::types::did::Did;
use knotmirror_db::RepoRow;
use knotmirror_git::layout::Layout;
use knotmirror_types::jacquard_ext::DidDocumentExt as _;
use knotmirror_types::{KnotHost, KnotPolicy, KnotRepoUrl as _};
use thiserror::Error;
use tracing::debug;

use crate::Directory;
use crate::admission::BackfillAdmission;

const AGENT: &str = concat!("knotmirror/", env!("CARGO_PKG_VERSION"));
/// a knot is anyone's server, and gix sizes its index by the object count in the pack header
const PACK_LIMITS: PackLimits = PackLimits {
    time: Duration::from_secs(30 * 60),
    max_bytes: 8 << 30,
    max_objects: 20_000_000,
};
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
    #[error("public repo: {0}")]
    Layout(#[from] knotmirror_git::layout::Error),
    #[error("fetch task panicked")]
    Panicked,
}

#[derive(Debug, Error)]
pub enum BackfillGitError {
    #[error("init repo: {0}")]
    Init(gix_error::Error),
    #[error("repo: {0}")]
    Repo(#[from] knot_git::GitError),
    #[error("write: {0}")]
    Write(#[from] knot_resource::FsError),
    #[error("peel: {0}")]
    Peel(gix_error::Error),
    #[error("decode tag: {0}")]
    DecodeTag(gix_error::Error),
    #[error("connect host: {0}")]
    Connect(gix_error::Error),
    #[error("configure transport: {0}")]
    Configure(String),
    #[error("authenticate: {0}")]
    Authenticate(#[from] gix_transport::client::Error),
    #[error("handshake host: {0}")]
    Handshake(gix_error::Error),
    #[error("list cob refs: {0}")]
    LsRefs(gix_error::Error),
    #[error("fetch repo: {0}")]
    Fetch(gix_error::Error),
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
    let layout = layout.clone();
    let did = repo.did.clone();
    let refs = repo.refs.refs.clone();
    let default_branch_commit = tokio::task::spawn_blocking(move || {
        fetch_into_with_limits(
            &url,
            &Target::Public {
                layout: &layout,
                did: &did,
            },
            Some(&refs),
            default_branch,
            None,
            &PACK_LIMITS,
        )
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
    let document = tangled_axum::atproto::resolve_did_doc(directory, did)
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
    fetch_into_with_limits(
        url,
        &Target::Private(path),
        refs,
        default_branch,
        token,
        &PACK_LIMITS,
    )
}

enum Target<'a> {
    Public { layout: &'a Layout, did: &'a Did },
    Private(&'a Path),
}

impl Target<'_> {
    fn path(&self) -> std::borrow::Cow<'_, Path> {
        match self {
            Self::Public { layout, did } => layout.repo_path(did).into(),
            Self::Private(path) => (*path).into(),
        }
    }

    fn while_writable<T>(
        &self,
        run: impl FnOnce() -> Result<T, BackfillError>,
    ) -> Result<T, BackfillError> {
        match self {
            Self::Public { layout, did } => layout
                .while_writable(did, run)
                .ok_or(knotmirror_git::layout::Error::RepoNotFound)?,
            Self::Private(_) => run(),
        }
    }
}

fn fetch_into_with_limits(
    url: &str,
    target: &Target<'_>,
    refs: Option<&[u8]>,
    default_branch: FullName,
    token: Option<&str>,
    limits: &PackLimits,
) -> Result<Option<ObjectId>, BackfillError> {
    let started = Instant::now();
    let mut transport = gix_transport::client::blocking_io::connect::connect(
        url,
        gix_transport::client::blocking_io::connect::Options {
            version: gix_transport::Protocol::V2,
            ssh: Default::default(),
            trace: false,
        },
    )
    .map_err(BackfillGitError::Connect)?;
    // a private knot never asks for credentials, so the token goes with the first request
    if let Some(token) = token {
        transport
            .set_credentials(gix_transport::client::Credentials::UsernamePassword {
                username: "knotmirror".into(),
                password: token.into(),
                oauth_refresh_token: None,
            })
            .map_err(BackfillGitError::from)?;
    }
    // reqwest's own timeout restarts on every read, and a knot that keeps sending progress
    // would hold the fetch forever
    let deadline = started + limits.time;
    let configure_request: Box<
        gix_transport::client::blocking_io::http::reqwest::ConfigureRequestFn,
    > = Box::new(move |request| {
        *request.timeout_mut() = Some(deadline.saturating_duration_since(Instant::now()));
        Ok(())
    });
    transport
        .configure(&gix_transport::client::blocking_io::http::Options {
            follow_redirects:
                gix_transport::client::blocking_io::http::options::FollowRedirects::None,
            backend: Some(std::sync::Arc::new(std::sync::Mutex::new(
                gix_transport::client::blocking_io::http::reqwest::Options {
                    configure_client: None,
                    configure_request: Some(configure_request),
                },
            ))),
            ..Default::default()
        })
        .map_err(|e| BackfillGitError::Configure(e.to_string()))?;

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
    .map_err(BackfillGitError::Handshake)?;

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
    .map_err(BackfillGitError::LsRefs)?;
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

    let path = target.path();
    let (live, staging) = target.while_writable(|| {
        if !path.join("HEAD").exists() {
            gix::ThreadSafeRepository::init(
                path.as_ref(),
                gix::create::Kind::Bare,
                gix::create::Options {
                    object_hash: Some(object_hash),
                    ..Default::default()
                },
            )
            .map_err(BackfillGitError::Init)?;
        }
        let live = knot_git::Repo::open(path.as_ref()).map_err(BackfillGitError::from)?;
        if live.git().object_hash() != object_hash {
            return Err(BackfillGitError::ObjectFormatMismatch {
                local: live.git().object_hash(),
                remote: object_hash,
            }
            .into());
        }
        let staging = match target {
            Target::Public { layout, .. } => knot_git::Staging::in_directory(&live, layout.root()),
            Target::Private(_) => knot_git::Staging::new(&live),
        }
        .map_err(BackfillGitError::from)?;
        Ok((live, staging))
    })?;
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
            let mut pack =
                LimitedPack::new(pack, limits, started).map_err(gix_error::Error::from_error)?;
            gix_pack::Bundle::write_to_directory(
                &mut pack,
                Some(&pack_dir),
                progress,
                should_interrupt,
                Some(odb.clone()),
                object_hash,
                gix_pack::bundle::write::Options::default(),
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
            shared_repository_permissions: Default::default(),
            shallow: &gix_protocol::fetch::Shallow::NoChange,
            tags: gix_protocol::fetch::Tags::None,
            reject_shallow_remote: true,
        },
    )
    .map_err(BackfillGitError::Fetch)?;

    let packed_refs = packed_refs(repo, &refs)?;
    let head_file = format!("ref: {}\n", default_branch.as_bstr());
    target.while_writable(|| {
        if matches!(target, Target::Public { .. }) && !path.join("HEAD").is_file() {
            return Err(knotmirror_git::layout::Error::RepoNotFound.into());
        }
        live.with_ref_lock(|| {
            staging.migrate_into(&live)?;
            let git_dir = live.git().git_dir();
            let mode = knot_resource::FileMode::Inherited;
            knot_resource::atomic_write_bytes(&git_dir.join("packed-refs"), &packed_refs, mode)?;
            knot_resource::atomic_write_bytes(&git_dir.join("HEAD"), head_file.as_bytes(), mode)?;
            Ok::<_, BackfillGitError>(())
        })?;
        Ok(())
    })?;

    debug!(refs = refs.len(), "fetched and updated refs");
    Ok(default_branch_commit)
}

struct PackLimits {
    time: Duration,
    max_bytes: u64,
    max_objects: u32,
}

struct LimitedPack<'a> {
    inner: std::io::Chain<Cursor<[u8; 12]>, &'a mut dyn BufRead>,
    read: u64,
    max_bytes: u64,
    deadline: Instant,
}

impl<'a> LimitedPack<'a> {
    fn new(
        pack: &'a mut dyn BufRead,
        limits: &PackLimits,
        started: Instant,
    ) -> std::io::Result<Self> {
        let mut header = [0; 12];
        pack.read_exact(&mut header)?;
        let objects = u32::from_be_bytes([header[8], header[9], header[10], header[11]]);
        if objects > limits.max_objects {
            return Err(std::io::Error::other(format!(
                "the pack claims {objects} objects, more than {}",
                limits.max_objects
            )));
        }
        Ok(Self {
            inner: Cursor::new(header).chain(pack),
            read: 0,
            max_bytes: limits.max_bytes,
            deadline: started + limits.time,
        })
    }

    fn check(&self) -> std::io::Result<()> {
        if Instant::now() >= self.deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the knot took too long to send its pack",
            ));
        }
        if self.read > self.max_bytes {
            return Err(std::io::Error::other(format!(
                "the pack is over {} bytes",
                self.max_bytes
            )));
        }
        Ok(())
    }
}

impl Read for LimitedPack<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.check()?;
        let read = self.inner.read(buf)?;
        self.read += read as u64;
        Ok(read)
    }
}

impl BufRead for LimitedPack<'_> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        self.check()?;
        self.inner.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.read += amount as u64;
        self.inner.consume(amount);
    }
}

fn packed_refs(
    repo: &gix::Repository,
    refs: &[(ObjectId, FullName)],
) -> Result<Vec<u8>, BackfillGitError> {
    let mut out = b"# pack-refs with: peeled fully-peeled sorted \n".to_vec();
    for (oid, name) in refs {
        out.extend_from_slice(format!("{oid} {}\n", name.as_bstr()).as_bytes());
        if repo
            .find_header(*oid)
            .map_err(BackfillGitError::Peel)?
            .kind()
            != gix::object::Kind::Tag
        {
            continue;
        }
        let mut object = repo.find_object(*oid).map_err(BackfillGitError::Peel)?;
        while object.kind == gix::object::Kind::Tag {
            let target = object
                .to_tag_ref_iter()
                .target_id()
                .map_err(BackfillGitError::DecodeTag)?;
            object = repo.find_object(target).map_err(BackfillGitError::Peel)?;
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
    ) -> Result<gix_protocol::fetch::negotiate::Action, gix_error::Error> {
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
        for local_ref in store.iter()?.all().map_err(gix_error::Error::from_error)? {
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
    ) -> Result<(gix_protocol::fetch::negotiate::Round, bool), gix_error::Error> {
        gix_protocol::fetch::negotiate::one_round(
            &mut *self.negotiator,
            &mut self.graph,
            state,
            arguments,
            previous_response,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    use super::*;

    const TIP: &str = "1111111111111111111111111111111111111111";

    fn pkt(line: &[u8]) -> Vec<u8> {
        let mut out = format!("{:04x}", line.len() + 4).into_bytes();
        out.extend_from_slice(line);
        out
    }

    /// a v2 smart-http knot that answers a fetch with `pack`, after a `packfile` section header
    fn knot(pack: impl Fn(&mut TcpStream) + Send + Sync + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let pack = std::sync::Arc::new(pack);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let pack = pack.clone();
                std::thread::spawn(move || answer(&mut stream, &*pack));
            }
        });
        format!("http://{addr}/did:plc:limpet")
    }

    fn answer(stream: &mut TcpStream, pack: &dyn Fn(&mut TcpStream)) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        let mut length = 0;
        let mut chunked = false;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(value) = lower.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            chunked |= lower.starts_with("transfer-encoding:") && lower.contains("chunked");
            if line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        let mut body = Vec::new();
        if chunked {
            loop {
                let mut size = String::new();
                reader.read_line(&mut size).unwrap();
                let size = usize::from_str_radix(size.trim(), 16).unwrap();
                let mut chunk = vec![0; size + 2];
                reader.read_exact(&mut chunk).unwrap();
                body.extend_from_slice(&chunk[..size]);
                if size == 0 {
                    break;
                }
            }
        } else {
            body.resize(length, 0);
            reader.read_exact(&mut body).unwrap();
        }
        let body = String::from_utf8_lossy(&body);
        let (kind, reply) = if head.starts_with("GET") {
            let mut reply = pkt(b"# service=git-upload-pack\n");
            reply.extend_from_slice(b"0000");
            for line in [
                "version 2\n",
                "agent=fake\n",
                "ls-refs\n",
                "fetch\n",
                "object-format=sha1\n",
            ] {
                reply.extend(pkt(line.as_bytes()));
            }
            reply.extend_from_slice(b"0000");
            ("advertisement", reply)
        } else if body.contains("command=ls-refs") {
            let mut reply = pkt(format!("{TIP} refs/heads/main\n").as_bytes());
            reply.extend_from_slice(b"0000");
            ("result", reply)
        } else {
            let head = "HTTP/1.1 200 OK\r\ncontent-type: application/x-git-upload-pack-result\r\nconnection: close\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&pkt(b"packfile\n"));
            pack(stream);
            return;
        };
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/x-git-upload-pack-{kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            reply.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&reply);
    }

    /// pack bytes on sideband 1
    fn band(bytes: &[u8]) -> Vec<u8> {
        let mut line = vec![1];
        line.extend_from_slice(bytes);
        pkt(&line)
    }

    fn fetch(url: &str) -> Result<Option<ObjectId>, BackfillError> {
        fetch_within(url, PACK_LIMITS.time)
    }

    fn fetch_within(url: &str, time: Duration) -> Result<Option<ObjectId>, BackfillError> {
        let dir = tempfile::tempdir().unwrap();
        let main = FullName::try_from("refs/heads/main".to_owned()).unwrap();
        let limits = PackLimits {
            time,
            ..PACK_LIMITS
        };
        fetch_into_with_limits(
            url,
            &Target::Private(&dir.path().join("limpet.git")),
            None,
            main,
            Some("test-token"),
            &limits,
        )
    }

    const CHILD: &str = "KNOTMIRROR_SYNC_FETCH_CHILD";

    // an allocation failure aborts the process and no test can catch that. the fetch runs in a
    // child copy of this test
    #[test]
    fn a_pack_claiming_four_billion_objects_is_an_error_not_an_abort() {
        if let Ok(url) = std::env::var(CHILD) {
            assert!(fetch(&url).is_err());
            return;
        }
        let url = knot(|stream| {
            let mut header = b"PACK".to_vec();
            header.extend_from_slice(&2u32.to_be_bytes());
            header.extend_from_slice(&u32::MAX.to_be_bytes());
            let _ = stream.write_all(&band(&header));
            let _ = stream.write_all(b"0000");
        });
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "task::tests::a_pack_claiming_four_billion_objects_is_an_error_not_an_abort",
                "--nocapture",
            ])
            .env(CHILD, url)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "the fetch ended with {:?}: {}",
            child.status,
            String::from_utf8_lossy(&child.stderr)
        );
    }

    #[test]
    fn a_knot_that_never_finishes_its_pack_is_given_up_on() {
        let url = knot(|stream| {
            let mut header = b"PACK".to_vec();
            header.extend_from_slice(&2u32.to_be_bytes());
            header.extend_from_slice(&1u32.to_be_bytes());
            let _ = stream.write_all(&band(&header));
            while stream.write_all(&pkt(&[2, b'.'])).is_ok() {
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        let started = Instant::now();
        assert!(fetch_within(&url, Duration::from_secs(5)).is_err());
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "gave up after {:?}",
            started.elapsed()
        );
    }

    fn pack_with(objects: u32, body: &[u8]) -> Vec<u8> {
        let mut pack = b"PACK".to_vec();
        pack.extend_from_slice(&2u32.to_be_bytes());
        pack.extend_from_slice(&objects.to_be_bytes());
        pack.extend_from_slice(body);
        pack
    }

    fn limits(max_bytes: u64, max_objects: u32) -> PackLimits {
        PackLimits {
            time: Duration::from_secs(60),
            max_bytes,
            max_objects,
        }
    }

    #[test]
    fn a_limited_pack_passes_a_pack_within_its_limits_through_whole() {
        let bytes = pack_with(3, &[7; 100]);
        let mut source: &[u8] = &bytes;
        let mut pack = LimitedPack::new(&mut source, &limits(1024, 3), Instant::now()).unwrap();
        let mut read = Vec::new();
        pack.read_to_end(&mut read).unwrap();
        assert_eq!(read, bytes);
    }

    #[test]
    fn a_limited_pack_stops_at_its_byte_limit() {
        let bytes = pack_with(1, &[7; 4096]);
        let mut source: &[u8] = &bytes;
        let mut pack = LimitedPack::new(&mut source, &limits(64, 1), Instant::now()).unwrap();
        assert!(pack.read_to_end(&mut Vec::new()).is_err());
    }

    #[test]
    fn a_limited_pack_stops_at_its_deadline() {
        let bytes = pack_with(1, &[7; 64]);
        let mut source: &[u8] = &bytes;
        let long_ago = Instant::now() - Duration::from_secs(120);
        let mut pack = LimitedPack::new(&mut source, &limits(1024, 1), long_ago).unwrap();
        let error = pack.read_to_end(&mut Vec::new()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }
}
