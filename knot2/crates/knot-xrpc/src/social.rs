use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use futures::TryStreamExt;
use http::HeaderMap;
use jacquard_common::types::tid::Ticker;
use jacquard_repo::storage::BlockStore;
use knot_acl::{KnotAcl, RepoAccess};
use knot_cob::{
    Approved, ChangePayload, CobError, CobHome, CobStore, Materialized, Record, WriteContext,
};
use knot_cobs::{
    Comment, CommentChange, Creation, Editing, Erasure, Issue, IssueChange, LabelDef,
    LabelDefChange, LabelOp, Opening, PullChange, Reaction, ReactionKind, SocialBody, SocialChange,
    SocialCob, SocialObject, StatusTransition, Transition,
};
use knot_git::Repo;
use knot_index::{Resolved, SocialEntry};
use knot_record::Prose;
use knot_record::chain::{self, RecordOp};
use knot_record::comment::{
    CommentMarkup, CommentRecord, CommentRef, PullRoundIdx, comment_collection,
};
use knot_record::issue::{
    IssueRecord, IssueState, IssueStateRecord, IssueTitle, MarkdownBody, issue_collection,
    issue_state_collection,
};
use knot_record::label::{
    Def, DefRef, LabelDefRecord, LabelOpRecord, LabelOperand, label_def_collection,
    label_op_collection,
};
use knot_record::pull::{
    PullRecord, PullSource, PullStatus, PullStatusRecord, PullVersion, PullVersions,
    pull_collection, pull_status_collection,
};
use knot_record::reaction::{ReactionRecord, reaction_collection};
use knot_resource::StructureBytes;
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, AtUri, BranchName, ChangeId, CobId, ContributionPermission, Decision, MstKey, Oid,
    RecordAddress, RecordBody, RecordCid, RecordCollection, RecordRkey, RepoDid, SubjectNumber,
    Tid, TypeName, UnixSeconds,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::XrpcError;
use crate::query::ValidatedQuery;
use crate::{XrpcState, admit_social, decode, project_collaborators, run_blocking};

pub(crate) const CREATE_RECORD_ROUTE: &str = "/xrpc/com.atproto.repo.createRecord";
pub(crate) const PUT_RECORD_ROUTE: &str = "/xrpc/com.atproto.repo.putRecord";
pub(crate) const DELETE_RECORD_ROUTE: &str = "/xrpc/com.atproto.repo.deleteRecord";
pub(crate) const LIST_COB_VERSIONS_ROUTE: &str = "/xrpc/sh.tangled.repo.listCobVersions";

const NOT_STATE_AUTHORITY: &str = "State changes belong to the issue's author or a maintainer";

pub(crate) const COLLABORATE_REMEDY: &str = "Please ask the repo owner to add you as a collaborator, or to open the contribution policy to members or anyone, thanks.";

pub struct RecordKeys(Mutex<Ticker>);

impl Default for RecordKeys {
    fn default() -> Self {
        Self(Mutex::new(Ticker::new()))
    }
}

impl RecordKeys {
    fn mint(&self) -> RecordRkey {
        RecordRkey::minted(
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .next(None),
        )
    }
}

#[derive(Deserialize)]
struct CreateRecordInput {
    repo: RepoDid,
    collection: RecordCollection,
    #[serde(default)]
    rkey: Option<RecordRkey>,
    record: serde_json::Value,
}

#[derive(Deserialize)]
struct SwapInput {
    repo: RepoDid,
    collection: RecordCollection,
    rkey: RecordRkey,
    #[serde(rename = "swapRecord", default)]
    swap_record: Option<crate::out::CidString>,
    #[serde(rename = "swapCommit", default)]
    swap_commit: Option<crate::out::CidString>,
}

impl SwapInput {
    fn edit_of(
        self,
        editable: &RecordCollection,
    ) -> Result<(RepoDid, RecordRkey, RecordCid), XrpcError> {
        if self.swap_commit.is_some() {
            return Err(no_swap_commit());
        }
        if &self.collection != editable {
            return Err(rejected_collection(&self.collection));
        }
        let from = self
            .swap_record
            .and_then(|swap| swap.record())
            .ok_or_else(|| {
                XrpcError::invalid_request(
                    "swapRecord must be the dag-cbor CID of a record version",
                )
            })?;
        Ok((self.repo, self.rkey, from))
    }
}

#[derive(Deserialize)]
struct PutRecordInput {
    #[serde(flatten)]
    swap: SwapInput,
    record: serde_json::Value,
}

fn rejected_collection(collection: &RecordCollection) -> XrpcError {
    XrpcError::invalid_request(format!(
        "{collection} isn't a collection this knot takes contributed records for"
    ))
}

fn no_swap_commit() -> XrpcError {
    XrpcError::invalid_request(
        "this knot compares the record version in swapRecord and never the commit in swapCommit",
    )
}

fn typed<T: DeserializeOwned>(
    record: serde_json::Value,
    collection: &RecordCollection,
) -> Result<T, XrpcError> {
    serde_json::from_value(record).map_err(|error| {
        XrpcError::invalid_request(format!("Record for {collection} is unusable: {error}"))
    })
}

fn kind_matches(
    declared: Option<&TypeName>,
    collection: &RecordCollection,
) -> Result<(), XrpcError> {
    match declared {
        Some(declared) if declared.as_str() != collection.as_str() => {
            Err(XrpcError::invalid_request(format!(
                "the record's $type is {declared}, and this collection is {collection}"
            )))
        }
        _ => Ok(()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    repo: RepoDid,
    title: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    mentions: Option<Vec<AccountDid>>,
    #[serde(default)]
    references: Option<Vec<AtUri<String>>>,
    #[serde(default)]
    blobs: Option<Vec<knot_record::attachment::Attachment>>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

impl IssueDraft {
    fn parse(
        self,
        written_to: &RepoDid,
        collection: &RecordCollection,
    ) -> Result<(Prose, Option<Vec<knot_record::attachment::Attachment>>), XrpcError> {
        kind_matches(self.kind.as_ref(), collection)?;
        on_this_knot(&self.repo, written_to, "record")?;
        let blobs = self.blobs;
        Ok((
            prose(self.title, self.body, self.mentions, self.references)?,
            blobs,
        ))
    }
}

fn prose(
    title: String,
    body: Option<String>,
    mentions: Option<Vec<AccountDid>>,
    references: Option<Vec<AtUri<String>>>,
) -> Result<Prose, XrpcError> {
    let unusable = |what: &'static str| {
        move |error| XrpcError::invalid_request(format!("{what} is unusable: {error}"))
    };
    Prose::new(
        IssueTitle::new(title).map_err(unusable("title"))?,
        body.filter(|body| !body.trim().is_empty())
            .map(MarkdownBody::new)
            .transpose()
            .map_err(unusable("body"))?,
        mentions,
        references,
    )
    .map_err(unusable("prose"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    issue: AtUri<String>,
    state: IssueState,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
struct StrongRefInput {
    uri: AtUri<String>,
    cid: crate::out::CidString,
}

impl StrongRefInput {
    fn record(self, what: &'static str) -> Result<RecordCid, XrpcError> {
        self.cid.record().ok_or_else(|| {
            XrpcError::invalid_request(format!(
                "a record CID is dag-cbor sha2-256, and {what}'s strongRef cid isn't"
            ))
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MarkupInput {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    text: String,
    #[serde(default)]
    original: Option<String>,
    #[serde(default)]
    blobs: Option<Vec<knot_record::attachment::Attachment>>,
}

impl MarkupInput {
    fn parse(self) -> Result<CommentMarkup, XrpcError> {
        kind_matches(
            self.kind.as_ref(),
            &knot_record::comment::markup_collection(),
        )?;
        let unusable = |what: &'static str| {
            move |error| {
                XrpcError::invalid_request(format!("Comment body's {what} is unusable: {error}"))
            }
        };
        let text = MarkdownBody::new(self.text).map_err(unusable("text"))?;
        let original = self
            .original
            .map(MarkdownBody::new)
            .transpose()
            .map_err(unusable("original"))?;
        Ok(CommentMarkup::new(text, original, self.blobs))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    subject: StrongRefInput,
    #[serde(rename = "replyTo", default)]
    reply_to: Option<StrongRefInput>,
    body: MarkupInput,
    #[serde(rename = "pullRoundIdx", default)]
    pull_round_idx: Option<PullRoundIdx>,
    #[serde(default)]
    embed: Option<serde::de::IgnoredAny>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

struct ParsedComment {
    subject: CommentRef,
    reply_to: Option<CommentRef>,
    round: Option<PullRoundIdx>,
    markup: CommentMarkup,
}

impl CommentDraft {
    fn parse(self, written_to: &RepoDid) -> Result<ParsedComment, XrpcError> {
        kind_matches(self.kind.as_ref(), &comment_collection())?;
        if self.embed.is_some() {
            return Err(XrpcError::invalid_request(
                "embed is an attachment this knot won't store; please leave embed out",
            ));
        }
        let subject = any_target(&self.subject.uri)?;
        let on_pull = subject.address.collection() == &pull_collection();
        if !on_pull && subject.address.collection() != &issue_collection() {
            return Err(XrpcError::invalid_request(format!(
                "this knot takes issues and pulls as comment subjects; the uri's collection is {}",
                subject.address.collection()
            )));
        }
        on_this_knot(&subject.repo, written_to, "subject")?;
        let round = match (on_pull, self.pull_round_idx) {
            (true, Some(index)) => Some(index),
            (true, None) => {
                return Err(XrpcError::invalid_request(
                    "pullRoundIdx is required when the subject is a pull; it records which \
                     submission round the comment replies to",
                ));
            }
            (false, Some(_)) => {
                return Err(XrpcError::invalid_request(
                    "pullRoundIdx belongs to a pull's submission round; this subject is an issue, \
                     so please leave pullRoundIdx out",
                ));
            }
            (false, None) => None,
        };
        let reply_to = self
            .reply_to
            .map(|reply| -> Result<CommentRef, XrpcError> {
                let target = target(&reply.uri, &comment_collection())?;
                on_this_knot(&target.repo, written_to, "reply")?;
                Ok(CommentRef::new(target.address, reply.record("the reply")?))
            })
            .transpose()?;
        Ok(ParsedComment {
            subject: CommentRef::new(subject.address, self.subject.record("the subject")?),
            reply_to,
            round,
            markup: self.body.parse()?,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReactionDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    subject: AtUri<String>,
    reaction: ReactionKind,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

impl ReactionDraft {
    fn parse(self, written_to: &RepoDid) -> Result<(RecordAddress, ReactionKind), XrpcError> {
        kind_matches(self.kind.as_ref(), &reaction_collection())?;
        let subject = any_target(&self.subject)?;
        on_this_knot(&subject.repo, written_to, "subject")?;
        Ok((subject.address, self.reaction))
    }
}

fn parsed_def(record: serde_json::Value) -> Result<Def, XrpcError> {
    Def::parse_written(record).map_err(|error| XrpcError::invalid_request(error.to_string()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BranchInput {
    #[serde(default)]
    repo: Option<RepoDid>,
    branch: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VersionInput {
    base: String,
    head: String,
    #[serde(rename = "createdAt", default)]
    _created_at: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PullDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    target: BranchInput,
    #[serde(default)]
    source: Option<BranchInput>,
    title: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    rounds: Vec<serde_json::Value>,
    versions: Vec<VersionInput>,
    #[serde(default)]
    mentions: Option<Vec<AccountDid>>,
    #[serde(default)]
    references: Option<Vec<AtUri<String>>>,
    #[serde(rename = "dependentOn", default)]
    dependent_on: Option<AtUri<String>>,
    #[serde(default)]
    blobs: Option<Vec<knot_record::attachment::Attachment>>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

struct ParsedPull {
    prose: Prose,
    target: BranchName,
    source: Option<PullSource>,
    versions: Vec<PullVersions>,
    dependent_on: Option<RecordAddress>,
    attachments: Option<Vec<knot_record::attachment::Attachment>>,
}

impl ParsedPull {
    fn attachments(&self) -> &[knot_record::attachment::Attachment] {
        self.attachments.as_deref().unwrap_or(&[])
    }
}

impl PullDraft {
    fn parse(self, written_to: &RepoDid) -> Result<ParsedPull, XrpcError> {
        let collection = pull_collection();
        kind_matches(self.kind.as_ref(), &collection)?;
        if !self.rounds.is_empty() {
            return Err(XrpcError::invalid_request(
                "a pull's patch is the commits under versions on this knot, so please send \
                 rounds as an empty list",
            ));
        }
        let branch = |raw: String, what: &'static str| {
            BranchName::new(raw)
                .map_err(|error| XrpcError::invalid_request(format!("{what} is unusable: {error}")))
        };
        if let Some(repo) = &self.target.repo {
            on_this_knot(repo, written_to, "target")?;
        }
        let onto = branch(self.target.branch, "target branch")?;
        let source = self
            .source
            .map(|source| -> Result<PullSource, XrpcError> {
                Ok(PullSource {
                    branch: branch(source.branch, "source branch")?,
                    repo: source.repo,
                })
            })
            .transpose()?;
        if self.versions.is_empty() {
            return Err(XrpcError::invalid_request(
                "send at least one version of {base, head} commit ids",
            ));
        }
        if self.versions.len() > knot_record::pull::MAX_VERSIONS {
            return Err(XrpcError::invalid_request(format!(
                "a pull stops at {} versions, and this request sends {}",
                knot_record::pull::MAX_VERSIONS,
                self.versions.len(),
            )));
        }
        let versions = self
            .versions
            .into_iter()
            .map(|version| {
                let pair = |raw: String, what: &'static str| {
                    Oid::from_hex(&raw).map_err(|_| {
                        XrpcError::invalid_request(format!(
                            "a version's {what} is a git object id, and {raw} isn't"
                        ))
                    })
                };
                Ok(PullVersions {
                    base: pair(version.base, "base")?,
                    head: pair(version.head, "head")?,
                })
            })
            .collect::<Result<Vec<_>, XrpcError>>()?;
        let dependent_on = self
            .dependent_on
            .map(|uri| -> Result<RecordAddress, XrpcError> {
                let dependency = target(&uri, &collection)?;
                on_this_knot(&dependency.repo, written_to, "dependentOn")?;
                Ok(dependency.address)
            })
            .transpose()?;
        Ok(ParsedPull {
            prose: prose(self.title, self.body, self.mentions, self.references)?,
            target: onto,
            source,
            versions,
            dependent_on,
            attachments: self.blobs,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    pull: AtUri<String>,
    status: String,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LabelOpDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    subject: AtUri<String>,
    #[serde(default)]
    add: Vec<LabelOperand>,
    #[serde(default)]
    delete: Vec<LabelOperand>,
    #[serde(rename = "performedAt")]
    _performed_at: serde::de::IgnoredAny,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: serde::de::IgnoredAny,
}

impl LabelOpDraft {
    fn parse(
        self,
        written_to: &RepoDid,
        collection: &RecordCollection,
    ) -> Result<(RecordAddress, Vec<LabelOperand>, Vec<LabelOperand>), XrpcError> {
        kind_matches(self.kind.as_ref(), collection)?;
        let subject = any_target(&self.subject)?;
        on_this_knot(&subject.repo, written_to, "subject")?;
        Ok((subject.address, self.add, self.delete))
    }
}

fn on_this_knot(repo: &RepoDid, written_to: &RepoDid, what: &'static str) -> Result<(), XrpcError> {
    if repo == written_to {
        return Ok(());
    }
    Err(XrpcError::invalid_request(format!(
        "the write is for {written_to}, but the {what}'s repo is {repo}"
    )))
}

#[derive(Serialize)]
enum ValidationStatus {
    #[serde(rename = "valid")]
    Valid,
}

#[derive(Serialize, Clone)]
struct CommitHead {
    cid: crate::out::CidString,
    rev: Tid,
}

#[derive(Serialize)]
struct Written {
    uri: AtUri<String>,
    cid: crate::out::CidString,
    commit: CommitHead,
    #[serde(rename = "validationStatus")]
    validation_status: ValidationStatus,
}

#[derive(Serialize)]
struct Deleted {
    commit: CommitHead,
}

fn wrote(repo: &RepoDid, address: &RecordAddress, cid: RecordCid, head: &CommitHead) -> Written {
    Written {
        uri: address.at_uri(repo),
        cid: cid.into(),
        commit: head.clone(),
        validation_status: ValidationStatus::Valid,
    }
}

struct Target {
    repo: RepoDid,
    address: RecordAddress,
}

fn target(uri: &AtUri<String>, collection: &RecordCollection) -> Result<Target, XrpcError> {
    let target = any_target(uri)?;
    if target.address.collection() != collection {
        return Err(XrpcError::invalid_request(format!(
            "this procedure takes {collection}; the uri's collection is {}",
            target.address.collection()
        )));
    }
    Ok(target)
}

fn any_target(uri: &AtUri<String>) -> Result<Target, XrpcError> {
    let (repo, address) = RecordAddress::parse_at_uri(uri)
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    Ok(Target { repo, address })
}

fn ready<T>(resolved: Resolved<T>, projection: &'static str) -> Result<T, XrpcError> {
    match resolved {
        Resolved::Ready(value) => Ok(value),
        Resolved::Warming => Err(XrpcError::warming(format!(
            "{projection} projection is still warming, please retry shortly"
        ))),
    }
}

async fn permission<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &AccountDid,
    repo: &RepoDid,
) -> Result<ContributionPermission, XrpcError> {
    let policy = ready(state.index.contribution_policy(repo), "registry")?
        .ok_or_else(|| XrpcError::not_found("No such repository on this knot"))?;
    project_collaborators(state, repo).await?;
    let collaboration = state.index.collaboration_consent(repo, actor);
    let membership = state.index.member_status(actor);
    let access = RepoAccess::of(&collaboration, &membership, &policy)
        .ok_or_else(|| XrpcError::internal("Consents answered with mismatched subjects"))?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    ready(knot_acl::permission_of(&acl, &access), "roll")
}

async fn warm_social<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> Result<(), XrpcError> {
    let index = Arc::clone(&state.index);
    let target = repo.clone();
    run_blocking(move || index.ensure_social(&target).map_err(XrpcError::from)).await
}

fn next_number<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
    collection: &RecordCollection,
) -> Result<SubjectNumber, XrpcError> {
    ready(state.index.next_subject_number(repo, collection), "social")?
        .ok_or_else(|| XrpcError::internal("This repository has numbered past what fits"))
}

fn object_at<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
    address: &RecordAddress,
) -> Result<CobId, XrpcError> {
    ready(state.index.social_object_at(repo, address), "social")?
        .ok_or_else(|| XrpcError::not_found(format!("no record at {}", address.at_uri(repo))))
}

fn rejected(error: CobError) -> XrpcError {
    match error {
        CobError::CreateRejected { permission, .. }
            if !permission.policy().allows(permission.role()) =>
        {
            let sentence = error.to_string();
            if permission.moderates().is_allowed() {
                XrpcError::forbidden(sentence)
            } else {
                XrpcError::forbidden(format!("{sentence}. {COLLABORATE_REMEDY}"))
            }
        }
        other => other.into(),
    }
}

fn drifted(error: &chain::ChainError) -> bool {
    matches!(
        error,
        chain::ChainError::RecordMoved { .. }
            | chain::ChainError::RecordExists { .. }
            | chain::ChainError::RecordAbsent { .. }
    )
}

struct Ledger<'a, H, C> {
    state: &'a Arc<XrpcState<H, C>>,
    git: &'a Repo,
    repo: &'a RepoDid,
    signer: &'a dyn Signer,
    now: UnixSeconds,
}

impl<H: HttpTransport, C: Clock> Ledger<'_, H, C> {
    fn charge_for(&self, adding: StructureBytes, replaced: Option<CobId>) -> Result<(), XrpcError> {
        let current = ready(self.state.index.social_serving_bytes(self.repo), "social")?;
        let freed = replaced
            .map(|object| {
                ready(
                    self.state.index.social_serving_bytes_of(self.repo, object),
                    "social",
                )
            })
            .transpose()?
            .flatten();
        admit_social(
            self.state.social_budget,
            knot_resource::SocialCharge {
                current: StructureBytes::new(
                    current
                        .get()
                        .saturating_sub(freed.map_or(0, StructureBytes::get)),
                ),
                adding,
            },
        )
    }

    fn publish(&self, address: &RecordAddress, op: RecordOp) -> Result<CommitHead, XrpcError> {
        let mut emit =
            crate::firehose::FirehoseEmit::new(&self.state.firehose, self.repo, self.now);
        let applied = futures::executor::block_on(chain::apply(
            self.git,
            self.repo,
            &[(address.clone(), op)],
            self.signer,
            &mut emit,
            self.now,
        ));
        match applied {
            Ok(chunks) => {
                emit.finish()?;
                self.head_of(&chunks)
            }
            Err(drift) if drifted(&drift) => {
                drop(emit);
                tracing::warn!(
                    repo = %self.repo,
                    uri = %address.at_uri(self.repo),
                    %drift,
                    "Chain stood where the projection didn't expect it, so the write reconciled the chain to the projection before answering"
                );
                reconcile(self.state, self.git, self.repo, self.signer, self.now)
                    .and_then(|_| self.head())
            }
            Err(other) => Err(other.into()),
        }
    }

    fn head_of(&self, chunks: &[chain::CommitChunk]) -> Result<CommitHead, XrpcError> {
        match chunks.last() {
            Some(chunk) => Ok(CommitHead {
                cid: chain::commit_cid(&chunk.commit)?.into(),
                rev: chunk.rev.clone(),
            }),
            None => self.head(),
        }
    }

    fn head(&self) -> Result<CommitHead, XrpcError> {
        let tip = chain::tip(self.git)?.ok_or_else(|| {
            XrpcError::internal("A repository that took a social write has a chain tip")
        })?;
        Ok(CommitHead {
            cid: chain::commit_cid(&chain::commit_bytes(self.git, &tip)?)?.into(),
            rev: tip.rev.clone(),
        })
    }

    fn placed(body: &RecordBody) -> (Record, RecordBody) {
        (Record::version(body.clone()), body.clone())
    }

    fn settled<T>(
        &self,
        object: CobId,
        type_name: &knot_types::TypeName,
        work: impl FnOnce() -> Result<T, XrpcError>,
    ) -> Result<T, XrpcError> {
        work()
            .and_then(|done| {
                self.state
                    .index
                    .refresh_social_object(self.repo, type_name, object)
                    .map_err(XrpcError::from)?;
                Ok(done)
            })
            .inspect_err(|error| self.repair(error))
    }

    fn repair(&self, cause: &XrpcError) {
        match reconcile(self.state, self.git, self.repo, self.signer, self.now) {
            Ok(reconciled) => tracing::warn!(
                repo = %self.repo,
                %cause,
                commits = reconciled.commits,
                "A social write failed after its change was committed, so the chain was \
                    reconciled to the projection"
            ),
            Err(error) => tracing::error!(
                repo = %self.repo,
                %cause,
                %error,
                "A social write failed after its change was committed and the reconciler failed too; the next restart reconciles"
            ),
        }
    }

    fn write<B: SocialBody>(
        &self,
        cx: &WriteContext<'_>,
        address: &RecordAddress,
        change: SocialChange<B>,
        doing: Doing<'_>,
    ) -> Result<(CobId, ChangeId, CommitHead), XrpcError> {
        let (record, op, amending, replaced, verb) = match doing {
            Doing::Open { body } => {
                let (record, placed) = Self::placed(body);
                (
                    record,
                    RecordOp::Create { record: placed },
                    None,
                    None,
                    None,
                )
            }
            Doing::Edit { object, from, body } => {
                let (record, placed) = Self::placed(body);
                (
                    record,
                    RecordOp::Update {
                        record: placed,
                        from,
                    },
                    Some(object),
                    Some(object),
                    Some("edit"),
                )
            }
            Doing::Erase { object, from } => (
                Record::Tombstone,
                RecordOp::Delete { from },
                Some(object),
                None,
                Some("erase"),
            ),
        };
        let adding = match &op {
            RecordOp::Delete { .. } => None,
            RecordOp::Create { .. } | RecordOp::Update { .. } => Some(StructureBytes::new(
                record.bytes().map_or(0, <[u8]>::len) as u64,
            )),
        };
        let approved = Approved::signed_by(cx, Materialized { change, record })?;
        if let Some(adding) = adding {
            self.charge_for(adding, replaced)?;
        }
        let store = CobStore::new(self.git);
        let (object, tip) = match amending {
            None => store
                .create_approved::<SocialCob<B>>(
                    &CobHome::from(self.repo),
                    &approved,
                    self.signer,
                    self.now,
                )
                .map_err(rejected)
                .map(|created| (created.object, created.tip))?,
            Some(object) => (
                object,
                store
                    .append_approved::<SocialCob<B>>(
                        &CobHome::from(self.repo),
                        object,
                        &approved,
                        self.signer,
                        self.now,
                    )
                    .map_err(|error| match (verb, error) {
                        (Some(verb), CobError::AppendRejected { .. }) => {
                            append_denial(B::OPENING, verb, address.collection())
                        }
                        (_, other) => other.into(),
                    })?,
            ),
        };
        let head = self.settled(object, &SocialChange::<B>::type_name(), || {
            self.publish(address, op)
        })?;
        Ok((object, tip, head))
    }
}

pub(crate) struct Reconciled {
    pub(crate) commits: usize,
}

fn tree_body(
    store: &CobStore,
    collection: &RecordCollection,
    object: CobId,
    version: RecordCid,
) -> Result<Option<RecordBody>, XrpcError> {
    let type_name = knot_types::TypeName::new(collection.as_str())
        .expect("Record collection is a valid type name");
    let delta = store.changes_of(&type_name, object, knot_cob::HistoryModel::Convergent, None)?;
    Ok(delta
        .changes
        .into_iter()
        .rev()
        .filter_map(|change| change.record.into_body())
        .find(|body| body.cid() == version))
}

#[derive(Default)]
struct Kept {
    placed: BTreeMap<MstKey, RecordCid>,
    bodies: BTreeMap<MstKey, RecordBody>,
}

impl Kept {
    fn taking(mut self, key: MstKey, placed: RecordCid, body: Option<RecordBody>) -> Self {
        if let Some(body) = body {
            self.bodies.insert(key.clone(), body);
        }
        self.placed.insert(key, placed);
        self
    }
}

impl chain::Records for Kept {
    fn placed(&self) -> &BTreeMap<MstKey, RecordCid> {
        &self.placed
    }

    fn body(&self, key: &MstKey) -> Result<RecordBody, chain::ChainError> {
        self.bodies.get(key).cloned().ok_or_else(|| {
            chain::ChainError::Malformed(format!(
                "the record at {key} is missing the bytes the projection had for it"
            ))
        })
    }
}
pub(crate) fn reconcile<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    repo: &RepoDid,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<Reconciled, XrpcError> {
    state.index.refresh_social(repo)?;
    let entries = ready(state.index.social_entries(repo), "social")?;
    let serving: Vec<(&SocialEntry, RecordCid)> = entries
        .iter()
        .filter_map(|entry| entry.state.serving().map(|version| (entry, version)))
        .collect();
    let store = CobStore::new(git);
    let standing = futures::executor::block_on(chain::leaves(git))?;
    let records = serving
        .iter()
        .try_fold(Kept::default(), |kept, (entry, version)| {
            let key = entry.address.mst_key();
            let leaf = standing.get(&key).copied();
            let stale = leaf != Some(version.cid());
            let body = if stale {
                tree_body(&store, entry.address.collection(), entry.object, *version)?
            } else {
                None
            };
            let (cid, body) = match (stale, body) {
                (false, _) => (Some(*version), None),
                (true, Some(body)) => (Some(*version), Some(body)),
                (true, None) => {
                    tracing::error!(
                        repo = %repo,
                        uri = %entry.address.at_uri(repo),
                        %version,
                        "A live social record is missing its body in the change tree; the chain keeps its served leaf and leaves the body out"
                    );
                    (leaf.and_then(RecordCid::new), None)
                }
            };
            Ok::<Kept, XrpcError>(match cid {
                Some(cid) => kept.taking(key, cid, body),
                None => kept,
            })
        })?;
    if chain::tip(git)?.is_none() {
        if !serving.is_empty() {
            tracing::error!(
                repo = %repo,
                records = serving.len(),
                "Social records exist on a repository whose chain was never enabled, so they stay off the atproto surface"
            );
        }
        return Ok(Reconciled { commits: 0 });
    }
    let mut emit = crate::firehose::FirehoseEmit::new(&state.firehose, repo, now);
    let chunks = futures::executor::block_on(chain::sync(
        git,
        repo,
        &knot_cobs::social_collections(),
        &records,
        signer,
        &mut emit,
        now,
    ))?;
    emit.finish()?;
    Ok(Reconciled {
        commits: chunks.len(),
    })
}

enum Doing<'a> {
    Open {
        body: &'a RecordBody,
    },
    Edit {
        object: CobId,
        from: RecordCid,
        body: &'a RecordBody,
    },
    Erase {
        object: CobId,
        from: RecordCid,
    },
}

pub(crate) struct Session {
    pub(crate) actor: AccountDid,
    pub(crate) repo: RepoDid,
    permission: ContributionPermission,
    pub(crate) now: UnixSeconds,
}

impl Session {
    pub(crate) fn permission(&self) -> ContributionPermission {
        self.permission
    }

    pub(crate) fn require_contribution(self, act: &'static str) -> Result<Contributor, XrpcError> {
        match self.permission.contributes() {
            Decision::Allow => Ok(Contributor { session: self }),
            Decision::Deny => Err(XrpcError::forbidden(format!(
                "`{act}` belong to contributors this repo's policy allows, and it leaves \
                 you out; {COLLABORATE_REMEDY}"
            ))),
        }
    }
}

pub(crate) struct Contributor {
    pub(crate) session: Session,
}

pub(crate) async fn session<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
) -> Result<Session, XrpcError> {
    let actor = state
        .authenticate_write_for_repo(headers, method, &repo)
        .await?;
    let permission = permission(state, &actor, &repo).await?;
    Ok(Session {
        actor,
        repo,
        permission,
        now: state.now(),
    })
}

async fn on_repo<H, C, T, F>(
    state: &Arc<XrpcState<H, C>>,
    session: Session,
    work: F,
) -> Result<Response, XrpcError>
where
    H: HttpTransport,
    C: Clock,
    T: Serialize + Send + 'static,
    F: FnOnce(&Ledger<'_, H, C>, &WriteContext<'_>) -> Result<T, XrpcError> + Send + 'static,
{
    let signer = state.secrets.signer(&state.knot_did)?;
    let state = Arc::clone(state);
    let Session {
        actor,
        repo,
        permission,
        now,
    } = session;
    run_blocking(move || {
        let _guard = state.cob_locks.repo(&repo);
        let _guard = state.index.guard_social(&repo)?;
        let git = state.layout.open(&repo)?;
        let ledger = Ledger {
            state: &state,
            git: &git,
            repo: &repo,
            signer: &signer,
            now,
        };
        let cx = WriteContext::new(&actor, &repo, permission);
        work(&ledger, &cx)
    })
    .await
    .map(|written| Json(written).into_response())
}

pub(crate) async fn create_record<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let CreateRecordInput {
        repo,
        collection,
        rkey,
        record,
    } = decode::<CreateRecordInput>(&body)?;
    if rkey.is_some()
        && [
            issue_state_collection(),
            issue_collection(),
            comment_collection(),
            reaction_collection(),
            label_op_collection(),
            pull_collection(),
            pull_status_collection(),
        ]
        .contains(&collection)
    {
        return Err(XrpcError::invalid_request(format!(
            "this knot mints the record key for {collection}; please leave rkey out"
        )));
    }
    if collection == issue_state_collection() {
        state_open(&state, &headers, &method, repo, record).await
    } else if collection == issue_collection() {
        issue_open(&state, &headers, &method, repo, record).await
    } else if collection == comment_collection() {
        comment_open(&state, &headers, &method, repo, record).await
    } else if collection == reaction_collection() {
        reaction_open(&state, &headers, &method, repo, record).await
    } else if collection == label_def_collection() {
        label_def_open(&state, &headers, &method, repo, rkey, record).await
    } else if collection == label_op_collection() {
        label_op_open(&state, &headers, &method, repo, record).await
    } else if collection == pull_collection() {
        pull_open(&state, &headers, &method, repo, record).await
    } else if collection == pull_status_collection() {
        pull_status_open(&state, &headers, &method, repo, record).await
    } else {
        Err(rejected_collection(&collection))
    }
}

async fn open<B, H, C, F>(
    state: &Arc<XrpcState<H, C>>,
    session: Session,
    collection: RecordCollection,
    parent: Option<RecordAddress>,
    record: RecordBody,
    body: B,
    admit: F,
) -> Result<Response, XrpcError>
where
    B: SocialBody + Send + 'static,
    H: HttpTransport,
    C: Clock,
    F: FnOnce(&Ledger<'_, H, C>, &WriteContext<'_>) -> Result<Option<Written>, XrpcError>
        + Send
        + 'static,
{
    open_at(
        state,
        session,
        RecordAddress::new(collection.clone(), state.rkeys.mint()),
        parent,
        record,
        body,
        admit,
    )
    .await
}

async fn open_at<B, H, C, F>(
    state: &Arc<XrpcState<H, C>>,
    session: Session,
    address: RecordAddress,
    parent: Option<RecordAddress>,
    record: RecordBody,
    body: B,
    admit: F,
) -> Result<Response, XrpcError>
where
    B: SocialBody + Send + 'static,
    H: HttpTransport,
    C: Clock,
    F: FnOnce(&Ledger<'_, H, C>, &WriteContext<'_>) -> Result<Option<Written>, XrpcError>
        + Send
        + 'static,
{
    let produces = record.cid();
    let collection = address.collection().clone();
    on_repo(state, session, move |ledger, cx| {
        if let Some(answered) = admit(ledger, cx)? {
            return Ok(answered);
        }

        let change = SocialChange::Open {
            creation: Creation {
                address: address.clone(),
                author: cx.actor().clone(),
                number: next_number(ledger.state, ledger.repo, &collection)?,
                parent,
                created_at: ledger.now,
                produces,
            },
            body,
        };
        let (_, _, head) = ledger.write(cx, &address, change, Doing::Open { body: &record })?;
        Ok(wrote(ledger.repo, &address, produces, &head))
    })
    .await
}

async fn issue_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = issue_collection();
    let (prose, blobs) = typed::<IssueDraft>(record, &collection)?.parse(&repo, &collection)?;
    let session = crate::blobs::session_admitting(
        state,
        headers,
        method,
        repo,
        blobs.as_deref().unwrap_or(&[]),
    )
    .await?;
    let record = IssueRecord::new(
        session.repo.clone(),
        prose,
        blobs,
        session.now,
        session.actor.clone(),
    )?
    .body()?;
    open(state, session, collection, None, record, Issue, |_, _| {
        Ok(None)
    })
    .await
}

async fn comment_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = comment_collection();
    let draft = typed::<CommentDraft>(record, &collection)?.parse(&repo)?;
    let session =
        crate::blobs::session_admitting(state, headers, method, repo, draft.markup.attachments())
            .await?;
    let subject = draft.subject.clone();
    let reply = draft.reply_to.clone();
    let round = draft.round;
    let record = CommentRecord::new(
        session.repo.clone(),
        draft.subject,
        draft.markup,
        draft.reply_to,
        round,
        session.now,
        session.actor.clone(),
    )?
    .body()?;
    let body = Comment {
        subject: subject.cid(),
        reply: reply.clone(),
        round,
    };
    open(
        state,
        session,
        comment_collection(),
        Some(subject.address().clone()),
        record,
        body,
        move |ledger, _cx| {
            standing_version(ledger, &subject, "subject")?;
            round_within(ledger, &subject, round)?;
            reply
                .as_ref()
                .map(|reply| standing_version(ledger, reply, "reply"))
                .transpose()?;
            Ok(None)
        },
    )
    .await
}

fn round_within<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    subject: &CommentRef,
    round: Option<PullRoundIdx>,
) -> Result<(), XrpcError> {
    let Some(index) = round else {
        return Ok(());
    };
    let address = subject.address();
    let rounds = standing_pull(ledger, address)?.versions().len() as u32;
    if index.get() >= rounds {
        return Err(XrpcError::invalid_request(format!(
            "the pull at {} has {rounds} submission rounds, and pullRoundIdx {} is past them",
            address.at_uri(ledger.repo),
            index.get(),
        )));
    }
    Ok(())
}

fn standing_version<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    reference: &CommentRef,
    what: &'static str,
) -> Result<(), XrpcError> {
    let serving = live_record_at(ledger, reference.address())?
        .version()
        .ok_or_else(|| XrpcError::internal(format!("The current {what} is missing its version")))?;
    if serving != reference.cid() {
        return Err(XrpcError::invalid_request(format!(
            "The {what}'s strongRef CID is {}, but the record at {} now has version {serving}",
            reference.cid(),
            reference.address().at_uri(ledger.repo),
        )));
    }
    Ok(())
}

async fn reaction_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let (subject, reaction) =
        typed::<ReactionDraft>(record, &reaction_collection())?.parse(&repo)?;
    let session = session(state, headers, method, repo).await?;
    let record = ReactionRecord::new(
        session.repo.clone(),
        subject.clone(),
        reaction,
        session.now,
        session.actor.clone(),
    )?
    .body()?;
    open(
        state,
        session,
        reaction_collection(),
        Some(subject.clone()),
        record,
        Reaction { kind: reaction },
        move |ledger, cx| {
            live_record_at(ledger, &subject)?;
            if !cx.permission().contributes().is_allowed() {
                return Ok(None);
            }
            if let Some(object) = ready(
                ledger.state.index.social_live_reaction(
                    ledger.repo,
                    &subject,
                    cx.actor(),
                    reaction,
                ),
                "social",
            )? {
                let address = ready(
                    ledger.state.index.social_address_of(ledger.repo, object),
                    "social",
                )?
                .ok_or_else(|| {
                    XrpcError::internal("The matching reaction is missing its address")
                })?;
                let version = live_record_at(ledger, &address)?.version().ok_or_else(|| {
                    XrpcError::internal("The matching reaction should have a version and doesn't")
                })?;
                return Ok(Some(wrote(ledger.repo, &address, version, &ledger.head()?)));
            }
            Ok(None)
        },
    )
    .await
}
fn noun_of(collection: &RecordCollection) -> &'static str {
    match collection.as_str() {
        knot_record::issue::ISSUE_COLLECTION => "issue",
        knot_record::comment::COMMENT_COLLECTION => "comment",
        knot_record::reaction::REACTION_COLLECTION => "reaction",
        knot_record::label::LABEL_DEF_COLLECTION => "label def",
        knot_record::label::LABEL_OP_COLLECTION => "label op",
        knot_record::pull::PULL_COLLECTION => "pull",
        knot_record::pull::PULL_STATUS_COLLECTION => "pull status",
        _ => "record",
    }
}
fn standing<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
) -> Result<(CobId, SocialObject), XrpcError> {
    let object = object_at(ledger.state, ledger.repo, address)?;
    let live = serving_object(ledger, address, object)?
        .ok_or_else(|| deleted(ledger, address, XrpcError::not_found))?;
    Ok((object, live))
}

fn describe(reply: Option<&CommentRef>, repo: &RepoDid) -> String {
    reply.map_or_else(
        || "without a reply".to_string(),
        |reply| format!("{} at {}", reply.cid(), reply.address().at_uri(repo)),
    )
}

fn live_record_at<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
) -> Result<SocialObject, XrpcError> {
    let object = ready(
        ledger.state.index.social_object_at(ledger.repo, address),
        "social",
    )?
    .ok_or_else(|| {
        XrpcError::invalid_request(format!(
            "{} isn't a record on this knot",
            address.at_uri(ledger.repo)
        ))
    })?;
    serving_object(ledger, address, object)?
        .ok_or_else(|| deleted(ledger, address, XrpcError::invalid_request))
}

fn deleted<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
    fail: fn(String) -> XrpcError,
) -> XrpcError {
    fail(format!(
        "{} at {} was deleted",
        noun_of(address.collection()),
        address.at_uri(ledger.repo)
    ))
}

fn serving_object<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
    object: CobId,
) -> Result<Option<SocialObject>, XrpcError> {
    Ok(materialized(ledger, address, object)?
        .0
        .object()
        .filter(|live| !live.is_erased())
        .cloned())
}

fn materialized<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
    object: CobId,
) -> Result<(knot_cobs::SocialState, ChangeId), XrpcError> {
    folded_at(ledger.git, address, object)
}

fn folded_at(
    git: &Repo,
    address: &RecordAddress,
    object: CobId,
) -> Result<(knot_cobs::SocialState, ChangeId), XrpcError> {
    let type_name = TypeName::new(address.collection().as_str())
        .expect("Record collection is a valid type name");
    knot_cobs::social_state(&CobStore::new(git), &type_name, object)
        .map_err(XrpcError::from)?
        .ok_or_else(|| {
            XrpcError::internal(format!(
                "this knot didn't register a builder for {type_name}"
            ))
        })
}

fn opened_comment<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    object: CobId,
) -> Result<Comment, XrpcError> {
    let type_name = TypeName::new(knot_record::comment::COMMENT_COLLECTION)
        .expect("Comment collection is a valid type name");
    let root = CobStore::new(ledger.git)
        .changes_of(&type_name, object, knot_cob::HistoryModel::Convergent, None)?
        .changes
        .into_iter()
        .next()
        .ok_or_else(|| XrpcError::internal("A comment object's root change went missing"))?;
    match CommentChange::decode(root.payload()) {
        Ok(SocialChange::Open { body, .. }) => Ok(body),
        Ok(_) => Err(XrpcError::internal(
            "A comment object's root change isn't the change that created it",
        )),
        Err(error) => Err(XrpcError::internal(error.to_string())),
    }
}
pub(crate) async fn put_record<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let PutRecordInput { swap, record } = decode::<PutRecordInput>(&body)?;
    let SwapInput { collection, .. } = &swap;
    match collection.as_str() {
        knot_record::issue::ISSUE_STATE_COLLECTION => Err(XrpcError::invalid_request(
            "A state transition is created, never edited",
        )),
        knot_record::reaction::REACTION_COLLECTION => Err(XrpcError::invalid_request(
            "createRecord makes a reaction and deleteRecord removes it; a reaction is never edited",
        )),
        knot_record::label::LABEL_OP_COLLECTION => Err(XrpcError::invalid_request(
            "createRecord writes a label op and deleteRecord retracts the label op; putRecord \
             can't edit label ops, and the current label set is the fold of the ops that stand",
        )),
        knot_record::pull::PULL_STATUS_COLLECTION => Err(XrpcError::invalid_request(
            "putRecord can't edit a pull status; the merged status comes from the merge endpoint",
        )),
        knot_record::issue::ISSUE_COLLECTION => {
            issue_put(&state, &headers, &method, swap, record).await
        }
        knot_record::comment::COMMENT_COLLECTION => {
            comment_put(&state, &headers, &method, swap, record).await
        }
        knot_record::label::LABEL_DEF_COLLECTION => {
            label_def_put(&state, &headers, &method, swap, record).await
        }
        knot_record::pull::PULL_COLLECTION => {
            pull_put(&state, &headers, &method, swap, record).await
        }
        _ => Err(rejected_collection(&swap.collection)),
    }
}

async fn issue_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let (repo, rkey, from) = swap.edit_of(&issue_collection())?;
    let collection = issue_collection();
    let (prose, blobs) = typed::<IssueDraft>(record, &collection)?.parse(&repo, &collection)?;
    let session = crate::blobs::session_admitting(
        state,
        headers,
        method,
        repo,
        blobs.as_deref().unwrap_or(&[]),
    )
    .await?;
    let address = RecordAddress::new(collection, rkey);
    on_repo(state, session, move |ledger, cx| {
        let (object, live) = standing(ledger, &address)?;
        let record = IssueRecord::new(
            ledger.repo.clone(),
            prose,
            blobs,
            live.created_at(),
            cx.actor().clone(),
        )?
        .body()?;
        let produces = record.cid();
        if live.version() == Some(produces) && from == produces {
            return Ok(wrote(ledger.repo, &address, produces, &ledger.head()?));
        }
        let change: IssueChange = SocialChange::Edit {
            editing: Editing {
                author: cx.actor().clone(),
                from,
                produces,
                edited_at: ledger.now,
            },
            body: Issue,
        };
        let (_, _, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        Ok(wrote(ledger.repo, &address, produces, &head))
    })
    .await
}

async fn comment_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let (repo, rkey, from) = swap.edit_of(&comment_collection())?;
    let collection = comment_collection();
    let draft = typed::<CommentDraft>(record, &collection)?.parse(&repo)?;
    let session =
        crate::blobs::session_admitting(state, headers, method, repo, draft.markup.attachments())
            .await?;
    let address = RecordAddress::new(collection, rkey);
    on_repo(state, session, move |ledger, cx| {
        let (object, live) = standing(ledger, &address)?;
        if live.parent() != Some(draft.subject.address()) {
            let opened_on = live.parent().map_or_else(
                || "wasn't created on a subject".to_string(),
                |parent| format!("was created on {}", parent.at_uri(ledger.repo)),
            );
            return Err(XrpcError::invalid_request(format!(
                "a comment's subject is set at creation: {} {}, and the edit's subject is {}",
                address.at_uri(ledger.repo),
                opened_on,
                draft.subject.address().at_uri(ledger.repo),
            )));
        }
        let opened = opened_comment(ledger, object)?;
        if opened.subject != draft.subject.cid() {
            return Err(XrpcError::invalid_request(format!(
                "the edit's subject is {}, but this comment was created on {}; subject is set \
                 at creation",
                draft.subject.cid(),
                opened.subject,
            )));
        }
        if opened.reply != draft.reply_to {
            return Err(XrpcError::invalid_request(format!(
                "reply is set at creation: the comment was created {}, the edit's reply is {}",
                describe(opened.reply.as_ref(), ledger.repo),
                describe(draft.reply_to.as_ref(), ledger.repo),
            )));
        }
        if opened.round != draft.round {
            return Err(XrpcError::invalid_request(format!(
                "pullRoundIdx is set at creation: the comment was created with {}, and the \
                 edit's pullRoundIdx is {}",
                opened
                    .round
                    .map_or_else(|| "none".to_string(), |index| index.get().to_string()),
                draft
                    .round
                    .map_or_else(|| "none".to_string(), |index| index.get().to_string()),
            )));
        }
        let record = CommentRecord::new(
            ledger.repo.clone(),
            draft.subject,
            draft.markup,
            draft.reply_to,
            opened.round,
            live.created_at(),
            cx.actor().clone(),
        )?
        .body()?;
        let produces = record.cid();
        let change: knot_cobs::CommentChange = SocialChange::Edit {
            editing: Editing {
                author: cx.actor().clone(),
                from,
                produces,
                edited_at: ledger.now,
            },
            body: opened,
        };
        let (_, _, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        Ok(wrote(ledger.repo, &address, produces, &head))
    })
    .await
}

pub(crate) async fn delete_record<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let swap = decode::<SwapInput>(&body)?;
    let SwapInput { collection, .. } = &swap;
    match collection.as_str() {
        knot_record::issue::ISSUE_STATE_COLLECTION => Err(XrpcError::invalid_request(
            "a state transition is created, never erased; erasing the issue erases the history",
        )),
        knot_record::pull::PULL_STATUS_COLLECTION => Err(XrpcError::invalid_request(
            "deleteRecord won't erase a pull status; erasing the pull erases the history",
        )),
        knot_record::issue::ISSUE_COLLECTION => {
            erase_of::<Issue, H, C>(&state, &headers, &method, swap).await
        }
        knot_record::comment::COMMENT_COLLECTION => {
            erase_of::<Comment, H, C>(&state, &headers, &method, swap).await
        }
        knot_record::reaction::REACTION_COLLECTION => {
            erase_of::<Reaction, H, C>(&state, &headers, &method, swap).await
        }
        knot_record::label::LABEL_DEF_COLLECTION => {
            erase_of::<LabelDef, H, C>(&state, &headers, &method, swap).await
        }
        knot_record::label::LABEL_OP_COLLECTION => {
            erase_of::<LabelOp, H, C>(&state, &headers, &method, swap).await
        }
        knot_record::pull::PULL_COLLECTION => pull_erase(&state, &headers, &method, swap).await,
        _ => Err(rejected_collection(&swap.collection)),
    }
}

async fn erase_of<B, H, C>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
) -> Result<Response, XrpcError>
where
    B: SocialBody + Send + 'static,
    H: HttpTransport,
    C: Clock,
{
    let collection = SocialCob::<B>::collection();
    let (repo, rkey, from) = swap.edit_of(&collection)?;
    let address = RecordAddress::new(collection, rkey);
    let session = session(state, headers, method, repo).await?;
    on_repo(state, session, move |ledger, cx| {
        let (object, _) = standing(ledger, &address)?;
        let change: SocialChange<B> = SocialChange::Erase {
            erasure: Erasure {
                author: cx.actor().clone(),
                from,
                erased_at: ledger.now,
            },
        };
        let (_, _, head) = ledger.write(cx, &address, change, Doing::Erase { object, from })?;
        Ok(Deleted { commit: head })
    })
    .await
}

fn latest_transition<H: HttpTransport, C: Clock, B: SocialBody>(
    ledger: &Ledger<'_, H, C>,
    parent: &RecordAddress,
) -> Result<Option<(B, AccountDid)>, XrpcError> {
    let latest = ready(
        ledger.state.index.social_latest_child(
            ledger.repo,
            parent,
            &knot_cobs::SocialCob::<B>::collection(),
        ),
        "social",
    )?;
    latest
        .as_ref()
        .map(|at| {
            ready(
                ledger.state.index.social_object_at(ledger.repo, at),
                "social",
            )?
            .ok_or_else(|| XrpcError::internal("The latest transition has its object"))
            .and_then(|object| {
                let root = CobStore::new(ledger.git)
                    .changes_since::<SocialCob<B>>(object, None)?
                    .changes
                    .into_iter()
                    .next()
                    .ok_or_else(|| {
                        XrpcError::internal("A transition object has its root change")
                    })?;
                match <SocialChange<B> as ChangePayload>::decode(root.payload())
                    .map_err(CobError::from)?
                {
                    SocialChange::Open { creation, body } => Ok((body, creation.author)),
                    SocialChange::Edit { .. } | SocialChange::Erase { .. } => Err(
                        XrpcError::internal("A transition object opens with a transition"),
                    ),
                }
            })
        })
        .transpose()
}

fn state_of<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    parent: &RecordAddress,
) -> Result<IssueState, XrpcError> {
    latest_transition::<H, C, Transition>(ledger, parent)
        .map(|found| found.map_or(IssueState::Open, |(body, _)| body.state))
}

async fn state_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = issue_state_collection();
    let draft: StateDraft = typed(record, &collection)?;
    kind_matches(draft.kind.as_ref(), &collection)?;
    let Target {
        repo: parent_repo,
        address: parent,
    } = target(&draft.issue, &issue_collection())?;
    if parent_repo != repo {
        return Err(XrpcError::invalid_request(format!(
            "the issue's repo is {parent_repo}, and the write is for {repo}"
        )));
    }
    let session = session(state, headers, method, repo).await?;
    let record = IssueStateRecord::new(
        session.repo.clone(),
        parent.clone(),
        draft.state,
        session.now,
        session.actor.clone(),
    )?
    .body()?;
    let wanted = draft.state;
    let issue = parent.at_uri(&session.repo);
    open(
        state,
        session,
        issue_state_collection(),
        Some(parent.clone()),
        record,
        Transition { state: wanted },
        move |ledger, cx| {
            let (_, live) = standing(ledger, &parent)?;
            if live.author() != cx.actor() && !cx.permission().moderates().is_allowed() {
                return Err(XrpcError::forbidden(NOT_STATE_AUTHORITY));
            }
            if state_of(ledger, &parent)? == wanted {
                return Err(XrpcError::conflict(format!(
                    "issue at {issue} is already {wanted}"
                )));
            }
            Ok(None)
        },
    )
    .await
}

const NOT_PULL_STATUS_AUTHORITY: &str =
    "Status changes belong to the pull's author or a maintainer";

const NOT_APPEND_ONLY: &str =
    "versions only append, and this edit drops or rewrites standing versions";

fn stamped_versions(
    pairs: &[PullVersions],
    now: UnixSeconds,
) -> Result<Vec<PullVersion>, XrpcError> {
    pairs
        .iter()
        .copied()
        .map(|pair| PullVersion::stamped(pair, now))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| XrpcError::internal(error.to_string()))
}

fn pull_body(
    repo: &RepoDid,
    draft: &ParsedPull,
    dependent: Option<AtUri<String>>,
    versions: Vec<PullVersion>,
    created_at: UnixSeconds,
    editor: &AccountDid,
) -> Result<RecordBody, XrpcError> {
    Ok(PullRecord::new(
        repo.clone(),
        draft.prose.clone(),
        draft.target.clone(),
        draft.source.clone(),
        dependent,
        versions,
        draft.attachments.clone(),
        created_at,
        editor.clone(),
    )?
    .body()?)
}

fn pinned(
    ledger: &Ledger<'_, impl HttpTransport, impl Clock>,
    address: &RecordAddress,
    versions: &[PullVersions],
    stage: &'static str,
) {
    if let Err(error) = pin(ledger, address, versions) {
        tracing::warn!(
            repo = %ledger.repo,
            %error,
            "A pull's keep refs wouldn't write {stage}; the boot pass retries them"
        );
    }
}

fn held(
    ledger: &Ledger<'_, impl HttpTransport, impl Clock>,
    pair: PullVersions,
) -> Result<(), XrpcError> {
    [(pair.base, "base"), (pair.head, "head")]
        .into_iter()
        .try_for_each(|(oid, what)| {
            ledger.git.find_commit(oid).map(|_| ()).map_err(|_| {
                XrpcError::invalid_request(format!(
                    "the version's {what} {oid} isn't a commit in this repository"
                ))
            })
        })?;
    if ledger
        .git
        .merge_base(pair.base, pair.head)
        .map_err(XrpcError::from)?
        != Some(pair.base)
    {
        return Err(XrpcError::invalid_request(format!(
            "a version is the range {}..{}, and its base isn't an ancestor of its head",
            pair.base, pair.head,
        )));
    }
    Ok(())
}

fn pin(
    ledger: &Ledger<'_, impl HttpTransport, impl Clock>,
    address: &RecordAddress,
    versions: &[PullVersions],
) -> Result<(), XrpcError> {
    versions.iter().try_for_each(|pair| {
        [pair.base, pair.head].into_iter().try_for_each(|commit| {
            let name = crate::git::keep_ref(ledger.repo.as_str(), address, commit)?;
            if ledger
                .git
                .find_ref(&name)?
                .is_some_and(|pinned| pinned == commit)
            {
                return Ok(());
            }
            ledger
                .git
                .set_reference(&name, commit)
                .map_err(XrpcError::from)
        })
    })
}

fn serving_dependent<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    dependency: &RecordAddress,
) -> Result<Option<RecordAddress>, XrpcError> {
    let children = ready(
        ledger
            .state
            .index
            .social_children_of(ledger.repo, dependency),
        "social",
    )?;
    children.iter().try_fold(None, |standing, object| {
        let address = ready(
            ledger.state.index.social_address_of(ledger.repo, *object),
            "social",
        )?;
        Ok(match address {
            Some(found) if found.collection() == &pull_collection() => {
                match serving_object(ledger, &found, *object)? {
                    Some(_) => Some(found),
                    None => standing,
                }
            }
            _ => standing,
        })
    })
}

fn standing_pull<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
) -> Result<knot_record::pull::StandingPull, XrpcError> {
    let tip = chain::tip(ledger.git)?
        .ok_or_else(|| XrpcError::internal("a repository with a live pull has its chain tip"))?;
    let tree = chain::load_tree(ledger.git, &tip);
    let store = knot_record::blocks::GitBlocks::at(ledger.git, tip.blocks);
    let bytes = futures::executor::block_on(async {
        let cid = tree
            .get(address.mst_key().as_str())
            .await
            .map_err(|error| XrpcError::internal(error.to_string()))?
            .ok_or_else(|| {
                XrpcError::internal("a pull that passed its liveness check has a serving leaf")
            })?;
        store
            .get(&cid)
            .await
            .map_err(|error| XrpcError::internal(error.to_string()))?
            .ok_or_else(|| XrpcError::internal("a serving pull's block is missing"))
    })?;
    knot_record::pull::StandingPull::decode(bytes.as_ref())
        .map_err(|error| XrpcError::internal(error.to_string()))
}

async fn pull_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = pull_collection();
    let draft = typed::<PullDraft>(record, &collection)?.parse(&repo)?;
    let session =
        crate::blobs::session_admitting(state, headers, method, repo, draft.attachments()).await?;
    let Session {
        ref repo,
        now,
        ref actor,
        ..
    } = session;
    let dependent_uri = draft
        .dependent_on
        .as_ref()
        .map(|dependency| dependency.at_uri(repo));
    let record = pull_body(
        repo,
        &draft,
        dependent_uri,
        stamped_versions(&draft.versions, now)?,
        now,
        actor,
    )?;
    let address = RecordAddress::new(collection.clone(), state.rkeys.mint());
    open_at(
        state,
        session,
        address.clone(),
        draft.dependent_on.clone(),
        record,
        knot_cobs::Pull {
            target: draft.target.clone(),
            source: draft.source.clone(),
            versions: draft.versions.clone(),
        },
        move |ledger, _cx| {
            if ledger.git.find_ref(&draft.target.head_ref())?.is_none() {
                return Err(XrpcError::invalid_request(format!(
                    "a pull opens onto a branch in this repository, and {} isn't one of them",
                    draft.target,
                )));
            }
            if let Some(dependency) = &draft.dependent_on {
                live_record_at(ledger, dependency)?;
                if serving_dependent(ledger, dependency)?.is_some() {
                    return Err(XrpcError::invalid_request(format!(
                        "another pull already depends on {}, and this knot allows a pull only \
                         one dependent",
                        dependency.at_uri(ledger.repo),
                    )));
                }
            }
            draft
                .versions
                .iter()
                .copied()
                .try_for_each(|pair| held(ledger, pair))?;
            pinned(ledger, &address, &draft.versions, "after the open");
            Ok(None)
        },
    )
    .await
}

async fn pull_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let (repo, rkey, from) = swap.edit_of(&pull_collection())?;
    let collection = pull_collection();
    let draft = typed::<PullDraft>(record, &collection)?.parse(&repo)?;
    let address = RecordAddress::new(collection, rkey);
    let session =
        crate::blobs::session_admitting(state, headers, method, repo, draft.attachments()).await?;
    on_repo(state, session, move |ledger, cx| {
        let (object, live) = standing(ledger, &address)?;
        let opened = standing_pull(ledger, &address)?;
        let uri = address.at_uri(ledger.repo);
        if draft.target != *opened.target() {
            return Err(XrpcError::invalid_request(format!(
                "a pull's target is set at creation: {uri} was opened onto {}, and the edit's \
                 target is {}",
                opened.target(),
                draft.target,
            )));
        }
        if draft.source.as_ref() != opened.source() {
            let named = |source: Option<&PullSource>| {
                source.map_or_else(
                    || "no source".to_string(),
                    |source| source.branch.to_string(),
                )
            };
            return Err(XrpcError::invalid_request(format!(
                "a pull's source is set at creation: {uri} was opened from {}, and the edit's \
                 source is {}",
                named(opened.source()),
                named(draft.source.as_ref()),
            )));
        }
        if draft.dependent_on != live.parent().cloned() {
            let named = |dependency: Option<&RecordAddress>| {
                dependency.map_or_else(
                    || "no dependency".to_string(),
                    |dependency| dependency.at_uri(ledger.repo).to_string(),
                )
            };
            return Err(XrpcError::invalid_request(format!(
                "dependentOn is set at creation: {uri} was opened depending on {}, and the edit \
                 names {}; close this pull and open another to restack it",
                named(live.parent()),
                named(draft.dependent_on.as_ref()),
            )));
        }
        let standing = opened.pairs();
        if draft.versions.len() < standing.len() || draft.versions[..standing.len()] != standing[..]
        {
            return Err(XrpcError::invalid_request(NOT_APPEND_ONLY));
        }
        let (kept, fresh) = draft.versions.split_at(standing.len());
        fresh
            .iter()
            .copied()
            .try_for_each(|pair| held(ledger, pair))?;
        if let Some(duplicate) = fresh.iter().find(|pair| kept.contains(pair)) {
            return Err(XrpcError::invalid_request(format!(
                "the appended version {{base: {}, head: {}}} repeats a version already on {uri}; \
                 a resubmission has a new head",
                duplicate.base, duplicate.head,
            )));
        }
        let mut versions = opened.versions().to_vec();
        versions.extend(stamped_versions(fresh, ledger.now)?);
        let dependent_uri = live.parent().map(|parent| parent.at_uri(ledger.repo));
        let record = pull_body(
            ledger.repo,
            &draft,
            dependent_uri,
            versions,
            live.created_at(),
            cx.actor(),
        )?;
        let produces = record.cid();
        if live.version() == Some(produces) && from == produces {
            return Ok(wrote(ledger.repo, &address, produces, &ledger.head()?));
        }
        let change: PullChange = SocialChange::Edit {
            editing: Editing {
                author: cx.actor().clone(),
                from,
                produces,
                edited_at: ledger.now,
            },
            body: knot_cobs::Pull {
                target: opened.target().clone(),
                source: opened.source().cloned(),
                versions: draft.versions.clone(),
            },
        };
        let (_, _, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        pinned(ledger, &address, &draft.versions, "after the append");
        Ok(wrote(ledger.repo, &address, produces, &head))
    })
    .await
}

async fn pull_erase<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
) -> Result<Response, XrpcError> {
    let collection = pull_collection();
    let (repo, rkey, from) = swap.edit_of(&collection)?;
    let address = RecordAddress::new(collection, rkey);
    let session = session(state, headers, method, repo).await?;
    on_repo(state, session, move |ledger, cx| {
        if let Some(dependent) = serving_dependent(ledger, &address)? {
            return Err(XrpcError::invalid_request(format!(
                "{} has a pull depending on it at {}; erase the dependent first",
                address.at_uri(ledger.repo),
                dependent.at_uri(ledger.repo),
            )));
        }
        let (object, _) = standing(ledger, &address)?;
        let change: PullChange = SocialChange::Erase {
            erasure: Erasure {
                author: cx.actor().clone(),
                from,
                erased_at: ledger.now,
            },
        };
        let (_, _, head) = ledger.write(cx, &address, change, Doing::Erase { object, from })?;
        Ok(Deleted { commit: head })
    })
    .await
}

fn status_of<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    parent: &RecordAddress,
) -> Result<(PullStatus, Option<AccountDid>), XrpcError> {
    latest_transition::<H, C, StatusTransition>(ledger, parent).map(|found| {
        found.map_or((PullStatus::Open, None), |(body, author)| {
            (body.status, Some(author))
        })
    })
}

async fn pull_status_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = pull_status_collection();
    let draft: StatusDraft = typed(record, &collection)?;
    kind_matches(draft.kind.as_ref(), &collection)?;
    let wanted = PullStatus::open_or_closed(&draft.status).ok_or_else(|| {
        XrpcError::invalid_request(if draft.status == PullStatus::MERGED_TOKEN {
            "the merged status comes from the merge endpoint, which also moves the branch; write \
             open or closed here"
                .to_string()
        } else {
            format!(
                "a pull status is one of the open and closed tokens, and {} isn't",
                draft.status,
            )
        })
    })?;
    let Target {
        repo: parent_repo,
        address: parent,
    } = target(&draft.pull, &pull_collection())?;
    if parent_repo != repo {
        return Err(XrpcError::invalid_request(format!(
            "the pull's repo is {parent_repo}, and the write is for {repo}"
        )));
    }
    let session = session(state, headers, method, repo).await?;
    let record = PullStatusRecord::new(
        session.repo.clone(),
        parent.clone(),
        wanted.clone(),
        session.now,
        session.actor.clone(),
    )?
    .body()?;
    let pull = parent.at_uri(&session.repo);
    let standing_token = wanted.token();
    open(
        state,
        session,
        pull_status_collection(),
        Some(parent.clone()),
        record,
        StatusTransition { status: wanted },
        move |ledger, cx| {
            let (_, live) = standing(ledger, &parent)?;
            if live.author() != cx.actor() && !cx.permission().moderates().is_allowed() {
                return Err(XrpcError::forbidden(NOT_PULL_STATUS_AUTHORITY));
            }
            let (stands, _) = status_of(ledger, &parent)?;
            if let PullStatus::Merged(_) = stands {
                return Err(XrpcError::conflict(format!(
                    "pull at {pull} is merged, and a merged pull doesn't transition; open \
                     another pull to keep working past it",
                )));
            }
            if stands.token() == standing_token {
                return Err(XrpcError::conflict(format!(
                    "pull at {pull} is already {standing_token}",
                )));
            }
            Ok(None)
        },
    )
    .await
}

const NOT_LABEL_AUTHORITY: &str = "label defs belong to the repository's owner alone";

const NOT_TRIAGE_AUTHORITY: &str = "labels belong to the repository's owner and collaborators";

const TRIAGE_REMEDY: &str = "ask the repository owner to add you as a collaborator";

fn label_denial(opening: Opening, permission: ContributionPermission) -> XrpcError {
    match (opening, permission.moderates().is_allowed()) {
        (Opening::Ownership, _) => XrpcError::forbidden(NOT_LABEL_AUTHORITY),
        (Opening::Triage, true) => XrpcError::forbidden(NOT_TRIAGE_AUTHORITY),
        (Opening::Triage, false) => {
            XrpcError::forbidden(format!("{NOT_TRIAGE_AUTHORITY}. {TRIAGE_REMEDY}"))
        }
        (Opening::Contribution | Opening::Moderation, _) => {
            XrpcError::internal("A label denial arrived under an opening without label rules")
        }
    }
}

fn require_label_permission(
    opening: Opening,
    permission: ContributionPermission,
) -> Result<(), XrpcError> {
    if opening.decide(permission).is_allowed() {
        Ok(())
    } else {
        Err(label_denial(opening, permission))
    }
}

fn append_denial(opening: Opening, verb: &str, collection: &RecordCollection) -> XrpcError {
    match opening {
        Opening::Ownership => XrpcError::forbidden(NOT_LABEL_AUTHORITY),
        _ => XrpcError::forbidden(format!(
            "Sorry, only the author or a moderator can {verb} this {}",
            noun_of(collection)
        )),
    }
}

async fn label_def_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    rkey: Option<RecordRkey>,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = label_def_collection();
    let slug = rkey
        .and_then(|rkey| rkey.as_label_key().cloned())
        .ok_or_else(|| {
            XrpcError::invalid_request(
                "a label def's record key is the slug the owner chooses; send that slug \
                 as the rkey, and a minted TID is refused",
            )
        })?;
    let def = parsed_def(record)?;
    let session = session(state, headers, method, repo).await?;
    require_label_permission(Opening::Ownership, session.permission)?;
    let record = LabelDefRecord::new(def, session.now, session.actor.clone())?.body()?;
    let address = RecordAddress::new(collection, RecordRkey::composed(slug));
    open_at(
        state,
        session,
        address.clone(),
        None,
        record,
        LabelDef,
        move |ledger, _| match object_at(ledger.state, ledger.repo, &address) {
            Ok(object) => match serving_object(ledger, &address, object) {
                Ok(Some(_)) => Err(XrpcError::conflict(format!(
                    "a label def already stands at {}",
                    address.at_uri(ledger.repo)
                ))),
                Ok(None) => Err(XrpcError::conflict(format!(
                    "a label def was erased at {}, and an erased def's slug stays \
                     retired while the versions stay in the change graph",
                    address.at_uri(ledger.repo)
                ))),
                Err(interrupted) => Err(interrupted),
            },
            Err(missing) if missing.status() == http::StatusCode::NOT_FOUND => Ok(None),
            Err(other) => Err(other),
        },
    )
    .await
}

async fn label_def_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = label_def_collection();
    let (repo, rkey, from) = swap.edit_of(&collection)?;
    let def = parsed_def(record)?;
    let address = RecordAddress::new(collection, rkey);
    let session = session(state, headers, method, repo).await?;
    on_repo(state, session, move |ledger, cx| {
        let (object, live) = standing(ledger, &address)?;
        let record = LabelDefRecord::new(def, live.created_at(), cx.actor().clone())?.body()?;
        let produces = record.cid();
        if live.version() == Some(produces) && from == produces {
            return Ok(wrote(ledger.repo, &address, produces, &ledger.head()?));
        }
        let change: LabelDefChange = SocialChange::Edit {
            editing: Editing {
                author: cx.actor().clone(),
                from,
                produces,
                edited_at: ledger.now,
            },
            body: LabelDef,
        };
        let (_, _, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        Ok(wrote(ledger.repo, &address, produces, &head))
    })
    .await
}

const DEF_FETCH_WIDTH: usize = 8;

async fn remote_defs<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    wanted: &[DefRef],
) -> Result<BTreeMap<DefRef, Def>, XrpcError> {
    futures::stream::iter(wanted.to_vec())
        .map(|wanted| async move {
            let def = match state.atproto.remote_def(&wanted).await {
                knot_atproto::RemoteDef::Read { def, .. } => def.clone(),
                knot_atproto::RemoteDef::Unread(error) => {
                    return Err(XrpcError::bad_gateway(match &*error {
                        knot_atproto::AtprotoError::MalformedDef { .. } => format!(
                            "the def at {wanted} doesn't parse, so the knot won't store \
                             the citing op: {error}"
                        ),
                        _ => format!(
                            "the PDS didn't serve the label def at {wanted}, so the knot \
                             won't store the citing op: {error}"
                        ),
                    }));
                }
            };
            Ok((wanted, def))
        })
        .buffered(DEF_FETCH_WIDTH)
        .try_collect::<BTreeMap<_, _>>()
        .await
}

fn local_def(
    index: &Arc<knot_index::Index>,
    layout: &knot_git::Layout,
    wanted: &DefRef,
) -> Result<Def, XrpcError> {
    let repo = wanted.repo();
    let address = RecordAddress::new(label_def_collection(), wanted.rkey().clone());
    index.ensure_social(repo).map_err(XrpcError::from)?;
    let object = ready(index.social_object_at(repo, &address), "social")?.ok_or_else(|| {
        XrpcError::invalid_request(format!(
            "this repository doesn't have a label def at {wanted}"
        ))
    })?;
    let git = layout.open(repo)?;
    let store = CobStore::new(&git);
    let live = folded_at(&git, &address, object)?
        .0
        .object()
        .filter(|live| !live.is_erased())
        .cloned()
        .ok_or_else(|| {
            XrpcError::invalid_request(format!(
                "the label def at {wanted} was deleted from this repository"
            ))
        })?;
    let version = live
        .version()
        .ok_or_else(|| XrpcError::internal("A live def is missing a version"))?;
    let body = tree_body(&store, address.collection(), object, version)?.ok_or_else(|| {
        XrpcError::internal("A live def is missing the record bytes in the change tree")
    })?;
    let def = Def::decode(body.as_bytes()).map_err(|error| {
        XrpcError::invalid_request(format!("The def at {wanted} doesn't parse: {error}"))
    })?;
    Ok(def)
}

async fn label_op_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = label_op_collection();
    let (subject, adds, deletes) =
        typed::<LabelOpDraft>(record, &collection)?.parse(&repo, &collection)?;
    let session = session(state, headers, method, repo).await?;
    require_label_permission(Opening::Triage, session.permission)?;
    warm_social(state, &session.repo).await?;
    ready(
        state.index.social_object_at(&session.repo, &subject),
        "social",
    )?
    .ok_or_else(|| {
        XrpcError::invalid_request(format!(
            "{} isn't a record on this knot",
            subject.at_uri(&session.repo)
        ))
    })?;
    let mut wanted: Vec<DefRef> = adds
        .iter()
        .chain(deletes.iter())
        .map(|operand| operand.key().clone())
        .collect();
    wanted.sort_unstable();
    wanted.dedup();
    let index = state.index.clone();
    let layout = state.layout.clone();
    let (mut defs, remote) = run_blocking(move || {
        let (local, remote): (Vec<DefRef>, Vec<DefRef>) = wanted
            .into_iter()
            .partition(|wanted| layout.open(wanted.repo()).is_ok());
        let mut defs = BTreeMap::new();
        local.iter().try_for_each(|wanted| {
            let def = local_def(&index, &layout, wanted)?;
            defs.insert(wanted.clone(), def);
            Ok::<(), XrpcError>(())
        })?;
        Ok((defs, remote))
    })
    .await?;
    defs.extend(remote_defs(state, &remote).await?);
    let op = LabelOpRecord::new(
        session.repo.clone(),
        subject.clone(),
        adds,
        deletes,
        session.now,
        session.actor.clone(),
    )
    .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let record = op.body()?;
    let body = LabelOp::applications(&op, &defs)
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    open(
        state,
        session,
        collection,
        Some(subject.clone()),
        record,
        body,
        move |ledger, _| {
            live_record_at(ledger, &subject)?;
            Ok(None)
        },
    )
    .await
}

const COB_VERSIONS_DEFAULT: usize = 100;

const COB_VERSIONS_MAX: usize = 500;

#[derive(Deserialize)]
pub(crate) struct VersionsQuery {
    pub(crate) uri: AtUri<String>,
    #[serde(default)]
    pub(crate) limit: crate::query::Limit<COB_VERSIONS_DEFAULT, COB_VERSIONS_MAX>,
    #[serde(default)]
    pub(crate) cursor: crate::query::Offset,
}

#[derive(Serialize)]
struct Version {
    #[serde(skip_serializing_if = "Option::is_none")]
    cid: Option<crate::out::CidString>,
    #[serde(rename = "changeId")]
    change_id: ChangeId,
    editor: AccountDid,
    #[serde(rename = "createdAt")]
    created_at: knot_types::Datetime,
}

#[derive(Serialize)]
struct Versions {
    uri: AtUri<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<crate::query::Cursor>,
    versions: Vec<Version>,
}

pub(crate) async fn list_cob_versions<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    ValidatedQuery(query): ValidatedQuery<VersionsQuery>,
) -> Result<Response, XrpcError> {
    let Target { repo, address } = any_target(&query.uri)?;
    let collection = address.collection().clone();
    if !knot_cobs::social_collections().contains(&collection) {
        return Err(XrpcError::invalid_request(format!(
            "{collection} isn't a collection this knot keeps version chains for"
        )));
    }
    ready(state.index.ownership_of(&repo), "registry")?
        .ok_or_else(|| XrpcError::not_found("No such repository on this knot"))?;
    warm_social(&state, &repo).await?;
    let object = object_at(&state, &repo, &address)?;
    let index_state = Arc::clone(&state);
    let listing = address.at_uri(&repo);
    let response_limit = state.byte_limits.response.get();
    let (limit, cursor) = (query.limit, query.cursor);
    let type_name = knot_types::TypeName::new(collection.as_str())
        .map_err(|_| XrpcError::invalid_request("The URI's collection isn't a type name"))?;
    let (versions, total) = run_blocking(move || {
        let git = index_state.layout.open(&repo)?;
        let store = CobStore::new(&git);
        let delta =
            store.changes_of(&type_name, object, knot_cob::HistoryModel::Convergent, None)?;
        let total = crate::query::Total::new(delta.changes.len());
        delta
            .changes
            .iter()
            .skip(cursor.get())
            .take(limit.get())
            .map(|change| {
                let payload = knot_cobs::decode_social(change.payload()).map_err(CobError::from)?;
                let emission = knot_cobs::Social::emission(&payload);
                Ok(Version {
                    cid: emission.produces().map(crate::out::CidString::from),
                    change_id: change.id,
                    editor: emission.author().clone(),
                    created_at: crate::out::datetime_of(emission.at()),
                })
            })
            .collect::<Result<Vec<Version>, XrpcError>>()
            .map(|versions| (versions, total))
    })
    .await?;
    crate::reads::json(
        Versions {
            uri: listing,
            cursor: crate::query::next_cursor(cursor, limit, total),
            versions,
        },
        response_limit,
    )
}

pub(crate) const PULL_MERGE_ROUTE: &str = "/xrpc/sh.tangled.repo.pull.merge";

const MERGE_DENIED: &str = "merging belongs to the repository's owner and collaborators";

const MERGE_LANDING_ATTEMPTS: usize = 16;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergePullInput {
    repo: RepoDid,
    rkey: RecordRkey,
}

struct CompletedMove {
    branch: knot_types::RefName,
    old: Oid,
    new: Oid,
    editor: AccountDid,
}

impl CompletedMove {
    fn by(editor: AccountDid, moved: &knot_record::pull::MergeMove) -> Self {
        Self {
            branch: moved.branch.clone(),
            old: moved.old,
            new: moved.new,
            editor,
        }
    }
}

fn sunk(sink: &Mutex<Vec<CompletedMove>>, moved: CompletedMove) {
    sink.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(moved);
}

#[derive(Serialize)]
struct PullMergeOutput {
    tip: String,
    merged: Vec<AtUri<String>>,
}

fn replay_refused(error: knot_git::ReplayError) -> XrpcError {
    match error {
        knot_git::ReplayError::Conflict { path } => XrpcError::named(
            http::StatusCode::CONFLICT,
            "MergeConflict",
            format!(
                "Merge failed due to conflicts: {CONFLICT_MESSAGE}: {path} changed on the \
                 target branch too",
                CONFLICT_MESSAGE = crate::merge::CONFLICT_MESSAGE
            ),
        ),
        knot_git::ReplayError::Vanished { .. } | knot_git::ReplayError::Cycle => {
            XrpcError::internal(error.to_string())
        }
        knot_git::ReplayError::Git(error) => XrpcError::from(error),
    }
}

fn move_branch(git: &Repo, moved: &knot_record::pull::MergeMove) -> Result<(), knot_git::GitError> {
    git.update_ref(&knot_git::RefUpdate::Update {
        name: moved.branch.clone(),
        old: moved.old,
        new: moved.new,
    })
}

fn merge_pair<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    cx: &knot_cob::WriteContext<'_>,
    address: &RecordAddress,
    pair: PullVersions,
    branch: knot_types::RefName,
) -> Result<knot_record::pull::MergeMove, XrpcError> {
    if ledger.git.find_ref(&branch)?.is_none() {
        return Err(XrpcError::named(
            http::StatusCode::CONFLICT,
            "NoSuchBranch",
            format!(
                "the pull's target branch {} was deleted before the merge began",
                branch,
            ),
        ));
    }
    let committer = knot_git::Identity {
        name: ledger.state.committer.name.clone(),
        email: ledger.state.committer.email.clone(),
        time: ledger.now,
        offset_seconds: 0,
    };
    for attempt in 0..MERGE_LANDING_ATTEMPTS {
        let tip = crate::merge::branch_tip(ledger.git, &branch)?;
        let merged_at = match ledger
            .git
            .merge_base(tip, pair.head)
            .map_err(XrpcError::from)?
        {
            Some(base) if base == tip => pair.head,
            Some(base) if base == pair.head => tip,
            _ => knot_git::replay_onto(
                ledger.git,
                tip,
                knot_git::CommitRange {
                    base: pair.base,
                    head: pair.head,
                },
                &committer,
            )
            .map_err(replay_refused)?,
        };
        let moved = knot_record::pull::MergeMove {
            branch: branch.clone(),
            old: tip,
            new: merged_at,
        };
        let status = PullStatus::Merged(moved.clone());
        let record = PullStatusRecord::new(
            ledger.repo.clone(),
            address.clone(),
            status.clone(),
            ledger.now,
            cx.actor().clone(),
        )?
        .body()?;
        let produces = record.cid();
        let status_address =
            RecordAddress::new(pull_status_collection(), ledger.state.rkeys.mint());
        let change: knot_cobs::PullStatusChange = SocialChange::Open {
            creation: Creation {
                address: status_address.clone(),
                author: cx.actor().clone(),
                number: next_number(ledger.state, ledger.repo, &pull_status_collection())?,
                parent: Some(address.clone()),
                created_at: ledger.now,
                produces,
            },
            body: StatusTransition { status },
        };
        ledger.write(cx, &status_address, change, Doing::Open { body: &record })?;
        if moved.old == moved.new {
            return Ok(moved);
        }
        match move_branch(ledger.git, &moved) {
            Ok(()) => return Ok(moved),
            Err(error)
                if attempt + 1 < MERGE_LANDING_ATTEMPTS
                    && matches!(
                        error,
                        knot_git::GitError::AtomicRefs(_) | knot_git::GitError::Reference { .. }
                    ) => {}
            Err(error) => {
                return Err(XrpcError::named(
                    http::StatusCode::CONFLICT,
                    "BranchMoved",
                    format!(
                        "the target branch moved off {} while the merge ran ({error}); the \
                         merged status stands, and the boot pass finishes the move",
                        moved.old,
                    ),
                ));
            }
        }
    }
    Err(XrpcError::internal(format!(
        "the merge stopped after {MERGE_LANDING_ATTEMPTS} attempts at a branch that kept moving"
    )))
}

fn finish_move<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    moved: &knot_record::pull::MergeMove,
) -> Result<bool, XrpcError> {
    let current = crate::merge::branch_tip(ledger.git, &moved.branch)?;
    if current == moved.new {
        return Ok(false);
    }
    if current == moved.old {
        move_branch(ledger.git, moved).map_err(XrpcError::from)?;
        return Ok(true);
    }
    Ok(false)
}

fn mend_pull<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
) -> Result<Option<CompletedMove>, XrpcError> {
    let opened = standing_pull(ledger, address)?;
    pinned(ledger, address, &opened.pairs(), "at boot");
    let (PullStatus::Merged(moved), Some(editor)) = status_of(ledger, address)? else {
        return Ok(None);
    };
    match finish_move(ledger, &moved) {
        Ok(true) => Ok(Some(CompletedMove::by(editor, &moved))),
        Ok(false) => Ok(None),
        Err(error) => {
            tracing::warn!(
                repo = %ledger.repo,
                %error,
                "A merged pull's branch move didn't complete; the next boot retries it"
            );
            Ok(None)
        }
    }
}

fn warned<T>(repo: &RepoDid, step: &'static str, found: Result<T, XrpcError>) -> Option<T> {
    found
        .inspect_err(|error| tracing::warn!(repo = %repo, %error, "{step}"))
        .ok()
}

fn reconcile_repo_pulls<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<Vec<CompletedMove>, XrpcError> {
    let _guard = state.cob_locks.repo(repo);
    let _social = state.index.guard_social(repo)?;
    let git = state.layout.open(repo)?;
    let pulls = ready(
        state.index.social_of_kind(repo, &pull_collection()),
        "social",
    )?;
    let signer = state.secrets.signer(&state.knot_did)?;
    let ledger = Ledger {
        state,
        git: &git,
        repo,
        signer: &signer,
        now: state.now(),
    };
    Ok(pulls
        .iter()
        .filter_map(|object| {
            warned(
                repo,
                "A pull's address wouldn't resolve off the projection at boot",
                ready(state.index.social_address_of(repo, *object), "social"),
            )
            .flatten()
            .map(|address| (object, address))
        })
        .filter_map(|(object, address)| {
            warned(
                repo,
                "A pull wouldn't fold at boot, so its keep refs and branch moves wait",
                folded_at(&git, &address, *object).map(|(folded, _)| folded.object().cloned()),
            )
            .map(|_| address)
        })
        .filter_map(|address| {
            warned(
                repo,
                "A pull wouldn't reconcile at boot; the next boot retries it",
                mend_pull(&ledger, &address),
            )
            .flatten()
        })
        .collect())
}

pub async fn seal_pending_merges<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
) -> usize {
    let reconciling = Arc::clone(state);
    let finished = run_blocking(move || {
        Ok(reconciling
            .index
            .hosted_repos()
            .into_iter()
            .map(|repo| {
                let moves = warned(
                    &repo,
                    "A repository's pending-pull pass didn't run; the next boot retries it",
                    reconcile_repo_pulls(&reconciling, &repo),
                )
                .unwrap_or_default();
                (repo, moves)
            })
            .collect::<Vec<_>>())
    })
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "The pending-pull pass didn't run; the next boot retries it");
        Vec::new()
    });
    let mut sealed = 0;
    for (repo, moves) in finished {
        sealed += seal_moves(
            state,
            &repo,
            &moves,
            "A branch move finished at boot wouldn't seal; the next boot retries it",
        )
        .await;
    }
    sealed
}

async fn seal_moves<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
    moves: &[CompletedMove],
    warning: &'static str,
) -> usize {
    for moved in moves {
        if let Err(error) = crate::refrecords::seal_ref_move(
            state,
            repo.clone(),
            moved.branch.clone(),
            Some(moved.old),
            moved.new,
            moved.editor.clone(),
        )
        .await
        {
            tracing::warn!(repo = %repo, %error, "{warning}");
        }
    }
    moves.len()
}
pub(crate) async fn merge_pull<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let input = decode::<MergePullInput>(&body)?;
    let address = RecordAddress::new(pull_collection(), input.rkey);
    let session = session(&state, &headers, &method, input.repo.clone()).await?;
    crate::authorize_push(&state, &session.actor, &input.repo, MERGE_DENIED).await?;
    let moved_refs = Arc::new(Mutex::new(Vec::<CompletedMove>::new()));
    let sink = Arc::clone(&moved_refs);
    let outcome = on_repo(&state, session, move |ledger, cx| {
        let mut stack: Vec<RecordAddress> = Vec::new();
        let mut cursor = address.clone();
        loop {
            let (_, live) = standing(ledger, &cursor)?;
            match status_of(ledger, &cursor)? {
                (PullStatus::Merged(moved), merged_by) => {
                    match finish_move(ledger, &moved) {
                        Ok(true) => {
                            if let Some(editor) = merged_by {
                                sunk(&sink, CompletedMove::by(editor, &moved));
                            }
                        }
                        Ok(false) => {}
                        Err(error) => tracing::warn!(
                            repo = %ledger.repo,
                            %error,
                            "A merged pull's branch move didn't complete; the boot pass retries it"
                        ),
                    }
                    break;
                }
                (PullStatus::Closed, _) => {
                    let closed = if stack.is_empty() {
                        format!(
                            "pull at {} is closed, and a closed pull isn't merged",
                            cursor.at_uri(ledger.repo),
                        )
                    } else {
                        format!(
                            "pull at {} depends on {}, which is closed, and a stack can't \
                             merge through a closed dependency",
                            address.at_uri(ledger.repo),
                            cursor.at_uri(ledger.repo),
                        )
                    };
                    return Err(XrpcError::named(
                        http::StatusCode::CONFLICT,
                        "ClosedPull",
                        closed,
                    ));
                }
                (PullStatus::Open, _) => {
                    stack.push(cursor.clone());
                    let Some(dependency) = live.parent().cloned() else {
                        break;
                    };
                    cursor = dependency;
                }
            }
        }
        if stack.is_empty() {
            return Err(XrpcError::named(
                http::StatusCode::CONFLICT,
                "AlreadyMerged",
                format!("pull at {} is already merged", address.at_uri(ledger.repo),),
            ));
        }
        let mut merged = Vec::with_capacity(stack.len());
        let mut tip = None;
        for pull in stack.into_iter().rev() {
            let opened = standing_pull(ledger, &pull)?;
            let branch = opened.target().head_ref();
            let pair = opened
                .versions()
                .last()
                .map(PullVersion::pair)
                .ok_or_else(|| XrpcError::internal("A pull's versions went missing"))?;
            let moved = merge_pair(ledger, cx, &pull, pair, branch)?;
            if moved.old != moved.new {
                sunk(&sink, CompletedMove::by(cx.actor().clone(), &moved));
            }
            merged.push(pull.at_uri(ledger.repo));
            tip = Some(moved.new);
        }
        Ok(PullMergeOutput {
            tip: tip.map_or_else(String::new, Oid::to_hex),
            merged,
        })
    })
    .await;
    let moves = std::mem::take(
        &mut *moved_refs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    );
    seal_moves(
        &state,
        &input.repo,
        &moves,
        "Post-receive after pull merge failed",
    )
    .await;
    outcome
}
