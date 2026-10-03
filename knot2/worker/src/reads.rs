// the sh.tangled.repo read endpoints, step for step with knot-xrpc's reads.rs:
// same checks in the same order, same knot-wire assembly, objects from artifacts

use knot_gitcore::{BinaryBudget, CommitRange, EntryKind, LogLimit, LogSkip, PatchRange};
use knot_types::{Oid, RepoPath};
use knot_wire::WireError;
use knot_wire::reads::{
    self as wire_reads, ArchiveParams, BlameParams, BlobParams, BranchParams, BranchesParams,
    CompareParams, DefaultBranchParams, DescribeRepoOut, DescribeRepoParams, DiffParams,
    LanguagesParams, ListRefsOut, ListRefsParams, ListReposOut, ListReposParams, LogParams,
    MAX_COMPARE_COMMITS, ReadmeOut, TagParams, TagsParams, TreeParams,
};
use knot_wire::query::{Revspec, parse_query};
use serde::Serialize;

use crate::clock::Deadline;
use crate::error::KnotError;
use crate::knot::{Knot, KnotRepo};
use crate::respond::{Reply, json_reply, raw_reply};

pub struct Limits {
    pub response: usize,
    pub tree_last_commit_ms: u64,
    pub blob_last_commit_ms: u64,
    pub languages_ms: u64,
}

impl Limits {
    fn binary_patch(&self) -> BinaryBudget {
        BinaryBudget::new(self.response as u64 / 4 / 3)
    }
}

fn json(value: impl Serialize, limit: usize) -> Result<Reply, KnotError> {
    wire_reads::json(value, limit)
        .map(json_reply)
        .map_err(KnotError::from)
}

fn ref_not_found() -> KnotError {
    wire_reads::ref_not_found().into()
}

async fn commit_for(repo: &KnotRepo, refspec: &Revspec) -> Result<Oid, KnotError> {
    let refspec = refspec.as_str();
    if wire_reads::names_reserved(refspec) {
        return Err(ref_not_found());
    }
    let oid = match refspec.is_empty() {
        true => repo.head().map(|(_, target)| target),
        false => repo.resolve_revision(refspec).await?,
    }
    .ok_or_else(ref_not_found)?;
    let commit = repo.peel_to_commit(oid).await.map_err(|_| ref_not_found())?;
    if repo.hidden_ref_commit(refspec).await == Some(commit) {
        return Ok(commit);
    }
    match repo.reachable_from_public(commit).await {
        Ok(true) => Ok(commit),
        Ok(false) => Err(ref_not_found()),
        Err(error) => Err(error),
    }
}

async fn readme_of(
    repo: &KnotRepo,
    commit: Oid,
    dir: Option<&RepoPath>,
    entries: &[knot_gitcore::SizedEntry],
    response_limit: usize,
) -> ReadmeOut {
    for entry in entries.iter().filter(|entry| wire_reads::is_readme(entry)) {
        let path = match dir {
            None => RepoPath::new(entry.name.as_str()).ok(),
            Some(dir) => RepoPath::new(format!("{dir}/{}", entry.name)).ok(),
        };
        let Some(path) = path else { continue };
        let Some(target) = repo.entry_at(commit, &path).await.ok().flatten() else {
            continue;
        };
        let Ok(size) = repo.blob_size(target.oid).await else {
            continue;
        };
        if size > wire_reads::readme_serving_limit(response_limit) {
            continue;
        }
        let Ok(contents) = repo.read_blob(target.oid).await else {
            continue;
        };
        if let Ok(contents) = String::from_utf8(contents) {
            return ReadmeOut {
                filename: entry.name.clone(),
                contents,
            };
        }
    }
    ReadmeOut::empty()
}

pub async fn tree(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: TreeParams = parse_query(query)?;
    let repo = knot.open(&params.repo).await?;
    let commit = commit_for(&repo, &params.refspec).await?;
    let dir = params.path.dir().ok_or_else(wire_reads::path_not_found)?;
    let entries = repo
        .tree_entries_at(commit, dir)
        .await?
        .ok_or_else(wire_reads::path_not_found)?;
    let names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    let attributed = repo
        .last_commits(commit, dir, &names, Deadline::after_millis(limits.tree_last_commit_ms))
        .await
        .unwrap_or_default();
    let newest_commit = match wire_reads::newest(&attributed) {
        Some(last) => repo.find_commit(last.id).await.ok(),
        None => None,
    };
    let readme = readme_of(&repo, commit, dir, &entries, limits.response).await;
    json(
        wire_reads::tree_out(
            &params.refspec,
            &params.path,
            &entries,
            &attributed,
            newest_commit.as_ref(),
            readme,
        ),
        limits.response,
    )
}

pub async fn log(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: LogParams = parse_query(query)?;
    let repo = knot.open(&params.repo).await?;
    let start = commit_for(&repo, &params.refspec).await?;
    let (commits, total) = repo
        .log_window(
            start,
            LogSkip::new(params.cursor.get()),
            LogLimit::new(params.limit.get()),
        )
        .await?;
    json(wire_reads::log_out(&params, &commits, total), limits.response)
}

pub async fn branches(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: BranchesParams = parse_query(query)?;
    let repo = knot.open(&params.repo).await?;
    let branches = repo.branch_list().await?;
    let default = repo.default_branch();
    json(
        wire_reads::branches_out(
            &params,
            branches,
            default.as_ref().map(|name| name.as_str()),
            repo.object_format().null_oid(),
        ),
        limits.response,
    )
}

pub async fn branch(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: BranchParams = parse_query(query)?;
    let repo_arg = &params.repo;
    let Some(name) = params.name.get().cloned() else {
        knot.resolve(repo_arg).await?;
        return Err(wire_reads::missing_name().into());
    };
    let repo = knot.open(repo_arg).await?;
    let target = repo
        .find_ref(&name.head_ref())
        .ok_or_else(wire_reads::branch_not_found)?;
    let commit = repo
        .find_commit(target)
        .await
        .map_err(|_| wire_reads::branch_not_found())?;
    let default = repo.default_branch();
    json(
        wire_reads::branch_out(&name, target, &commit, default.as_ref().map(|name| name.as_str())),
        limits.response,
    )
}

pub async fn tags(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: TagsParams = parse_query(query)?;
    let repo = knot.open(&params.repo).await?;
    let tags = repo.tag_list().await?;
    json(wire_reads::tags_out(&params, tags), limits.response)
}

pub async fn tag(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: TagParams = parse_query(query)?;
    let Some(name) = params.tag.get().cloned() else {
        knot.resolve(&params.repo).await?;
        return Err(wire_reads::missing_tag().into());
    };
    let repo = knot.open(&params.repo).await?;
    let tags = repo.tag_list().await?;
    json(wire_reads::tag_out(&name, tags)?, limits.response)
}

pub async fn blob(
    knot: &Knot,
    query: &str,
    if_none_match: &[String],
    limits: &Limits,
) -> Result<Reply, KnotError> {
    let params: BlobParams = parse_query(query)?;
    knot.resolve(&params.repo).await?;
    if params.path.as_str().is_empty() {
        return Err(wire_reads::missing_path().into());
    }
    let repo = knot.open(&params.repo).await?;
    let path = params.path.as_str().to_string();
    let raw = params.raw.requested();
    let commit = commit_for(&repo, &params.refspec).await?;
    let submodules = repo.submodules(commit).await.unwrap_or_default();
    if let Some(submodule) = wire_reads::submodule_at(&submodules, &path) {
        return json(wire_reads::submodule_out(&params, submodule), limits.response);
    }
    let file_path = params.path.file().ok_or_else(wire_reads::file_not_found)?;
    let entry = repo
        .entry_at(commit, file_path)
        .await?
        .filter(|entry| {
            matches!(
                entry.kind,
                EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link
            )
        })
        .ok_or_else(wire_reads::file_not_found)?;
    if repo
        .blob_size(entry.oid)
        .await
        .map_err(|_| wire_reads::file_not_found())?
        > wire_reads::blob_serving_limit(raw, limits.response)
    {
        return Err(wire_reads::blob_too_large().into());
    }
    let contents = repo
        .read_blob(entry.oid)
        .await
        .map_err(|_| wire_reads::file_not_found())?;
    let mime = wire_reads::blob_mime(&path, &contents);

    if raw {
        return wire_reads::serve_raw(if_none_match.iter().map(String::as_str), mime, contents)
            .map(raw_reply)
            .map_err(KnotError::from);
    }

    let dir = file_path.parent();
    let name = file_path.file_name().to_string();
    let attributed = repo
        .last_commits(
            commit,
            dir.as_ref(),
            std::slice::from_ref(&name),
            Deadline::after_millis(limits.blob_last_commit_ms),
        )
        .await
        .ok()
        .and_then(|attributed| attributed.get(&name).cloned());
    let last_commit = match attributed {
        Some(last) => {
            let author = repo.find_commit(last.id).await.ok();
            Some(wire_reads::LastCommitOut::of(&last, author.as_ref()))
        }
        None => None,
    };
    json(
        wire_reads::blob_out(&params, mime, &contents, last_commit),
        limits.response,
    )
}

pub async fn blame(knot: &Knot, query: &str, _limits: &Limits) -> Result<Reply, KnotError> {
    let params: BlameParams = parse_query(query)?;
    knot.resolve(&params.repo).await?;
    if params.path.as_str().is_empty() {
        return Err(wire_reads::missing_path().into());
    }
    // gix-blame needs a blocking object database walk with a wall-clock budget;
    // not served from artifacts yet
    Err(WireError::named(
        http::StatusCode::NOT_IMPLEMENTED,
        "MethodNotImplemented",
        "blame isn't available on this knot yet",
    )
    .into())
}

pub async fn diff(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: DiffParams = parse_query(query)?;
    let repo = knot.open(&params.repo).await?;
    let target = commit_for(&repo, &params.refspec).await?;
    let commit = repo.find_commit(target).await?;
    let patches = repo
        .commit_patches(
            PatchRange {
                base: commit.parents.first().copied(),
                head: target,
            },
            &mut BinaryBudget::Omit,
        )
        .await?;
    json(wire_reads::diff_out(&params, &commit, &patches), limits.response)
}

pub async fn compare(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: CompareParams = parse_query(query)?;
    knot.resolve(&params.repo).await?;
    let (rev1, rev2) = params.revs()?;
    let repo = knot.open(&params.repo).await?;
    let mut series_binary = limits.binary_patch();
    let mut combined_binary = limits.binary_patch();
    let resolve = async |rev: &str| -> Result<Oid, KnotError> {
        let revision_not_found = || KnotError::from(wire_reads::revision_not_found(rev));
        if wire_reads::names_reserved(rev) {
            return Err(revision_not_found());
        }
        let resolved = repo.resolve_revision(rev).await?;
        let commit = match resolved {
            Some(oid) => repo.peel_to_commit(oid).await.ok(),
            None => None,
        }
        .ok_or_else(revision_not_found)?;
        if repo.hidden_ref_commit(rev).await == Some(commit) {
            return Ok(commit);
        }
        match repo.reachable_from_public(commit).await {
            Ok(true) => Ok(commit),
            Ok(false) => Err(revision_not_found()),
            Err(error) => Err(error),
        }
    };
    let base = resolve(&rev1).await?;
    let head = resolve(&rev2).await?;
    let compare_error = |error: KnotError| KnotError::from(wire_reads::compare_error(error));
    let between = repo
        .commits_between(
            CommitRange { base, head },
            LogLimit::new(MAX_COMPARE_COMMITS + 1),
        )
        .await
        .map_err(compare_error)?;
    if between.len() > MAX_COMPARE_COMMITS {
        return Err(wire_reads::compare_too_long().into());
    }
    let mut found = Vec::with_capacity(between.len());
    for oid in between {
        found.push(repo.find_commit(oid).await.map_err(compare_error)?);
    }
    let commits = wire_reads::compare_series(found);
    let mut entries = Vec::with_capacity(commits.len());
    for commit in &commits {
        let patches = repo
            .commit_patches(
                PatchRange {
                    base: commit.parents.first().copied(),
                    head: commit.id,
                },
                &mut series_binary,
            )
            .await
            .map_err(compare_error)?;
        entries.push(wire_reads::series_entry(commit, &patches));
    }
    let merge_base = repo.merge_base(base, head).await.ok().flatten();
    let combined = match (commits.len() >= 2, merge_base) {
        (true, Some(merge_base)) => repo
            .commit_patches(
                PatchRange {
                    base: Some(merge_base),
                    head,
                },
                &mut combined_binary,
            )
            .await
            .ok(),
        _ => None,
    };
    json(
        wire_reads::compare_out(
            base,
            head,
            merge_base,
            entries,
            combined,
            series_binary.omitted() || combined_binary.omitted(),
        ),
        limits.response,
    )
}

pub async fn languages(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: LanguagesParams = parse_query(query)?;
    let repo = knot.open(&params.repo).await?;
    let commit = commit_for(&repo, &params.refspec).await?;
    let sizes = repo
        .languages(commit, Deadline::after_millis(limits.languages_ms))
        .await?;
    json(wire_reads::languages_out(&params, &sizes), limits.response)
}

pub async fn get_default_branch(
    knot: &Knot,
    query: &str,
    limits: &Limits,
) -> Result<Reply, KnotError> {
    let params: DefaultBranchParams = parse_query(query)?;
    let repo = knot.open(&params.repo).await?;
    let default = repo.default_branch();
    json(
        wire_reads::default_branch_out(default.as_ref().map(|name| name.as_str()))?,
        limits.response,
    )
}

pub async fn describe_repo(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: DescribeRepoParams = parse_query(query)?;
    let hosted = knot
        .registry_entry(&params.repo_did)
        .await?
        .ok_or_else(wire_reads::repo_not_found)?;
    json(
        DescribeRepoOut {
            repo_did: params.repo_did,
            owner_did: hosted.owner,
            rkey: hosted.rkey,
            content: None,
            reason: None,
        },
        limits.response,
    )
}

pub async fn list_refs(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: ListRefsParams = parse_query(query)?;
    let repo = knot.open(&params.repo).await?;
    let head = repo.head();
    let out: ListRefsOut = wire_reads::list_refs_out(
        &params,
        repo.references(),
        head.as_ref().map(|(name, target)| (name.as_str(), *target)),
    );
    json(out, limits.response)
}

pub async fn list_repos(knot: &Knot, query: &str, limits: &Limits) -> Result<Reply, KnotError> {
    let params: ListReposParams = parse_query(query)?;
    let hosted = knot.hosted_repos().await?;
    let (page, cursor) = wire_reads::list_repos_page(&params, hosted);
    let mut repos = Vec::with_capacity(page.len());
    for did in page {
        let head = knot
            .ref_snapshot(&did)
            .await
            .ok()
            .and_then(|snapshot| {
                let name = snapshot
                    .head_symref
                    .filter(|name| knot_gitcore::RefClass::of(name).is_public())?;
                Some((name, snapshot.head_target?))
            });
        repos.push(wire_reads::repo_wire(
            did,
            head.as_ref().map(|(name, target)| (name.as_str(), *target)),
        ));
    }
    json(ListReposOut { repos, cursor }, limits.response)
}

pub async fn archive(
    knot: &Knot,
    query: &str,
    _request: &worker::Request,
    _limits: &Limits,
) -> Result<Reply, KnotError> {
    let params: ArchiveParams = parse_query(query)?;
    knot.resolve(&params.repo).await?;
    // gix-archive streams entries from a worker thread; wasm has none, so this
    // waits on writing the tar/zip directly in the worker
    Err(WireError::named(
        http::StatusCode::NOT_IMPLEMENTED,
        "MethodNotImplemented",
        "archives aren't available on this knot yet",
    )
    .into())
}

