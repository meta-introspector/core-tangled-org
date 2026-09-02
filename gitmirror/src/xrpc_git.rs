use axum::extract::State;
use bobbin_knot_proxy::KnotHost;
use bobbin_types::sh_tangled::git::merge_commit;
use jacquard_axum::service_auth::ServiceAuth;
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_identity::resolver::IdentityResolver as _;
use tracing::info;

use crate::auth::ExtractAnyServiceAuth;
use crate::git_repo_ext::{MergeError, RepositoryExt as _};
use crate::repo_did::DidDocumentExt as _;
use crate::xrpc::{find_commit, XrpcError, XrpcState};

const AGENT: &str = concat!("gitmirror/", env!("CARGO_PKG_VERSION"));

const COMMITTER_NAME: &str = "Tangled";
const COMMITTER_EMAIL: &str = "noreply@tangled.sh";
const REPO_PUSH_NSID: &str = "sh.tangled.repo.push";

enum MergeStyle {
    Rebase,
    // TODO(post-1.0): support more merge strategies
    // Merge,
    // RebaseMerge,
    // SquashRebase,
    // SquashRebaseMerge,
    // FastForwardOnly,
}

impl MergeStyle {
    fn parse(style: &str) -> Option<Self> {
        match style {
            "rebase" => Some(Self::Rebase),
            _ => None,
        }
    }
}

pub(crate) async fn merge_commit(
    State(state): State<XrpcState>,
    ExtractAnyServiceAuth(auth, token): ExtractAnyServiceAuth,
    ExtractXrpc(input): ExtractXrpc<merge_commit::MergeCommitRequest>,
) -> Result<XrpcResponse<merge_commit::MergeCommitRequest>, XrpcError> {
    if !auth
        .lxm
        .as_ref()
        .is_some_and(|lxm| lxm.as_str() == REPO_PUSH_NSID)
    {
        return Err(XrpcError::Unauthorized(format!(
            "the token is bound to {:?}, which is not the push method",
            auth.lxm.as_ref().map(|lxm| lxm.as_str())
        )));
    }

    // 1. validate inputs
    let merge_style = MergeStyle::parse(input.style.as_str()).ok_or_else(|| {
        XrpcError::InvalidRequest(format!("unknown merge style: {:?}", input.style.as_str()))
    })?;
    let target_branch =
        gix::refs::FullName::try_from(format!("refs/heads/{}", input.target.branch.as_str()))
            .map_err(|e| {
                XrpcError::InvalidRequest(format!(
                    "bad branch name {:?}: {e}",
                    input.target.branch.as_str()
                ))
            })?;

    // 2. load target & source repos as scratch repo.
    let scratch = state
        .layout
        .open_scratch(&[&input.target.repo, &input.source.repo])
        .map_err(|e| XrpcError::Internal(e.to_string()))?
        .ok_or_else(|| XrpcError::RepoNotFound { detail: "repo not found".to_string() })?;
    let source_commit_id = find_commit(&scratch, input.source.commit.as_str())?;
    let target_commit_id = find_commit(&scratch, input.target.commit.as_str())?;

    // TODO(boltless): check knot reachability here

    let mut hidden = vec![target_commit_id];
    if input.source.repo == input.target.repo {
        hidden.push(source_commit_id);
    }

    let remote = {
        let repo = input.target.repo.as_str();
        let document = state
            .resolver()
            .resolve_did_doc_owned(&input.target.repo)
            .await
            .map_err(|e| XrpcError::Internal(format!("could not resolve {repo}: {e}")))?;
        let endpoint = document
            .knot_endpoint()
            // TODO(post-1.0): remove legacy `#atproto_pds` fallback
            .or_else(|| document.pds_endpoint())
            .ok_or_else(|| {
                XrpcError::InvalidRequest(format!("{repo} declares no knot service"))
            })?;
        let knot = safe_knot_host(endpoint.as_str(), state.knot_policy).map_err(|_reason| {
            XrpcError::InvalidRequest(format!("{repo} declares invalid knot service endpoint"))
        })?;

        let audience = knot_service_did(&knot);
        if auth.aud.audience().as_str() != audience {
            return Err(XrpcError::Unauthorized(format!(
                "the token is audienced to {}, but {repo} is hosted on {audience}",
                auth.aud.as_str()
            )));
        }

        format!("{}{}", knot.url(), repo)
    };

    let http = state.http.clone();
    let committer = gix::actor::Signature {
        name: COMMITTER_NAME.into(),
        email: COMMITTER_EMAIL.into(),
        time: gix::date::Time::new(chrono::Utc::now().timestamp(), 0),
    };
    // NOTE: gix's async traits doesn't implement `Send`, so we should basically do a blocking IO
    // while pushing. Not using `gix_transport::blocking_io` because that one is for one-shot and
    // loose connection between handshake & git-receive-pack calls.
    // TODO(boltless): implement `gix_transport::async_io_send` or something like that.
    let runtime = tokio::runtime::Handle::current();
    let (merged, statuses) = tokio::task::spawn_blocking(move || {
        // 3. merge
        let merged = match merge_style {
            MergeStyle::Rebase => scratch.rebase(source_commit_id, target_commit_id, committer),
            // TODO(post-1.0): support more merge strategies
        }
        .map_err(|e| match e {
            MergeError::Conflicts(paths) => XrpcError::MergeConflict(paths),
            _ => XrpcError::Internal(e.to_string()),
        })?;

        // 4. push the merged tip to the target repository
        let mut transport = crate::git_transport::HttpTransport::new(http, remote.clone(), token);
        let mut session = runtime
            .block_on(gix_receive_pack::Session::handshake(
                &mut transport,
                Some(AGENT),
            ))
            .map_err(|e| XrpcError::Internal(format!("{remote}: {e}")))?;

        let pack = build_pack(&scratch, session.advertised(), merged, hidden)
            .map_err(|e| XrpcError::Internal(format!("{e:#}")))?;

        let statuses = runtime
            .block_on(session.push(
                false,
                &[gix_receive_pack::Update {
                    name: target_branch,
                    expected_old: target_commit_id,
                    new: merged,
                }],
                pack.as_deref(),
                gix_receive_pack::Options {
                    atomic: true,
                    push_options: &[],
                    quiet: false,
                },
                &mut gix::progress::Discard,
                &gix::interrupt::IS_INTERRUPTED,
            ))
            .map_err(|e| XrpcError::Internal(format!("{remote}: {e}")))?;
        Ok::<_, XrpcError>((merged, statuses))
    })
    .await
    .map_err(|e| XrpcError::Internal(e.to_string()))??;

    if let Some(reason) = statuses.iter().find_map(|s| s.status.as_ref().err()) {
        return Err(XrpcError::PushRejected(reason.to_string()));
    }

    info!(
        pusher = %auth.iss.as_str(),
        repo = %input.target.repo.as_str(),
        branch = %input.target.branch.as_str(),
        commit = %merged,
        "merged"
    );
    Ok(XrpcResponse(()))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct KnotPolicy {
    pub allow_private: bool,
    pub require_https: bool,
}

fn safe_knot_host(endpoint: &str, policy: KnotPolicy) -> Result<KnotHost, &'static str> {
    let host = KnotHost::parse(endpoint).map_err(|_| "is not a usable base URL")?;
    if policy.require_https && host.url().scheme() != "https" {
        return Err("is not https");
    }
    if !policy.allow_private && host.private_literal_reason().is_some() {
        return Err("is a private address");
    }
    Ok(host)
}

/// The DID a knot serving this host is addressed by, built exactly as Go's `serviceauth.DidWeb`
/// (xrpc/serviceauth/service_auth.go:22) builds it: the authority, with `:` percent-encoded. The
/// `url` crate leaves out a default port, and so does the hostname the appview mints from.
fn knot_service_did(knot: &KnotHost) -> String {
    let url = knot.url();
    match url.port() {
        // `did:web` percent-encodes the port separator; everything after it is the method-specific
        // id, where a bare `:` would read as a path segment.
        Some(port) => format!("did:web:{}%3A{port}", url.host_str().unwrap_or_default()),
        None => format!("did:web:{}", url.host_str().unwrap_or_default()),
    }
}

/// The packfile the knot is missing: every object reachable from `new_commit_id` that neither
/// `hidden` nor anything `advertised` already accounts for — its ref tips and its `.have` lines,
/// which name the tips of its alternates.
///
/// Only the ids this repository can actually load make it into the exclusion set: the walk reads
/// each one to mark its ancestry uninteresting, so an advertised tip a lagging mirror does not yet
/// have would otherwise fail the walk rather than merely widen the pack.
///
/// `None` when the knot already holds every object the update names, which a fast-forward within
/// one repository is: there is then nothing to build a pack out of. A knot reads the body to its
/// end and stages nothing (`knot-pack::receive::stage_pack_bytes` treats empty as no pack), so the
/// body simply stops after the command block.
fn build_pack(
    scratch: &crate::git::TempRepository,
    advertised: &gix_receive_pack::ReceivePackAdvertisement,
    new_commit_id: gix::ObjectId,
    hidden: Vec<gix::ObjectId>,
) -> anyhow::Result<Option<Vec<u8>>> {
    use gix::parallel::{reduce::Finalize as _, InOrderIter};
    use gix::progress::Discard;
    use gix_pack::data::{output, Version};

    const CHUNK_SIZE: usize = 50;

    anyhow::ensure!(
        advertised.capabilities.contains("ofs-delta"),
        "the knot does not read offset deltas"
    );
    let object_hash = advertised.object_hash()?;
    anyhow::ensure!(
        object_hash == scratch.object_hash(),
        "the knot speaks {object_hash} but the mirror is {}",
        scratch.object_hash()
    );

    let mut objects = scratch.objects.clone().into_inner();
    objects.prevent_pack_unload();

    // The walk loads every hidden id to mark its ancestry uninteresting, so one it cannot load
    // fails the whole walk — and the knot advertises refs a mirror that is behind may not have yet.
    // Peeling is what turns an advertised annotated tag into the commit the walk wants.
    let hidden: Vec<_> = hidden
        .into_iter()
        .chain(advertised.remote_refs.values().copied())
        .chain(advertised.advertised_haves.iter().copied())
        .filter_map(|id| Some(scratch.find_object(id).ok()?.peel_to_commit().ok()?.id))
        .collect();
    let commits: Vec<gix::ObjectId> = scratch
        .rev_walk([new_commit_id])
        .with_hidden(hidden)
        .all()?
        .map(|info| info.map(|info| info.id))
        .collect::<Result<_, _>>()?;
    if commits.is_empty() {
        return Ok(None);
    }

    // ponytail: the exclusion is commit-level only, so an object the knot already has can still be
    // sent when a commit's own diff reintroduces it — `gix-pack` keeps the set of objects it has
    // seen private and offers no way to seed it with the remote's. The fix is hand-rolled counting
    // straight into `Vec<Count>`.
    let (counts, _) = output::count::objects(
        objects.clone(),
        Box::new(commits.into_iter().map(Ok)),
        &Discard,
        &gix::interrupt::IS_INTERRUPTED,
        output::count::objects::Options {
            // TODO(boltless): get thread limit like knot does
            thread_limit: Some(1),
            chunk_size: CHUNK_SIZE,
            input_object_expansion:
                output::count::objects::ObjectExpansion::TreeAdditionsComparedToAncestor,
        },
    )?;

    let num_entries = u32::try_from(counts.len())
        .map_err(|_| anyhow::anyhow!("{} objects do not fit into a pack", counts.len()))?;
    let counted = output::entry::iter_from_counts(
        counts,
        objects,
        Box::new(Discard),
        output::entry::iter_from_counts::Options {
            // TODO(boltless): get thread limit like knot does
            thread_limit: Some(1),
            mode: output::entry::iter_from_counts::Mode::PackCopyAndBaseObjects,
            allow_thin_pack: false,
            chunk_size: CHUNK_SIZE,
            version: Version::V2,
        },
    );

    // Entries have to reach the writer in the order they were counted, because an offset delta
    // refers to its base by index into that very sequence.
    let mut in_order = InOrderIter::from(counted);
    let mut pack = Vec::new();
    // The `PACK` header and the trailing checksum are the writer's own doing; driving it to
    // exhaustion is what produces them.
    let mut writer = output::bytes::FromEntriesIter::new(
        in_order.by_ref(),
        &mut pack,
        num_entries,
        Version::V2,
        object_hash,
    );
    writer.try_fold((), |(), written| written.map(|_| ()))?;

    let stats = in_order.inner.finalize()?;
    anyhow::ensure!(
        stats.missing_objects == 0,
        "{} object(s) could not be found, which would have produced a corrupt pack",
        stats.missing_objects
    );

    Ok(Some(pack))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jacquard_common::types::did::Did;
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use crate::layout::Layout;

    const TARGET_DID: &str = "did:plc:upstream";
    const SOURCE_DID: &str = "did:plc:fork";
    const CHANGE_ID: &str = "zzzzkzkzkzkzkzkzkzkzkzkzkzkz";

    fn committer() -> gix::actor::Signature {
        gix::actor::Signature {
            name: COMMITTER_NAME.into(),
            email: COMMITTER_EMAIL.into(),
            time: gix::date::Time::new(chrono::Utc::now().timestamp(), 0),
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// `git hash-object` and friends need the object on stdin.
    fn git_stdin(dir: &Path, args: &[&str], stdin: &[u8]) -> String {
        let mut child = Command::new("git")
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn git");
        child.stdin.take().unwrap().write_all(stdin).unwrap();
        let out = child.wait_with_output().expect("run git");
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// Loose objects under a bare repo's `objects` dir, ignoring `info` and `pack`.
    fn count_loose_objects(objects: &Path) -> usize {
        let mut n = 0;
        for shard in std::fs::read_dir(objects).unwrap() {
            let shard = shard.unwrap();
            let name = shard.file_name();
            if name == "info" || name == "pack" || !shard.file_type().unwrap().is_dir() {
                continue;
            }
            n += std::fs::read_dir(shard.path()).unwrap().count();
        }
        n
    }

    struct Fixture {
        root: tempfile::TempDir,
        layout: Layout,
        /// The target branch tip, living only in the target mirror.
        onto: gix::ObjectId,
        /// The source tip, living only in the source mirror.
        source: gix::ObjectId,
        /// The tree real `git rebase` produces for the same replay.
        expected_tree: gix::ObjectId,
    }

    impl Fixture {
        fn objects(&self, did: &str) -> PathBuf {
            self.layout.repo_path(&Did::raw(did.into())).join("objects")
        }
    }

    /// Two mirrors sharing a base commit, the real gitmirror shape: the target tip is only in the
    /// target's mirror and the source tip only in the source's. The source's first commit carries a
    /// hand-written `change-id`, which `git commit` cannot produce.
    fn two_mirrors(target_a: &str, source_a: &str) -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let repo_base = root.path().join("repos");
        std::fs::create_dir_all(&repo_base).unwrap();

        let target = root.path().join("target");
        std::fs::create_dir_all(&target).unwrap();
        git(&target, &["init", "-q", "-b", "main"]);
        std::fs::write(target.join("a.txt"), "line1\nline2\nline3\n").unwrap();
        git(&target, &["add", "."]);
        git(&target, &["commit", "-q", "-m", "shared ancestor"]);

        // Fork before the target moves on, so neither tip is reachable from the other.
        let source = root.path().join("source");
        git(
            root.path(),
            &[
                "clone",
                "-q",
                target.to_str().unwrap(),
                source.to_str().unwrap(),
            ],
        );

        std::fs::write(target.join("a.txt"), target_a).unwrap();
        git(&target, &["add", "-A"]);
        git(&target, &["commit", "-q", "-m", "target moves on"]);

        std::fs::write(source.join("a.txt"), source_a).unwrap();
        git(&source, &["add", "-A"]);
        let tree = git(&source, &["write-tree"]);
        let parent = git(&source, &["rev-parse", "HEAD"]);
        let raw = format!(
            "tree {tree}\nparent {parent}\n\
             author A <a@example.com> 1700000060 +0000\n\
             committer C <c@example.com> 1700000060 +0000\n\
             change-id {CHANGE_ID}\n\n\
             source edit with a change-id\n"
        );
        let id = git_stdin(
            &source,
            &["hash-object", "-t", "commit", "-w", "--stdin"],
            raw.as_bytes(),
        );
        git(&source, &["update-ref", "refs/heads/main", &id]);
        git(&source, &["reset", "-q", "--hard", "main"]);
        std::fs::write(source.join("source.txt"), "mine\n").unwrap();
        git(&source, &["add", "-A"]);
        git(&source, &["commit", "-q", "-m", "plain follow-up"]);

        let onto = git(&target, &["rev-parse", "HEAD"]);
        let source_tip = git(&source, &["rev-parse", "HEAD"]);

        for (did, src) in [(TARGET_DID, &target), (SOURCE_DID, &source)] {
            git(
                root.path(),
                &[
                    "clone",
                    "-q",
                    "--bare",
                    src.to_str().unwrap(),
                    repo_base.join(did).to_str().unwrap(),
                ],
            );
        }

        // The baseline: what real `git rebase` makes of the same replay. Run after the mirrors are
        // cloned, so it can't influence what they hold.
        git(&source, &["remote", "add", "up", target.to_str().unwrap()]);
        git(&source, &["fetch", "-q", "up"]);
        let rebase = Command::new("git")
            .args(["rebase", "-q", &onto])
            .current_dir(&source)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .expect("run git rebase");
        let expected_tree = if rebase.status.success() {
            git(&source, &["rev-parse", "HEAD^{tree}"])
        } else {
            // A conflicting fixture has no baseline tree; the test asserting the conflict ignores it.
            onto.clone()
        };

        Fixture {
            layout: Layout::new(repo_base),
            onto: gix::ObjectId::from_hex(onto.as_bytes()).unwrap(),
            source: gix::ObjectId::from_hex(source_tip.as_bytes()).unwrap(),
            expected_tree: gix::ObjectId::from_hex(expected_tree.as_bytes()).unwrap(),
            root,
        }
    }

    fn scratch(fixture: &Fixture) -> crate::git::TempRepository {
        fixture
            .layout
            .open_scratch(&[&Did::raw(TARGET_DID.into()), &Did::raw(SOURCE_DID.into())])
            .unwrap()
            .unwrap()
    }

    #[test]
    fn a_cross_mirror_rebase_matches_git_and_keeps_the_change_id() {
        // The target edits the last line, the source the first: a clean three-way merge.
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let before: Vec<usize> = [TARGET_DID, SOURCE_DID]
            .iter()
            .map(|did| count_loose_objects(&fixture.objects(did)))
            .collect();

        let repo = scratch(&fixture);
        let tip = repo
            .rebase(fixture.source, fixture.onto, committer())
            .expect("a clean rebase");
        assert_eq!(
            repo.find_commit(tip).unwrap().tree_id().unwrap().detach(),
            fixture.expected_tree,
            "tree differs from what `git rebase` produces"
        );

        // The `change-id` rides along on the rewritten commit, which `git rebase` itself drops.
        let replayed = repo.find_commit(tip).unwrap();
        let first = replayed.decode().unwrap().parents().next().unwrap();
        let first = repo.find_commit(first).unwrap();
        let decoded = first.decode().unwrap();
        assert_eq!(
            decoded
                .extra_headers()
                .find("change-id")
                .map(|v| v.to_string())
                .as_deref(),
            Some(CHANGE_ID),
        );
        // Author preserved, committer replaced by ours.
        assert_eq!(decoded.author().unwrap().email, "a@example.com");
        assert_eq!(decoded.committer().unwrap().email, COMMITTER_EMAIL);

        // Nothing was written to either mirror: the replay lives in the scratch repo's memory.
        for (did, before) in [TARGET_DID, SOURCE_DID].iter().zip(before) {
            assert_eq!(
                count_loose_objects(&fixture.objects(did)),
                before,
                "{did} mirror was mutated"
            );
        }
        drop(fixture.root);
    }

    /// What a knot advertises for a target sitting at `onto`, plus a ref the mirror has never seen
    /// — a branch pushed to the knot after the mirror last fetched.
    fn advertisement(onto: gix::ObjectId) -> gix_receive_pack::ReceivePackAdvertisement {
        let (capabilities, _) = gix_transport::client::Capabilities::from_bytes(
            b"\0report-status delete-refs atomic ofs-delta side-band-64k",
        )
        .unwrap();
        gix_receive_pack::ReceivePackAdvertisement {
            server_protocol_version: gix_transport::Protocol::V1,
            capabilities,
            remote_refs: [
                (gix::refs::FullName::try_from("refs/heads/main").unwrap(), onto),
                (
                    gix::refs::FullName::try_from("refs/heads/elsewhere").unwrap(),
                    gix::ObjectId::from_hex(b"1111111111111111111111111111111111111111").unwrap(),
                ),
            ]
            .into_iter()
            .collect(),
            advertised_haves: Vec::new(),
        }
    }

    #[test]
    fn the_pack_carries_everything_the_knot_is_missing() {
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let repo = scratch(&fixture);
        let merged = repo
            .rebase(fixture.source, fixture.onto, committer())
            .expect("a clean rebase");

        let pack = build_pack(
            &repo,
            &advertisement(fixture.onto),
            merged,
            vec![fixture.onto],
        )
        .expect("the pack is built despite an advertised ref the mirror lacks")
        .expect("a rebase writes new commits, so there is a pack");

        // A stand-in for the knot: it holds exactly what the target mirror holds, which is what its
        // advertisement said. Anything the merged tip needs beyond that has to be in the pack.
        let knot = fixture.root.path().join("knot");
        git(
            fixture.root.path(),
            &[
                "clone",
                "-q",
                "--bare",
                fixture
                    .layout
                    .repo_path(&Did::raw(TARGET_DID.into()))
                    .to_str()
                    .unwrap(),
                knot.to_str().unwrap(),
            ],
        );
        git_stdin(&knot, &["unpack-objects", "-q"], &pack);
        git(&knot, &["update-ref", "refs/heads/main", &merged.to_string()]);
        // Walks every object the branch reaches and fails on one that is not there.
        git(&knot, &["fsck", "--connectivity-only", "--no-dangling"]);
        assert_eq!(
            git(&knot, &["rev-parse", "main^{tree}"]),
            fixture.expected_tree.to_string(),
            "the knot ends up with the tree `git rebase` produces"
        );
        drop(fixture.root);
    }

    #[test]
    fn a_tip_the_knot_already_has_needs_no_pack() {
        // What a fast-forward within one repository will look like: the update names a commit the
        // knot advertised, so the walk comes up empty and there is nothing to send.
        let fixture = two_mirrors("line1\nline2\nTARGET\n", "SOURCE\nline2\nline3\n");
        let repo = scratch(&fixture);
        let pack = build_pack(
            &repo,
            &advertisement(fixture.onto),
            fixture.onto,
            vec![fixture.onto],
        )
        .expect("the walk runs");
        assert!(pack.is_none(), "no objects, so no pack");
        drop(fixture.root);
    }

    #[test]
    fn a_knot_endpoint_becomes_a_base_url_and_only_a_public_https_one() {
        let deployed = KnotPolicy {
            allow_private: false,
            require_https: true,
        };
        let base = |endpoint| safe_knot_host(endpoint, deployed).map(|host| host.url().to_string());
        assert_eq!(
            base("https://knot.example/repo/abc").ok().as_deref(),
            Some("https://knot.example/"),
            "the tagged repo path is not part of the knot's base"
        );
        assert_eq!(base("http://knot.example"), Err("is not https"));
        assert_eq!(base("https://127.0.0.1/repo/abc"), Err("is a private address"));
        assert_eq!(base("https://localhost/repo/abc"), Err("is a private address"));
        assert_eq!(base("not a url"), Err("is not a usable base URL"));

        // The local-development hatch: the same endpoints, minus both guards.
        let dev = KnotPolicy {
            allow_private: true,
            require_https: false,
        };
        let base = |endpoint| safe_knot_host(endpoint, dev).map(|host| host.url().to_string());
        assert_eq!(
            base("http://127.0.0.1:5555/repo/abc").ok().as_deref(),
            Some("http://127.0.0.1:5555/")
        );
        assert_eq!(
            base("http://localhost:5555").ok().as_deref(),
            Some("http://localhost:5555/")
        );
        // Not a hatch for nonsense: parsing still has to succeed.
        assert_eq!(base("not a url"), Err("is not a usable base URL"));
    }

    /// The audience a push token has to name to be forwarded to this knot. The handler compares
    /// `claims.aud.audience()` against exactly this string, so a token minted for one knot cannot
    /// be spent at another.
    #[test]
    fn a_knot_is_addressed_by_the_did_web_of_its_authority() {
        let dev = KnotPolicy {
            allow_private: true,
            require_https: false,
        };
        let did = |endpoint| knot_service_did(&safe_knot_host(endpoint, dev).unwrap());

        assert_eq!(did("https://knot.example/repo/abc"), "did:web:knot.example");
        // The port separator is percent-encoded, or it would read as a `did:web` path segment.
        assert_eq!(did("http://localhost:5555"), "did:web:localhost%3A5555");
        // A default port is not part of the authority the appview mints from either.
        assert_eq!(did("https://knot.example:443"), "did:web:knot.example");
    }

    #[test]
    fn a_conflicting_rebase_names_the_path_and_writes_no_commit() {
        // Both sides rewrite the same line.
        let fixture = two_mirrors("line1\nTARGET\nline3\n", "line1\nSOURCE\nline3\n");
        let repo = scratch(&fixture);
        let err = repo
            .rebase(fixture.source, fixture.onto, committer())
            .expect_err("a conflict");
        assert!(
            matches!(err, MergeError::Conflicts(ref paths) if *paths == ["a.txt"]),
            "{err:?}"
        );
        drop(fixture.root);
    }
}
