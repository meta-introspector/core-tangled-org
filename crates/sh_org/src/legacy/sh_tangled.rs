#![allow(unused)]
//! One module per record, named for its collection, re-exported under the name the
//! collection reads as. Fields are copied from the `lexicons` crate; nested objects and
//! open enums are used from there directly, since only records carry a `createdAt`.

use std::collections::BTreeMap;

use jacquard_common::DefaultStr;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::string::{AtUri, Datetime, Did, UriValue};
use jacquard_common::types::value::Data;
use serde::{Deserialize, Serialize};

pub use actor_profile::Profile as ActorProfile;
pub use feed_comment::Comment as FeedComment;
pub use feed_reaction::Reaction as FeedReaction;
pub use feed_star::Star as FeedStar;
pub use graph_follow::Follow as GraphFollow;
pub use graph_vouch::Vouch as GraphVouch;
pub use label_definition::Definition as LabelDefinition;
pub use label_op::Op as LabelOp;
pub use public_key::PublicKey;
pub use repo::Repo;
pub use repo_artifact::Artifact as RepoArtifact;
pub use repo_collaborator::Collaborator as RepoCollaborator;
pub use repo_issue::Issue as RepoIssue;
pub use repo_issue_state::State as RepoIssueState;
pub use repo_pull::Pull as RepoPull;
pub use repo_pull_status::Status as RepoPullStatus;
pub use string_::String as String;

/// unrecognised fields, kept because that is where a legacy spelling hides
type Extra = Option<BTreeMap<SmolStr, Data<DefaultStr>>>;

pub mod actor_profile {
    use super::*;
    use jacquard_common::types::blob::BlobRef;
    use jacquard_common::types::string::Handle;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.actor.profile",
        tag = "$type"
    )]
    pub struct Profile {
        pub avatar: Option<BlobRef>,
        pub bluesky: bool,
        pub is_organization: Option<bool>,
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub description: Option<DefaultStr>,
        #[serde(default, deserialize_with = "crate::legacy::empty_items")]
        pub links: Option<Vec<UriValue>>,
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub location: Option<DefaultStr>,
        #[serde(default, deserialize_with = "crate::legacy::empty_items")]
        pub pinned_repositories: Option<Vec<DefaultStr>>,
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub preferred_handle: Option<Handle>,
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub pronouns: Option<DefaultStr>,
        #[serde(default, deserialize_with = "crate::legacy::empty_items")]
        pub stats: Option<Vec<DefaultStr>>,
        pub created_at: Option<DefaultStr>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod public_key {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(rename_all = "camelCase", rename = "sh.tangled.repo", tag = "$type")]
    pub struct PublicKey {
        pub key: DefaultStr,
        pub name: DefaultStr,
        // we don't really care about these two fields, but we have them here to not fill in
        // extra_data.
        pub created_at: Option<DefaultStr>,
        pub created: Option<DefaultStr>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod repo {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(rename_all = "camelCase", rename = "sh.tangled.repo", tag = "$type")]
    pub struct Repo {
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub description: Option<DefaultStr>,
        /// knot where the repo was created
        pub knot: DefaultStr,
        /// List of labels that this repo subscribes to
        pub labels: Option<Vec<AtUri>>,
        /// Cosmetic name of the repo.
        pub name: Option<DefaultStr>,
        /// DID of the repo itself, if assigned
        pub repo_did: Option<Did>,
        /// source of the repo
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub source: Option<UriValue>,
        /// CI runner to send jobs to and receive results from
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub spindle: Option<DefaultStr>,
        /// Topics related to the repo
        pub topics: Option<Vec<DefaultStr>>,
        /// Any URI related to the repo
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub website: Option<UriValue>,
        // we will drop these known fields
        pub owner: Option<DefaultStr>,
        pub added_at: Option<DefaultStr>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod repo_artifact {
    use super::*;
    use jacquard_common::types::blob::BlobRef;
    use jacquard_common::deps::bytes::Bytes;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.repo.artifact",
        tag = "$type"
    )]
    pub struct Artifact {
        pub artifact: BlobRef,
        pub name: DefaultStr,
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        /// AtUri or Did
        pub repo: Option<UriValue>,
        pub repo_did: Option<Did>,
        #[serde(with = "jacquard_common::serde_bytes_helper")]
        pub tag: Bytes,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod repo_collaborator {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.repo.collaborator",
        tag = "$type"
    )]
    pub struct Collaborator {
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        /// AtUri or Did
        pub repo: Option<UriValue>,
        pub repo_did: Option<Did>,
        pub subject: Did,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod repo_issue {
    use super::*;
    use jacquard_common::types::blob::BlobRef;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.repo.issue",
        tag = "$type"
    )]
    pub struct Issue {
        pub blobs: Option<Vec<BlobRef>>,
        pub body: Option<DefaultStr>,
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub mentions: Option<Vec<Did>>,
        pub references: Option<Vec<AtUri>>,
        /// AtUri or Did
        pub repo: Option<UriValue>,
        pub repo_did: Option<Did>,
        pub title: DefaultStr,
        // we will drop these known fields
        pub owner: Option<Did>,
        pub issue_id: Option<i64>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod repo_issue_state {
    use super::*;
    pub use lexicons::sh_tangled::repo::issue::state::StateState;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.repo.issue.state",
        tag = "$type"
    )]
    pub struct State {
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub issue: AtUri,
        /// state of the issue
        pub state: StateState,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod repo_pull {
    use super::*;
    use jacquard_common::types::blob::BlobRef;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.repo.pull",
        tag = "$type"
    )]
    pub struct Pull {
        pub blobs: Option<Vec<BlobRef>>,
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub body: Option<DefaultStr>,
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub mentions: Option<Vec<Did>>,
        pub references: Option<Vec<AtUri>>,
        pub target: Option<Target>,
        /// AtUri or Did
        pub target_repo: Option<UriValue>,
        pub target_branch: Option<DefaultStr>,
        pub title: DefaultStr,
        pub source: Option<Source>,
        pub source_branch: Option<DefaultStr>,
        // we will drop these known fields
        pub rounds: Option<Data<DefaultStr>>,
        pub patch: Option<Data<DefaultStr>>,
        pub patch_blob: Option<Data<DefaultStr>>,
        pub patch_blobs: Option<Data<DefaultStr>>,
        pub versions: Option<Data<DefaultStr>>,
        pub head_sha: Option<Data<DefaultStr>>,
        pub dependent_on: Option<Data<DefaultStr>>,
        pub pull_id: Option<Data<DefaultStr>>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
    #[serde(rename_all = "camelCase")]
    pub struct Target {
        /// AtUri or Did
        pub repo: Option<UriValue>,
        pub repo_did: Option<UriValue>,
        pub branch: Option<DefaultStr>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
    #[serde(rename_all = "camelCase")]
    pub struct Source {
        pub branch: Option<DefaultStr>,
        /// AtUri or Did
        pub repo: Option<UriValue>,
        pub repo_did: Option<UriValue>,
        pub sha: Option<DefaultStr>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod repo_pull_status {
    use super::*;
    pub use lexicons::sh_tangled::repo::pull::status::StatusStatus;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.repo.pull.status",
        tag = "$type"
    )]
    pub struct Status {
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub pull: AtUri,
        /// status of the pull request
        pub status: StatusStatus,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod feed_comment {
    use super::*;
    pub use lexicons::com_atproto::repo::strong_ref::StrongRef;
    pub use lexicons::sh_tangled::embed::commit::Commit;
    pub use lexicons::sh_tangled::markup::markdown::Markdown;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.feed.comment",
        tag = "$type"
    )]
    pub struct Comment {
        pub body: Markdown,
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub embed: Option<Commit>,
        /// optional pull submission round index. required when subject is
        /// sh.tangled.repo.pull
        pub pull_round_idx: Option<i64>,
        pub reply_to: Option<StrongRef>,
        pub subject: StrongRef,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod feed_reaction {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.feed.reaction",
        tag = "$type"
    )]
    pub struct Reaction {
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub reaction: DefaultStr,
        pub subject: AtUri,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod feed_star {
    use super::*;
    pub use lexicons::sh_tangled::feed::star::{Repo, StarString, StarSubject};

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.feed.star",
        tag = "$type"
    )]
    pub struct Star {
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub subject: Subject,
        pub subject_did: Option<Did>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }

    /// `subject` was an at-uri to the repo record before it became a union
    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(untagged)]
    pub enum Subject {
        Uri(AtUri),
        Union(StarSubject),
    }
}

pub mod label_definition {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.label.definition",
        tag = "$type"
    )]
    pub struct Definition {
        pub name: DefaultStr,
        pub value_type: ValueType,
        pub color: Option<DefaultStr>,
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub multiple: Option<bool>,
        pub scope: Option<Vec<DefaultStr>>,
    }

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    pub struct ValueType {
        pub r#type: DefaultStr,
        pub format: Option<DefaultStr>,
        pub r#enum: Option<Vec<DefaultStr>>,
    }
}

pub mod label_op {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.label.op",
        tag = "$type"
    )]
    pub struct Op {
        pub subject: AtUri,
        #[serde(default, deserialize_with = "crate::legacy::null_as_empty")]
        pub add: Vec<Operand>,
        #[serde(default, deserialize_with = "crate::legacy::null_as_empty")]
        pub delete: Vec<Operand>,
    }

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    pub struct Operand {
        pub key: AtUri,
        pub value: DefaultStr,
    }
}

pub mod graph_follow {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.graph.follow",
        tag = "$type"
    )]
    pub struct Follow {
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub subject: Did,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}

pub mod graph_vouch {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.graph.vouch",
        tag = "$type"
    )]
    pub struct Vouch {
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        /// Optional list of ATURIs serving as evidence for this vouch (ex. issues, PRs)
        pub evidences: Option<Vec<AtUri>>,
        /// Whether this user is being vouched for or denounced. Defaults to `"vouch"`.
        #[serde(default = "default_vouch_kind")]
        pub kind: DefaultStr,
        /// The reason for this vouch/denouncement
        pub reason: Option<DefaultStr>,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }

    fn default_vouch_kind() -> DefaultStr {
        DefaultStr::new_static("vouch")
    }
}

pub mod string_ {
    use super::*;

    #[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
    #[serde(
        rename_all = "camelCase",
        rename = "sh.tangled.string",
        tag = "$type"
    )]
    pub struct String {
        pub filename: DefaultStr,
        #[serde(default, deserialize_with = "crate::legacy::empty_as_none")]
        pub description: Option<DefaultStr>,
        #[serde(default, deserialize_with = "crate::legacy::created_at")]
        pub created_at: Option<Datetime>,
        pub contents: DefaultStr,
        #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
        pub extra_data: Extra,
    }
}
