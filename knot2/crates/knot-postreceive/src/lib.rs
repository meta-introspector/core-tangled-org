use knot_git::{RefUpdate, Repo, RepoRefs};
use knot_messages::{PushMessages, UrlKey};
use knot_storage::RefStore as _;
use knot_types::{
    AccountDid, AppviewEndpoint, BranchName, Handle, OriginUrl, OwnerDid, RefName, RefTransition,
    RepoDid, RepoRkey,
};
use url::Url;

pub struct Actor {
    pub committer: AccountDid,
    pub repo: RepoDid,
}

pub enum OwnerLabel {
    Handle(Handle),
    Did(OwnerDid),
}

impl OwnerLabel {
    pub fn as_str(&self) -> &str {
        match self {
            OwnerLabel::Handle(handle) => handle.as_str(),
            OwnerLabel::Did(did) => did.as_str(),
        }
    }
}

pub struct PullLink {
    pub appview: AppviewEndpoint,
    pub owner: OwnerLabel,
    pub rkey: RepoRkey,
}

struct SourceBranch(BranchName);
struct TargetBranch(BranchName);

struct PushContext<'a> {
    actor: &'a Actor,
    pull: Option<&'a PullLink>,
    messages: &'a PushMessages,
}

pub fn post_receive(
    repo: &Repo,
    actor: &Actor,
    applied: &[RefUpdate],
    pull: Option<&PullLink>,
    messages: &PushMessages,
) -> Vec<String> {
    let context = PushContext {
        actor,
        pull,
        messages,
    };
    applied
        .iter()
        .flat_map(|update| publish_one(repo, update, &context))
        .collect()
}

fn publish_one(repo: &Repo, update: &RefUpdate, context: &PushContext) -> Vec<String> {
    let name = update.name();
    match (update.transition(), context.pull) {
        (RefTransition::Create { .. }, Some(link)) => {
            pull_request_message(repo, link, name, context.messages, &context.actor.repo)
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

fn pull_request_message(
    repo: &Repo,
    link: &PullLink,
    name: &RefName,
    messages: &PushMessages,
    repo_did: &RepoDid,
) -> Option<Vec<String>> {
    let branch = branch_short(name)?;
    let default = repo.default_branch().ok()?;
    if branch == default {
        return None;
    }
    RepoRefs::shared(Repo::open(repo.path()).ok()?)
        .find(&default.head_ref())
        .ok()
        .flatten()?;

    let url = match repo.origin_url() {
        Some(remote) => fork_pull_url(
            &link.appview,
            &SourceBranch(branch),
            &TargetBranch(default),
            remote,
            repo_did,
        )?,
        None => branch_pull_url(
            &link.appview,
            &link.owner,
            &link.rkey,
            &SourceBranch(branch),
            &TargetBranch(default),
        )?,
    };

    Some(messages.pull_request.lines(|UrlKey::Url| url.to_string()))
}

fn branch_pull_url(
    appview: &AppviewEndpoint,
    owner: &OwnerLabel,
    repo_rkey: &RepoRkey,
    source: &SourceBranch,
    target: &TargetBranch,
) -> Option<Url> {
    let mut url = Url::parse(appview.as_str()).ok()?;

    url.path_segments_mut().ok()?.pop_if_empty().extend([
        owner.as_str(),
        repo_rkey.as_str(),
        "pulls",
        "new",
    ]);

    url.query_pairs_mut()
        .append_pair("source", "branch")
        .append_pair("sourceBranch", source.0.as_str())
        .append_pair("targetBranch", target.0.as_str());

    Some(url)
}

fn fork_pull_url(
    appview: &AppviewEndpoint,
    source: &SourceBranch,
    target: &TargetBranch,
    remote: OriginUrl,
    repo_did: &RepoDid,
) -> Option<Url> {
    let remote_url = Url::parse(remote.as_str()).ok()?;

    // TODO: We need to handle file schemes. For now though if the remote is a
    // file scheme a fork PR link won't be created.
    match remote_url.scheme() {
        "http" | "https" => (),
        _ => return None,
    }

    let paths: Vec<&str> = remote_url
        .path_segments()
        .map(|segments| segments.collect())
        .unwrap_or_default();

    let mut url = Url::parse(appview.as_str()).ok()?;

    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend(paths)
        .extend(["pulls", "new"]);

    url.query_pairs_mut()
        .append_pair("source", "fork")
        .append_pair("sourceBranch", source.0.as_str())
        .append_pair("targetBranch", target.0.as_str())
        .append_pair("fork", repo_did.as_str());

    Some(url)
}

fn branch_short(name: &RefName) -> Option<BranchName> {
    name.as_str()
        .strip_prefix("refs/heads/")
        .and_then(|short| BranchName::new(short).ok())
}
