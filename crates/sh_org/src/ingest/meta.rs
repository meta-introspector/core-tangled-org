use jacquard_common::types::string::{AtUri, Did, Rkey, UriValue};
use lexicons::com_atproto::repo::strong_ref::StrongRef;
use lexicons::sh_tangled::feed::star::StarSubject;
use serde::Deserialize;
use serde_json::value::RawValue;

use super::RecordFrame;
use crate::store::RepoAlias;

/// The at-uris a body points at (`depends_on` edges), the repo DIDs it names (`repos` rows,
/// even when the repo's own record never comes through), and the repo it declares.
///
/// Only reference fields are read, not the full lexicon types: a thousand records have no
/// usable `createdAt`, which every lexicon requires. An `Err` lands the record as malformed.
pub(super) fn parse_meta(
    frame: &RecordFrame,
    body: &RawValue,
) -> anyhow::Result<(Vec<AtUri>, Vec<Did>, Option<RepoAlias>)> {
    let json = body.get();
    let mut repo_dids = Vec::new();
    let references = match frame.collection.as_str() {
        "sh.tangled.actor.profile" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Profile {
                pinned_repositories: Option<Vec<UriValue>>,
            }
            let profile: Profile = serde_json::from_str(json)?;
            profile
                .pinned_repositories
                .unwrap_or_default()
                .into_iter()
                .filter_map(|uri| match uri {
                    UriValue::At(at) => Some(at),
                    _ => None,
                })
                .collect()
        }
        "sh.tangled.feed.comment" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Comment {
                subject: StrongRef,
                #[serde(default)]
                reply_to: Option<StrongRef>,
            }
            let comment: Comment = serde_json::from_str(json)?;
            let mut refs = vec![comment.subject.uri];
            refs.extend(comment.reply_to.map(|reply| reply.uri));
            refs
        }
        "sh.tangled.feed.reaction" => {
            #[derive(Deserialize)]
            struct Reaction {
                subject: AtUri,
            }
            vec![serde_json::from_str::<Reaction>(json)?.subject]
        }
        "sh.tangled.feed.star" => match star_subject(json)? {
            Some(RepoRef::Uri(uri)) => vec![uri],
            Some(RepoRef::Did(did)) => {
                repo_dids.push(did);
                Vec::new()
            }
            None => Vec::new(),
        },
        "sh.tangled.graph.vouch" => {
            #[derive(Deserialize)]
            struct Vouch {
                #[serde(default)]
                evidences: Vec<AtUri>,
            }
            serde_json::from_str::<Vouch>(json)?.evidences
        }
        "sh.tangled.repo.issue.state" => {
            #[derive(Deserialize)]
            struct IssueState {
                issue: AtUri,
            }
            vec![serde_json::from_str::<IssueState>(json)?.issue]
        }
        "sh.tangled.repo.pull.status" => {
            #[derive(Deserialize)]
            struct PullStatus {
                pull: AtUri,
            }
            vec![serde_json::from_str::<PullStatus>(json)?.pull]
        }
        "sh.tangled.label.op" => {
            #[derive(Deserialize)]
            struct Operand {
                key: AtUri,
            }
            #[derive(Deserialize)]
            struct LabelOp {
                subject: AtUri,
                #[serde(default, deserialize_with = "crate::legacy::null_as_empty")]
                add: Vec<Operand>,
                #[serde(default, deserialize_with = "crate::legacy::null_as_empty")]
                delete: Vec<Operand>,
            }
            let op: LabelOp = serde_json::from_str(json)?;
            let mut refs = vec![op.subject];
            for operand in op.delete.into_iter().chain(op.add) {
                if !refs.contains(&operand.key) {
                    refs.push(operand.key);
                }
            }
            refs
        }

        "sh.tangled.repo" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct ShRepo {
                #[serde(default)]
                labels: Vec<serde_json::Value>,
                #[serde(default)]
                repo_did: Option<Did>,
                #[serde(default)]
                source: Option<UriValue>,
                #[serde(default)]
                name: Option<String>,
                #[serde(default)]
                knot: String,
            }
            let repo: ShRepo = serde_json::from_str(json)?;
            if !is_public_host(&repo.knot) {
                anyhow::bail!("knot {:?} is not a public host", repo.knot);
            }
            let name = repo.name.as_deref().unwrap_or(frame.rkey.as_str());
            if !is_repo_name(name) {
                anyhow::bail!("repo name {name:?} is not one knot2 accepts");
            }
            // repos predating repo DIDs carry none
            let repo_did = match repo.repo_did {
                Some(did) => did,
                None => match crate::facts::repo_did(&frame.uri(), &repo.knot, repo.name.as_deref()) {
                    Some(did) => did,
                    None => anyhow::bail!("repo is missing DID"),
                },
            };
            let mut deps: Vec<AtUri> = repo
                .labels
                .iter()
                .filter_map(|label| label.as_str().and_then(|uri| AtUri::new_owned(uri).ok()))
                .collect();
            if let Some(UriValue::At(uri)) = repo.source {
                deps.push(uri);
            }
            return Ok((
                deps,
                vec![repo_did.clone()],
                Some(RepoAlias {
                    sh_did: frame.did.clone(),
                    sh_rkey: frame.rkey.clone(),
                    repo_did,
                }),
            ));
        }
        "sh.tangled.repo.collaborator" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Collaborator {
                repo: Option<UriValue>,
                repo_did: Option<UriValue>,
            }
            let collaborator: Collaborator = serde_json::from_str(json)?;
            repo_ref(
                "collaborator repo",
                [collaborator.repo, collaborator.repo_did],
            )?
            .sort_into(&mut repo_dids)
            .into_iter()
            .collect()
        }
        "sh.tangled.repo.artifact" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Artifact {
                repo: Option<UriValue>,
                repo_did: Option<UriValue>,
            }
            let artifact: Artifact = serde_json::from_str(json)?;
            repo_ref("artifact repo", [artifact.repo, artifact.repo_did])?;
            Vec::new()
        }
        "sh.tangled.repo.issue" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Issue {
                repo: Option<UriValue>,
                repo_did: Option<UriValue>,
            }
            let issue: Issue = serde_json::from_str(json)?;
            repo_ref("issue repo", [issue.repo, issue.repo_did])?
                .sort_into(&mut repo_dids)
                .into_iter()
                .collect()
        }
        "sh.tangled.repo.pull" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Pull {
                target_repo: Option<UriValue>,
                target: Option<Side>,
                source: Option<Side>,
            }
            #[derive(Default, Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Side {
                repo: Option<UriValue>,
                repo_did: Option<UriValue>,
            }

            let pull: Pull = serde_json::from_str(json)?;
            let target = pull.target.unwrap_or_default();
            let source = pull.source.unwrap_or_default();
            if let Ok(found) = repo_ref("pull source repo", [source.repo, source.repo_did]) {
                // no edge: migrate() does not read the source repo yet
                found.sort_into(&mut repo_dids);
            }
            repo_ref(
                "pull target repo",
                [pull.target_repo, target.repo, target.repo_did],
            )?
            .sort_into(&mut repo_dids)
            .into_iter()
            .collect()
        }
        _ => Vec::new(),
    };
    Ok((references, repo_dids, None))
}

enum RepoRef {
    Uri(AtUri),
    Did(Did),
}

impl RepoRef {
    fn sort_into(self, repo_dids: &mut Vec<Did>) -> Option<AtUri> {
        match self {
            Self::Uri(uri) => Some(uri),
            Self::Did(did) => {
                repo_dids.push(did);
                None
            }
        }
    }
}

fn repo_ref(
    what: &str,
    spellings: impl IntoIterator<Item = Option<UriValue>>,
) -> anyhow::Result<RepoRef> {
    let mut found = None;
    // an empty field is as absent as a missing one
    for value in spellings
        .into_iter()
        .flatten()
        .filter(|v| !v.as_str().is_empty())
    {
        if let UriValue::Did(did) = value {
            return Ok(RepoRef::Did(did));
        }
        found.get_or_insert(value);
    }
    match found {
        Some(UriValue::At(uri)) => Ok(RepoRef::Uri(uri)),
        Some(other) => anyhow::bail!("{what} {:?} is neither an at-uri nor a did", other.as_str()),
        None => anyhow::bail!("{what} is missing"),
    }
}

/// a bare at-uri (pre-union), nothing (the oldest stars), or a `#repo` did
fn star_subject(json: &str) -> anyhow::Result<Option<RepoRef>> {
    #[derive(Deserialize)]
    struct Star {
        #[serde(default)]
        subject: Option<Subject>,
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Subject {
        Legacy(AtUri),
        Tagged(StarSubject),
    }

    Ok(match serde_json::from_str::<Star>(json)?.subject {
        Some(Subject::Legacy(uri)) => Some(RepoRef::Uri(uri)),
        Some(Subject::Tagged(StarSubject::String(string))) => Some(RepoRef::Uri(string.uri)),
        Some(Subject::Tagged(StarSubject::Repo(repo))) => Some(RepoRef::Did(repo.did)),
        None => None,
    })
}

fn is_public_host(host: &str) -> bool {
    host.len() <= 253
        && jacquard_common::types::handle::HANDLE_REGEX.is_match(host)
        && !include_str!("../not-knot.txt")
            .lines()
            .any(|line| line == host)
}

/// knot2's `RepoName` that `RepoRkey::from_repo_name` also takes
fn is_repo_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name.chars().all(|c| !c.is_control() && !c.is_whitespace())
        && Rkey::new(name).is_ok()
}
