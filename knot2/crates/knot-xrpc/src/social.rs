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
use knot_acl::{KnotAcl, RepoAccess};
use knot_cob::{
    Approved, ChangePayload, CobError, CobHome, CobStore, Materialized, Record, WriteContext,
};
use knot_cobs::{
    Comment, CommentChange, Creation, Editing, Erasure, Issue, IssueChange, IssueStateChange,
    IssueStateCob, LabelDef, LabelDefChange, LabelOp, Opening, Reaction,
    ReactionKind, SocialBody, SocialChange, SocialCob, SocialObject, Transition,
};
use knot_git::Repo;
use knot_index::{Resolved, SocialEntry};
use knot_record::chain::{self, RecordOp};
use knot_record::comment::{
    CommentMarkup, CommentRecord, CommentRef, PullRoundIdx, comment_collection,
};
use knot_record::issue::{
    IssueProse, IssueRecord, IssueState, IssueStateRecord, IssueTitle, MarkdownBody,
    issue_collection, issue_state_collection,
};
use knot_record::label::{
    Def, DefRef, LabelDefRecord, LabelOpRecord, LabelOperand,
    label_def_collection, label_op_collection,
};
use knot_record::reaction::{ReactionRecord, reaction_collection};
use knot_resource::StructureBytes;
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, AtUri, ChangeId, CobId, ContributionPermission, MstKey, RecordAddress, RecordBody,
    RecordCid, RecordCollection, RecordRkey, RepoDid, SubjectNumber, Tid, TypeName, UnixSeconds,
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

const COLLABORATE_REMEDY: &str = "Ask the repository owner to add you as a collaborator, or to open the contribution policy to members or anyone";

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
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

impl IssueDraft {
    fn parse(
        self,
        written_to: &RepoDid,
        collection: &RecordCollection,
    ) -> Result<IssueProse, XrpcError> {
        kind_matches(self.kind.as_ref(), collection)?;
        on_this_knot(&self.repo, written_to, "record")?;
        let unusable = |what: &'static str| {
            move |error| XrpcError::invalid_request(format!("{what} is unusable: {error}"))
        };
        IssueProse::new(
            IssueTitle::new(self.title).map_err(unusable("title"))?,
            self.body
                .filter(|body| !body.trim().is_empty())
                .map(MarkdownBody::new)
                .transpose()
                .map_err(unusable("body"))?,
            self.mentions,
            self.references,
        )
        .map_err(unusable("prose"))
    }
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
    blobs: Option<serde::de::IgnoredAny>,
}

impl MarkupInput {
    fn parse(self) -> Result<CommentMarkup, XrpcError> {
        kind_matches(
            self.kind.as_ref(),
            &knot_record::comment::markup_collection(),
        )?;
        if self.blobs.is_some() {
            return Err(XrpcError::invalid_request(
                "blobs are attachments, and this knot won't take them; please leave blobs out",
            ));
        }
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
        Ok(CommentMarkup::new(text, original))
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
        if subject.address.collection() != &issue_collection() {
            return Err(XrpcError::invalid_request(format!(
                "this knot only takes issues as comment subjects for now; the uri's collection \
                 is {}",
                subject.address.collection()
            )));
        }
        on_this_knot(&subject.repo, written_to, "subject")?;
        if self.pull_round_idx.is_some() {
            return Err(XrpcError::invalid_request(
                "pullRoundIdx belongs to a pull's submission round; this subject is an issue, \
                 so please leave pullRoundIdx out",
            ));
        }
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
    let pds = crate::pds(state);
    let consents = state.index.consents();
    let collaboration = consents
        .of_collaboration(&pds, repo, actor, state.now())
        .await;
    let membership = consents.of_membership(&pds, actor, state.now()).await;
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

struct Session {
    actor: AccountDid,
    repo: RepoDid,
    permission: ContributionPermission,
    now: UnixSeconds,
}

async fn session<H: HttpTransport, C: Clock>(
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
    let prose = typed::<IssueDraft>(record, &collection)?.parse(&repo, &collection)?;
    let session = session(state, headers, method, repo).await?;
    let record = IssueRecord::new(
        session.repo.clone(),
        prose,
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
    let session = session(state, headers, method, repo).await?;
    let subject = draft.subject.clone();
    let reply = draft.reply_to.clone();
    let record = CommentRecord::new(
        session.repo.clone(),
        draft.subject,
        draft.markup,
        draft.reply_to,
        None,
        session.now,
        session.actor.clone(),
    )?
    .body()?;
    let body = Comment {
        subject: subject.cid(),
        reply: reply.clone(),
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
            reply
                .as_ref()
                .map(|reply| standing_version(ledger, reply, "reply"))
                .transpose()?;
            Ok(None)
        },
    )
    .await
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
        knot_record::issue::ISSUE_COLLECTION => {
            issue_put(&state, &headers, &method, swap, record).await
        }
        knot_record::comment::COMMENT_COLLECTION => {
            comment_put(&state, &headers, &method, swap, record).await
        }
        knot_record::label::LABEL_DEF_COLLECTION => {
            label_def_put(&state, &headers, &method, swap, record).await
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
    let prose = typed::<IssueDraft>(record, &collection)?.parse(&repo, &collection)?;
    let address = RecordAddress::new(collection, rkey);
    let session = session(state, headers, method, repo).await?;
    on_repo(state, session, move |ledger, cx| {
        let (object, live) = standing(ledger, &address)?;
        let record = IssueRecord::new(
            ledger.repo.clone(),
            prose,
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
    let address = RecordAddress::new(collection, rkey);
    let session = session(state, headers, method, repo).await?;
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
        let record = CommentRecord::new(
            ledger.repo.clone(),
            draft.subject,
            draft.markup,
            draft.reply_to,
            None,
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

fn current_state(store: &CobStore, object: CobId) -> Result<IssueState, XrpcError> {
    let delta = store.changes_since::<IssueStateCob>(object, None)?;
    let root = delta
        .changes
        .first()
        .ok_or_else(|| XrpcError::internal("A state object has its root change"))?;
    match IssueStateChange::decode(root.payload()).map_err(CobError::from)? {
        SocialChange::Open { body, .. } => Ok(body.state),
        SocialChange::Edit { .. } | SocialChange::Erase { .. } => Err(XrpcError::internal(
            "A state object opens with a transition",
        )),
    }
}

fn state_of<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    parent: &RecordAddress,
) -> Result<IssueState, XrpcError> {
    let latest = ready(
        ledger
            .state
            .index
            .social_latest_child(ledger.repo, parent, &issue_state_collection()),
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
            .and_then(|object| current_state(&CobStore::new(ledger.git), object))
        })
        .transpose()
        .map(|state| state.unwrap_or(IssueState::Open))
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
    let record =
        LabelDefRecord::new(def, session.now, session.actor.clone())?.body()?;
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
        let record = LabelDefRecord::new(def, live.created_at(), cx.actor().clone())?
            .body()?;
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
