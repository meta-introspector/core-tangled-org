use std::collections::{BTreeMap, HashMap};

use http::StatusCode;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use knot_gitcore::{
    ArchiveFormat, ArchivePrefix, BranchInfo, Commit, FilePatch, LastCommit, SizedEntry,
    Submodule, TagInfo, screens_reserved,
};
use knot_types::{AuthorName, Email, Oid, OwnerDid, RepoDid, RepoRkey};

use crate::error::WireError;
use crate::patchtext::{render_format_patch, render_patches};
use crate::query::{
    BranchArg, Limit, Offset, Order, RawFlag, RepoArg, Revspec, TagArg, Total, TreePath,
    next_cursor,
};
use crate::sniff;
use crate::wire::{
    BranchWire, CommitWire, FileWire, FormatPatchWire, NiceDiffWire, PatchIdentityWire, TagWire,
    ZERO_TIME, fold_subject, message_body, nice_diff, normalize_message_section, rfc2822, rfc3339,
};

pub const DEFAULT_PAGE: usize = 50;
pub const MAX_PAGE: usize = 100;
pub const LIST_REFS_DEFAULT: usize = 100;
pub const LIST_REFS_MAX: usize = 1000;
pub const LIST_REPOS_DEFAULT: usize = 50;
pub const LIST_REPOS_MAX: usize = 1000;
pub const MAX_BLOB_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_COMPARE_COMMITS: usize = 500;
pub const RAW_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

pub fn repo_not_found() -> WireError {
    WireError::named(
        StatusCode::NOT_FOUND,
        "RepoNotFound",
        "repository not found on this knot",
    )
}

pub fn ref_not_found() -> WireError {
    WireError::named(
        StatusCode::NOT_FOUND,
        "RefNotFound",
        "git reference not found",
    )
}

pub fn blob_too_large() -> WireError {
    WireError::named(
        StatusCode::PAYLOAD_TOO_LARGE,
        "BlobTooLarge",
        "file is too large to serve",
    )
}

pub fn warming() -> WireError {
    WireError::warming("registry projection is still warming")
}

pub fn path_not_found() -> WireError {
    WireError::named(
        StatusCode::NOT_FOUND,
        "PathNotFound",
        "path not found in repository tree",
    )
}

pub fn file_not_found() -> WireError {
    WireError::named(
        StatusCode::NOT_FOUND,
        "FileNotFound",
        "file not found at specified path",
    )
}

pub fn branch_not_found() -> WireError {
    WireError::named(StatusCode::NOT_FOUND, "BranchNotFound", "branch not found")
}

pub fn tag_not_found() -> WireError {
    WireError::named(StatusCode::BAD_REQUEST, "TagNotFound", "tag not found")
}

pub fn revision_not_found(rev: &str) -> WireError {
    WireError::named(
        StatusCode::BAD_REQUEST,
        "RevisionNotFound",
        format!("error resolving revision {rev}"),
    )
}

pub fn compare_error(error: impl std::fmt::Display) -> WireError {
    WireError::named(
        StatusCode::BAD_REQUEST,
        "CompareError",
        format!("error comparing revisions: {error}"),
    )
}

pub fn compare_too_long() -> WireError {
    WireError::named(
        StatusCode::BAD_REQUEST,
        "CompareError",
        format!("comparison spans more than maximum of {MAX_COMPARE_COMMITS} commits"),
    )
}

pub fn default_branch_missing() -> WireError {
    WireError::named(
        StatusCode::INTERNAL_SERVER_ERROR,
        "InvalidRequest",
        "failed to get default branch",
    )
}

pub fn raw_forbidden() -> WireError {
    WireError::named(
        StatusCode::FORBIDDEN,
        "InvalidRequest",
        "only image, video, and text files can be accessed directly",
    )
}

pub fn archive_error(error: impl std::fmt::Display) -> WireError {
    WireError::named(
        StatusCode::BAD_REQUEST,
        "ArchiveError",
        format!("failed to create archive: {error}"),
    )
}

pub fn blob_serving_limit(raw: bool, response_limit: usize) -> u64 {
    match raw {
        true => MAX_BLOB_BYTES,
        false => MAX_BLOB_BYTES.min(response_limit as u64 / 4 * 3),
    }
}

pub fn readme_serving_limit(response_limit: usize) -> u64 {
    response_limit as u64 / 8
}

pub fn names_reserved(refspec: &str) -> bool {
    screens_reserved(refspec) || screens_reserved(&format!("refs/{refspec}"))
}

struct LimitWriter {
    buf: Vec<u8>,
    limit: usize,
}

impl std::io::Write for LimitWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len() + data.len() > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "response exceeds configured maximum size",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// body of a 200 application/json response
pub fn json(value: impl Serialize, limit: usize) -> Result<Vec<u8>, WireError> {
    let mut writer = LimitWriter {
        buf: Vec::new(),
        limit,
    };
    match serde_json::to_writer(&mut writer, &value) {
        Ok(()) => Ok(writer.buf),
        Err(error) if error.is_io() => Err(WireError::request_too_large(
            "response exceeds configured maximum size",
        )),
        Err(error) => Err(WireError::internal(format!(
            "failed to serialize response: {error}"
        ))),
    }
}

#[derive(Deserialize)]
pub struct TreeParams {
    pub repo: RepoArg,
    #[serde(rename = "ref", default)]
    pub refspec: Revspec,
    #[serde(default)]
    pub path: TreePath,
}

#[derive(Serialize)]
pub struct SignatureOut {
    pub name: AuthorName,
    pub email: Email,
    pub when: String,
}

#[derive(Serialize)]
pub struct LastCommitOut {
    pub hash: Oid,
    pub message: String,
    pub when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<SignatureOut>,
}

impl LastCommitOut {
    pub fn of(last: &LastCommit, author: Option<&Commit>) -> Self {
        Self {
            hash: last.id,
            message: last.subject.clone(),
            when: rfc3339(last.time.get(), 0),
            author: author.map(|commit| SignatureOut {
                name: commit.author.name.clone(),
                email: commit.author.email.clone(),
                when: String::new(),
            }),
        }
    }
}

#[derive(Serialize)]
pub struct TreeEntryOut {
    pub name: String,
    pub mode: String,
    pub size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_commit: Option<LastCommitOut>,
}

#[derive(Serialize)]
pub struct ReadmeOut {
    pub filename: String,
    pub contents: String,
}

impl ReadmeOut {
    pub fn empty() -> Self {
        Self {
            filename: String::new(),
            contents: String::new(),
        }
    }
}

#[derive(Serialize)]
pub struct TreeOut {
    #[serde(rename = "ref")]
    pub refspec: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dotdot: Option<String>,
    pub files: Vec<TreeEntryOut>,
    #[serde(rename = "lastCommit", skip_serializing_if = "Option::is_none")]
    pub last_commit: Option<LastCommitOut>,
    pub readme: ReadmeOut,
}

pub fn is_readme(entry: &SizedEntry) -> bool {
    let lower = entry.name.to_ascii_lowercase();
    entry.kind.is_file()
        && (lower == "readme"
            || lower
                .strip_prefix("readme.")
                .is_some_and(|extension| !extension.is_empty() && !extension.contains('.')))
}

pub fn newest(attributed: &HashMap<String, LastCommit>) -> Option<&LastCommit> {
    attributed.values().max_by_key(|last| (last.time, last.id))
}

pub fn tree_out(
    refspec: &Revspec,
    path: &TreePath,
    entries: &[SizedEntry],
    attributed: &HashMap<String, LastCommit>,
    newest_commit: Option<&Commit>,
    readme: ReadmeOut,
) -> TreeOut {
    let path = path.as_str();
    let files: Vec<TreeEntryOut> = entries
        .iter()
        .map(|entry| TreeEntryOut {
            name: entry.name.clone(),
            mode: entry.kind.mode_octal().to_string(),
            size: entry.size as i64,
            last_commit: attributed
                .get(&entry.name)
                .map(|last| LastCommitOut::of(last, None)),
        })
        .collect();
    let last_commit = newest(attributed).map(|last| LastCommitOut::of(last, newest_commit));
    let parent = (!path.is_empty()).then(|| path.to_string());
    let dotdot = (!path.is_empty())
        .then(|| path.rsplit_once('/').map(|(parent, _)| parent.to_string()))
        .flatten();
    TreeOut {
        refspec: refspec.as_str().to_string(),
        parent,
        dotdot,
        files,
        last_commit,
        readme,
    }
}

#[derive(Deserialize)]
pub struct LogParams {
    pub repo: RepoArg,
    #[serde(rename = "ref", default)]
    pub refspec: Revspec,
    #[serde(default)]
    pub path: TreePath,
    #[serde(default)]
    pub limit: Limit<DEFAULT_PAGE, MAX_PAGE>,
    #[serde(default)]
    pub cursor: Offset,
}

#[derive(Serialize)]
pub struct LogOut {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<CommitWire>,
    #[serde(rename = "ref", skip_serializing_if = "String::is_empty")]
    pub refspec: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub log: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub total: usize,
    pub page: usize,
    pub per_page: usize,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

pub fn log_out(params: &LogParams, commits: &[Commit], total: usize) -> LogOut {
    let offset = params.cursor.get();
    let limit = params.limit.get();
    LogOut {
        commits: commits.iter().map(CommitWire::of).collect(),
        refspec: params.refspec.as_str().to_string(),
        description: params.path.as_str().to_string(),
        log: true,
        total,
        page: (offset / limit) + 1,
        per_page: limit,
    }
}

#[derive(Deserialize)]
pub struct BranchesParams {
    pub repo: RepoArg,
    #[serde(default)]
    pub limit: Limit<DEFAULT_PAGE, MAX_PAGE>,
    #[serde(default)]
    pub cursor: Offset,
}

#[derive(Serialize)]
pub struct BranchesOut {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<BranchWire>,
}

pub fn short_default(default: Option<&str>) -> Option<String> {
    default.map(|name| name.trim_start_matches("refs/heads/").to_string())
}

pub fn branches_out(
    params: &BranchesParams,
    mut branches: Vec<BranchInfo>,
    default_ref: Option<&str>,
    absent: Oid,
) -> BranchesOut {
    branches.sort_by(|a, b| {
        b.tip
            .created_at()
            .cmp(&a.tip.created_at())
            .then_with(|| a.name.cmp(&b.name))
    });
    let default = short_default(default_ref);
    let window: Vec<BranchWire> = branches
        .iter()
        .skip(params.cursor.get())
        .take(params.limit.get())
        .map(|branch| {
            BranchWire::of(
                branch,
                default.as_deref() == Some(branch.name.as_str()),
                absent,
            )
        })
        .rev()
        .collect();
    BranchesOut { branches: window }
}

#[derive(Deserialize)]
pub struct BranchParams {
    pub repo: RepoArg,
    #[serde(default)]
    pub name: BranchArg,
}

#[derive(Serialize)]
pub struct BranchOut {
    pub name: String,
    pub hash: String,
    #[serde(rename = "shortHash")]
    pub short_hash: String,
    pub when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub author: SignatureOut,
    #[serde(rename = "isDefault")]
    pub is_default: bool,
}

pub fn missing_name() -> WireError {
    WireError::invalid_request("missing name parameter")
}

pub fn branch_out(
    name: &knot_types::BranchName,
    target: Oid,
    commit: &Commit,
    default_ref: Option<&str>,
) -> BranchOut {
    let default = short_default(default_ref);
    let hash = target.to_hex();
    BranchOut {
        name: name.to_string(),
        short_hash: hash[..7].to_string(),
        hash,
        when: rfc3339(commit.author.time.get(), commit.author.offset_seconds),
        message: (!commit.message.is_empty()).then(|| commit.message.clone()),
        author: SignatureOut {
            name: commit.author.name.clone(),
            email: commit.author.email.clone(),
            when: rfc3339(commit.author.time.get(), commit.author.offset_seconds),
        },
        is_default: default.as_deref() == Some(name.as_str()),
    }
}

#[derive(Deserialize)]
pub struct TagsParams {
    pub repo: RepoArg,
    #[serde(default)]
    pub limit: Limit<DEFAULT_PAGE, MAX_PAGE>,
    #[serde(default)]
    pub cursor: Offset,
}

#[derive(Serialize)]
pub struct TagsOut {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagWire>,
}

pub fn tags_out(params: &TagsParams, mut tags: Vec<TagInfo>) -> TagsOut {
    tags.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.name.cmp(&b.name))
    });
    TagsOut {
        tags: tags
            .iter()
            .skip(params.cursor.get())
            .take(params.limit.get())
            .map(TagWire::of)
            .collect(),
    }
}

#[derive(Deserialize)]
pub struct TagParams {
    pub repo: RepoArg,
    #[serde(default)]
    pub tag: TagArg,
}

#[derive(Serialize)]
pub struct TagOut {
    pub tag: TagWire,
}

pub fn missing_tag() -> WireError {
    WireError::invalid_request("missing tag parameter")
}

pub fn tag_out(name: &knot_types::TagName, tags: Vec<TagInfo>) -> Result<TagOut, WireError> {
    let info = tags
        .into_iter()
        .find(|tag| &tag.name == name)
        .ok_or_else(tag_not_found)?;
    Ok(TagOut {
        tag: TagWire::of(&info),
    })
}

#[derive(Deserialize)]
pub struct BlobParams {
    pub repo: RepoArg,
    #[serde(rename = "ref", default)]
    pub refspec: Revspec,
    #[serde(default)]
    pub path: TreePath,
    #[serde(default)]
    pub raw: RawFlag,
}

#[derive(Serialize)]
pub struct SubmoduleOut {
    pub name: String,
    pub url: String,
    pub branch: String,
}

#[derive(Serialize)]
pub struct BlobOut {
    #[serde(rename = "ref")]
    pub refspec: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    #[serde(rename = "isBinary", skip_serializing_if = "Option::is_none")]
    pub is_binary: Option<bool>,
    #[serde(rename = "mimeType", skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<&'static str>,
    #[serde(rename = "lastCommit", skip_serializing_if = "Option::is_none")]
    pub last_commit: Option<LastCommitOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submodule: Option<SubmoduleOut>,
}

pub fn missing_path() -> WireError {
    WireError::invalid_request("missing path parameter")
}

pub fn submodule_at<'a>(submodules: &'a [Submodule], path: &str) -> Option<&'a Submodule> {
    submodules
        .iter()
        .find(|submodule| submodule.path.as_str() == path)
}

pub fn submodule_out(params: &BlobParams, submodule: &Submodule) -> BlobOut {
    BlobOut {
        refspec: params.refspec.as_str().to_string(),
        path: params.path.as_str().to_string(),
        content: None,
        encoding: None,
        size: None,
        is_binary: None,
        mime_type: None,
        last_commit: None,
        submodule: Some(SubmoduleOut {
            name: submodule.name.clone(),
            url: submodule.url.clone(),
            branch: submodule
                .branch
                .as_ref()
                .map(|branch| branch.to_string())
                .unwrap_or_default(),
        }),
    }
}

pub fn blob_mime(path: &str, contents: &[u8]) -> &'static str {
    sniff::override_by_extension(path, sniff::detect_content_type(contents))
}

pub fn blob_out(
    params: &BlobParams,
    mime: &'static str,
    contents: &[u8],
    last_commit: Option<LastCommitOut>,
) -> BlobOut {
    let is_binary = !sniff::is_textual_mime(mime);
    let (content, encoding) = match is_binary {
        true => (
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, contents),
            "base64",
        ),
        false => (String::from_utf8_lossy(contents).into_owned(), "utf-8"),
    };
    BlobOut {
        refspec: params.refspec.as_str().to_string(),
        path: params.path.as_str().to_string(),
        content: Some(content),
        encoding: Some(encoding),
        size: Some(contents.len() as i64),
        is_binary: Some(is_binary),
        mime_type: Some(mime),
        last_commit,
        submodule: None,
    }
}

// a framework-free response: knot-xrpc and the worker each turn this into their own type
pub struct RawResponse {
    pub status: StatusCode,
    pub headers: Vec<(http::HeaderName, String)>,
    pub body: Vec<u8>,
}

pub fn etag_matches<'a>(if_none_match: impl Iterator<Item = &'a str>, etag: &str) -> bool {
    if_none_match
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
        })
}

pub fn quoted_etag(digest: &[u8]) -> String {
    format!("\"{}\"", knot_types::lowercase_hex(digest))
}

pub fn serve_raw<'a>(
    if_none_match: impl Iterator<Item = &'a str>,
    mime: &'static str,
    contents: Vec<u8>,
) -> Result<RawResponse, WireError> {
    use http::header;
    if mime.starts_with("image/") || mime.starts_with("video/") {
        let etag = quoted_etag(&Sha256::digest(&contents));
        if etag_matches(if_none_match, &etag) {
            return Ok(RawResponse {
                status: StatusCode::NOT_MODIFIED,
                headers: Vec::new(),
                body: Vec::new(),
            });
        }
        return Ok(RawResponse {
            status: StatusCode::OK,
            headers: vec![
                (header::ETAG, etag),
                (header::CONTENT_TYPE, mime.to_string()),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                (header::CONTENT_SECURITY_POLICY, RAW_CSP.to_string()),
            ],
            body: contents,
        });
    }
    if sniff::is_textual_mime(mime) {
        return Ok(RawResponse {
            status: StatusCode::OK,
            headers: vec![
                (header::CACHE_CONTROL, "public, no-cache".to_string()),
                (
                    header::CONTENT_TYPE,
                    "text/plain; charset=utf-8".to_string(),
                ),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                (header::CONTENT_SECURITY_POLICY, RAW_CSP.to_string()),
            ],
            body: contents,
        });
    }
    Err(raw_forbidden())
}

#[derive(Deserialize)]
pub struct DiffParams {
    pub repo: RepoArg,
    #[serde(rename = "ref", default)]
    pub refspec: Revspec,
}

#[derive(Serialize)]
pub struct DiffOut {
    #[serde(rename = "ref", skip_serializing_if = "String::is_empty")]
    pub refspec: String,
    pub diff: NiceDiffWire,
}

pub fn diff_out(params: &DiffParams, commit: &Commit, patches: &[FilePatch]) -> DiffOut {
    DiffOut {
        refspec: params.refspec.as_str().to_string(),
        diff: nice_diff(commit, patches),
    }
}

#[derive(Deserialize)]
pub struct CompareParams {
    pub repo: RepoArg,
    #[serde(default)]
    pub rev1: Revspec,
    #[serde(default)]
    pub rev2: Revspec,
}

impl CompareParams {
    pub fn revs(&self) -> Result<(String, String), WireError> {
        let rev1 = self.rev1.as_str().to_string();
        if rev1.is_empty() {
            return Err(WireError::invalid_request("missing rev1 parameter"));
        }
        let rev2 = self.rev2.as_str().to_string();
        if rev2.is_empty() {
            return Err(WireError::invalid_request("missing rev2 parameter"));
        }
        Ok((rev1, rev2))
    }
}

#[derive(Serialize)]
pub struct CompareOut {
    pub rev1: String,
    pub rev2: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_base: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub format_patch: Vec<FormatPatchWire>,
    #[serde(rename = "patch", skip_serializing_if = "String::is_empty")]
    pub patch_raw: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub combined_patch: Option<Vec<FileWire>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub combined_patch_raw: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary_omitted: Option<bool>,
}

pub fn format_patch_entry(commit: &Commit, patches: &[FilePatch], raw: &str) -> FormatPatchWire {
    let title = fold_subject(&commit.message);
    let mut raw_headers: BTreeMap<String, Vec<String>> = BTreeMap::from([
        (
            "From".to_string(),
            vec![format!("{} <{}>", commit.author.name, commit.author.email)],
        ),
        (
            "Date".to_string(),
            vec![rfc2822(
                commit.author.time.get(),
                commit.author.offset_seconds,
            )],
        ),
        ("Subject".to_string(), vec![format!("[PATCH] {title}")]),
    ]);
    if let Some(change_id) = commit.change_id() {
        raw_headers.insert("Change-Id".to_string(), vec![change_id.to_string()]);
    }
    let files: Vec<FileWire> = patches.iter().map(FileWire::of).collect();
    FormatPatchWire {
        files: (!files.is_empty()).then_some(files),
        sha: commit.id,
        author: Some(PatchIdentityWire {
            name: commit.author.name.clone(),
            email: commit.author.email.clone(),
        }),
        author_date: rfc3339(commit.author.time.get(), commit.author.offset_seconds),
        committer: None,
        committer_date: ZERO_TIME.to_string(),
        title,
        body: normalize_message_section(message_body(&commit.message).lines()),
        subject_prefix: "[PATCH] ".to_string(),
        body_appendix: normalize_message_section(appendix_lines(raw)),
        raw_headers: Some(raw_headers),
        raw: raw.trim().to_string(),
    }
}

fn appendix_lines(raw: &str) -> impl Iterator<Item = &str> {
    raw.split_once("\n---\n")
        .map(|(_, rest)| rest)
        .unwrap_or_default()
        .split("\ndiff --git ")
        .next()
        .unwrap_or_default()
        .lines()
}

// the commits a compare renders: oldest first, merges dropped
pub fn compare_series(between: Vec<Commit>) -> Vec<Commit> {
    between
        .into_iter()
        .rev()
        .filter(|commit| commit.parents.len() <= 1)
        .collect()
}

pub fn series_entry(commit: &Commit, patches: &[FilePatch]) -> (FormatPatchWire, String) {
    let raw = render_format_patch(commit, patches);
    (format_patch_entry(commit, patches, &raw), raw)
}

pub fn compare_out(
    base: Oid,
    head: Oid,
    merge_base: Option<Oid>,
    entries: Vec<(FormatPatchWire, String)>,
    combined: Option<Vec<FilePatch>>,
    binary_omitted: bool,
) -> CompareOut {
    let patch_raw: String = entries
        .iter()
        .flat_map(|(_, raw)| [raw.as_str(), "\n"])
        .collect();
    let (combined_patch, combined_patch_raw) = match combined {
        Some(patches) => (
            Some(patches.iter().map(FileWire::of).collect::<Vec<_>>()),
            Some(render_patches(&patches)),
        ),
        None => (None, None),
    };
    CompareOut {
        rev1: base.to_hex(),
        rev2: head.to_hex(),
        merge_base: merge_base.map(|oid| oid.to_hex()),
        format_patch: entries.into_iter().map(|(entry, _)| entry).collect(),
        patch_raw,
        combined_patch,
        combined_patch_raw,
        binary_omitted: binary_omitted.then_some(true),
    }
}

#[derive(Clone, Copy)]
pub struct ArchiveFormatArg(pub ArchiveFormat);

impl Default for ArchiveFormatArg {
    fn default() -> Self {
        ArchiveFormatArg(ArchiveFormat::TarGz)
    }
}

impl ArchiveFormatArg {
    pub fn format(self) -> ArchiveFormat {
        self.0
    }

    pub fn name(self) -> &'static str {
        match self.0 {
            ArchiveFormat::Zip => "zip",
            _ => "tar.gz",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self.0 {
            ArchiveFormat::Zip => "application/zip",
            _ => "application/gzip",
        }
    }
}

impl<'de> Deserialize<'de> for ArchiveFormatArg {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "" | "tar.gz" => Ok(ArchiveFormatArg(ArchiveFormat::TarGz)),
            "zip" => Ok(ArchiveFormatArg(ArchiveFormat::Zip)),
            _ => Err(de::Error::custom(
                "only tar.gz and zip formats are supported",
            )),
        }
    }
}

#[derive(Default)]
pub struct ArchivePrefixArg(pub Option<ArchivePrefix>);

impl<'de> Deserialize<'de> for ArchivePrefixArg {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        let cleaned = raw
            .split('/')
            .filter(|component| !component.is_empty() && *component != ".")
            .collect::<Vec<_>>()
            .join("/");
        match cleaned.is_empty() {
            true => Ok(Self(None)),
            false => ArchivePrefix::new(cleaned)
                .ok()
                .filter(|prefix| {
                    !prefix.as_str().contains('\\') && !prefix.as_str().contains(char::is_control)
                })
                .map(|prefix| Self(Some(prefix)))
                .ok_or_else(|| {
                    de::Error::custom(format!(
                        "archive prefix must stay inside the archive root within {} bytes, and mustn't contain a backslash or a control character",
                        ArchivePrefix::MAX_BYTES
                    ))
                }),
        }
    }
}

#[derive(Deserialize)]
pub struct ArchiveParams {
    pub repo: RepoArg,
    #[serde(rename = "ref", default)]
    pub refspec: Revspec,
    #[serde(default)]
    pub format: ArchiveFormatArg,
    #[serde(default)]
    pub prefix: ArchivePrefixArg,
}

pub fn short_ref(refspec: &str) -> &str {
    ["refs/heads/", "refs/tags/", "refs/remotes/", "refs/"]
        .into_iter()
        .find_map(|prefix| refspec.strip_prefix(prefix))
        .unwrap_or(refspec)
}

fn sanitize_filename(name: &str) -> String {
    name.replace(
        |c: char| c.is_ascii_control() || matches!(c, '"' | '\\' | '/'),
        "-",
    )
}

pub fn rfc5987_encode(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'!'
            | b'#'
            | b'$'
            | b'&'
            | b'+'
            | b'-'
            | b'.'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~' => String::from(byte as char),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub fn content_disposition(filename: &str) -> String {
    let safe = sanitize_filename(filename);
    let ascii: String = safe
        .chars()
        .map(|c| match c.is_ascii() {
            true => c,
            false => '-',
        })
        .collect();
    match safe == ascii {
        true => format!("attachment; filename=\"{ascii}\""),
        false => format!(
            "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
            rfc5987_encode(&safe)
        ),
    }
}

pub fn archive_etag(did: &RepoDid, commit: Oid, format: ArchiveFormat, prefix: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(did.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(commit.to_hex().as_bytes());
    hasher.update(b"\0");
    hasher.update(ArchiveFormatArg(format).name().as_bytes());
    hasher.update(b"\0");
    hasher.update(prefix.as_bytes());
    quoted_etag(&hasher.finalize())
}

pub fn archive_link(
    service_url: &str,
    params: &ArchiveParams,
    prefix: &ArchivePrefix,
    resolved: Oid,
) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.append_pair("format", params.format.name());
    query.append_pair("prefix", prefix.as_str());
    query.append_pair("ref", &resolved.to_hex());
    query.append_pair("repo", &params.repo.to_param());
    format!(
        "<{service_url}/xrpc/sh.tangled.repo.archive?{}>; rel=\"immutable\"",
        query.finish()
    )
}

// the prefix an archive is rooted at when the caller doesn't pick one
pub fn archive_prefix(params: &ArchiveParams, registered_rkey: Option<&RepoRkey>) -> ArchivePrefix {
    match &params.prefix.0 {
        Some(prefix) => prefix.clone(),
        None => {
            let name = match registered_rkey {
                Some(rkey) => rkey.as_str(),
                None => params.repo.basename(),
            };
            ArchivePrefix::stem(name, short_ref(params.refspec.as_str()))
        }
    }
}

#[derive(Deserialize)]
pub struct LanguagesParams {
    pub repo: RepoArg,
    #[serde(rename = "ref", default)]
    pub refspec: Revspec,
}

#[derive(Serialize)]
pub struct LanguageOut {
    pub name: knot_types::LanguageName,
    pub size: knot_types::LanguageBytes,
    pub percentage: i64,
}

#[derive(Serialize)]
pub struct LanguagesOut {
    #[serde(rename = "ref")]
    pub refspec: String,
    pub languages: Option<Vec<LanguageOut>>,
    #[serde(rename = "totalSize", skip_serializing_if = "Option::is_none")]
    pub total_size: Option<u64>,
    #[serde(rename = "totalFiles", skip_serializing_if = "Option::is_none")]
    pub total_files: Option<i64>,
}

pub fn languages_out(
    params: &LanguagesParams,
    sizes: &HashMap<knot_types::LanguageName, knot_types::LanguageBytes>,
) -> LanguagesOut {
    let total: u64 = sizes.values().map(|size| size.get()).sum();
    let mut languages: Vec<LanguageOut> = sizes
        .iter()
        .filter(|(_, size)| size.get() > 0)
        .map(|(name, size)| LanguageOut {
            name: *name,
            size: *size,
            percentage: ((size.get() as f64) / (total as f64) * 100.0).round() as i64,
        })
        .collect();
    languages.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
    let count = languages.len() as i64;
    LanguagesOut {
        refspec: params.refspec.as_str().to_string(),
        languages: (!languages.is_empty()).then_some(languages),
        total_size: (total > 0).then_some(total),
        total_files: (total > 0).then_some(count),
    }
}

#[derive(Deserialize)]
pub struct DefaultBranchParams {
    pub repo: RepoArg,
}

#[derive(Serialize)]
pub struct DefaultBranchOut {
    pub name: String,
    pub hash: String,
    pub when: String,
}

pub fn default_branch_out(default_ref: Option<&str>) -> Result<DefaultBranchOut, WireError> {
    let name = short_default(default_ref).ok_or_else(default_branch_missing)?;
    Ok(DefaultBranchOut {
        name,
        hash: String::new(),
        when: rfc3339(0, 0),
    })
}

#[derive(Deserialize)]
pub struct DescribeRepoParams {
    #[serde(rename = "repoDid")]
    pub repo_did: RepoDid,
}

#[derive(Serialize)]
pub struct DescribeRepoOut {
    #[serde(rename = "repoDid")]
    pub repo_did: RepoDid,
    #[serde(rename = "ownerDid")]
    pub owner_did: OwnerDid,
    pub rkey: RepoRkey,
}

#[derive(Serialize)]
pub struct DefaultBranchWire {
    #[serde(rename = "ref")]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
}

#[derive(Deserialize)]
pub struct ListRefsParams {
    pub repo: RepoArg,
    #[serde(default)]
    pub limit: Limit<LIST_REFS_DEFAULT, LIST_REFS_MAX>,
    #[serde(default)]
    pub cursor: Offset,
}

#[derive(Serialize)]
pub struct RefWire {
    #[serde(rename = "ref")]
    pub name: String,
    pub sha: Oid,
}

#[derive(Serialize)]
pub struct ListRefsOut {
    pub refs: Vec<RefWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(rename = "defaultBranch", skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<DefaultBranchWire>,
}

// `refs` is every reference the repo holds, `head` its resolved HEAD
pub fn list_refs_out(
    params: &ListRefsParams,
    refs: &[(knot_types::RefName, Oid)],
    head: Option<(&str, Oid)>,
) -> ListRefsOut {
    let mut public: Vec<&(knot_types::RefName, Oid)> = refs
        .iter()
        .filter(|(name, _)| knot_gitcore::is_public_ref(name))
        .collect();
    public.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    let total = public.len();
    let window: Vec<RefWire> = public
        .iter()
        .skip(params.cursor.get())
        .take(params.limit.get())
        .map(|(name, target)| RefWire {
            name: name.as_str().to_string(),
            sha: *target,
        })
        .collect();
    ListRefsOut {
        refs: window,
        cursor: next_cursor(params.cursor, params.limit, Total::new(total)),
        default_branch: head.map(|(name, target)| DefaultBranchWire {
            name: name.to_string(),
            head: Some(target.to_hex()),
        }),
    }
}

#[derive(Deserialize)]
pub struct ListReposParams {
    #[serde(default)]
    pub limit: Limit<LIST_REPOS_DEFAULT, LIST_REPOS_MAX>,
    #[serde(default)]
    pub cursor: Offset,
    #[serde(default)]
    pub order: Order,
}

#[derive(Serialize)]
pub struct RepoWire {
    pub repo: RepoDid,
    pub status: &'static str,
    #[serde(rename = "defaultBranch", skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<DefaultBranchWire>,
}

#[derive(Serialize)]
pub struct ListReposOut {
    pub repos: Vec<RepoWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

// the page of hosted repos to describe, plus the cursor past it
pub fn list_repos_page(
    params: &ListReposParams,
    mut repos: Vec<RepoDid>,
) -> (Vec<RepoDid>, Option<String>) {
    if params.order.descending() {
        repos.reverse();
    }
    let total = repos.len();
    let page = repos
        .into_iter()
        .skip(params.cursor.get())
        .take(params.limit.get())
        .collect();
    (page, next_cursor(params.cursor, params.limit, Total::new(total)))
}

pub fn repo_wire(did: RepoDid, head: Option<(&str, Oid)>) -> RepoWire {
    RepoWire {
        repo: did,
        status: "active",
        default_branch: head.map(|(name, target)| DefaultBranchWire {
            name: name.to_string(),
            head: Some(target.to_hex()),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{content_disposition, rfc5987_encode};

    #[test]
    fn content_disposition_quotes_dashes_quotes_and_adds_an_encoded_form_for_non_ascii() {
        let cases: &[(&str, &str)] = &[
            (
                "squid-main.tar.gz",
                "attachment; filename=\"squid-main.tar.gz\"",
            ),
            (
                "squid-a\"b.tar.gz",
                "attachment; filename=\"squid-a-b.tar.gz\"",
            ),
            (
                "squid-café.zip",
                "attachment; filename=\"squid-caf-.zip\"; filename*=UTF-8''squid-caf%C3%A9.zip",
            ),
        ];
        cases.iter().for_each(|(name, expected)| {
            assert_eq!(content_disposition(name), *expected);
        });
    }

    #[test]
    fn rfc5987_percent_encodes_outside_the_attr_char_set() {
        assert_eq!(rfc5987_encode("a b:c"), "a%20b%3Ac");
        assert_eq!(rfc5987_encode("plain-._~"), "plain-._~");
    }
}
