use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use cid::Cid;
use http::HeaderMap;
use jacquard_common::types::tid::Ticker;
use jacquard_repo::storage::BlockStore;
use knot_acl::{KnotAcl, RepoAccess};
use knot_cob::{
    Approved, ChangePayload, CobError, CobHome, CobStore, Materialized, Record, WriteContext,
};
use knot_cobs::{
    Comment, Creation, Editing, Erasure, LabelDef, LabelDefChange, Manifest, ManifestChange,
    Opening, Patch, Reaction, ReactionKind, SocialBody, SocialChange, SocialCob, SocialObject,
    Ticket, TicketChange,
};
use knot_git::{CommitRange, Repo};
use knot_index::{Resolved, SocialEntry};
use knot_record::Prose;
use knot_record::chain::{self, RecordOp};
use knot_record::comment::{CommentMarkup, CommentRecord, CommentRef, comment_collection};
use knot_record::label::{
    LabelColor, LabelDef as RecordLabelDef, LabelDefRecord, LabelName, LabelToken,
    label_def_collection,
};
use knot_record::manifest::{
    MANIFEST_RKEY, ManifestMeta, ManifestRecord, ManifestSource, RepoDescription, RepoTopics,
    manifest_collection,
};
use knot_record::pull::{PatchRecord, PatchSource, patch_collection};
use knot_record::reaction::{ReactionRecord, reaction_collection};
use knot_record::ticket::{
    MarkdownBody, TargetBranch, TicketRecord, TicketState, TicketTitle as RecordTicketTitle,
    ticket_collection,
};
use knot_resource::StructureBytes;
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, AtUri, BranchName, ChangeId, CobId, ContributionPermission, ContributionPolicy,
    Decision, MstKey, Oid, OwnerDid, RecordAddress, RecordBody, RecordCid, RecordCollection,
    RecordRkey, RefName, RepoDid, RepoName, RepoPath, RepoRkey, ServiceDid, SubjectNumber, Tid,
    TypeName, UnixSeconds,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::XrpcError;
use crate::query::ValidatedQuery;
use crate::{XrpcState, admit_social, decode, project_collaborators, run_blocking};

pub const CREATE_RECORD_ROUTE: &str = "/xrpc/com.atproto.repo.createRecord";
pub(crate) const PUT_RECORD_ROUTE: &str = "/xrpc/com.atproto.repo.putRecord";
pub const DELETE_RECORD_ROUTE: &str = "/xrpc/com.atproto.repo.deleteRecord";

#[derive(Debug, Clone, Copy)]
pub enum RepoMethod {
    Create,
    Delete,
}

impl RepoMethod {
    pub fn route(self) -> &'static str {
        match self {
            Self::Create => CREATE_RECORD_ROUTE,
            Self::Delete => DELETE_RECORD_ROUTE,
        }
    }
}

pub(crate) const LIST_RECORD_VERSIONS_ROUTE: &str = "/xrpc/org.tangled.repo.listRecordVersions";

const NOT_STATE_AUTHORITY: &str = "State changes belong to the ticket's author or a maintainer";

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
        RecordTicketTitle::new(title).map_err(unusable("title"))?,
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
#[serde(untagged)]
enum TicketBody {
    Text(String),
    Markup(MarkupInput),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TicketTitle {
    Text(String),
    Inline(InlineTitle),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InlineTitle {
    #[serde(rename = "$type", default)]
    kind: Option<String>,
    text: String,
}

impl TicketTitle {
    fn parse(self) -> Result<String, XrpcError> {
        match self {
            Self::Text(text) => Ok(text),
            Self::Inline(inline) => {
                if let Some(declared) = &inline.kind
                    && declared != knot_record::ticket::INLINE_MARKUP
                {
                    return Err(XrpcError::invalid_request(format!(
                        "a ticket's title is {}, and this one declares {declared}",
                        knot_record::ticket::INLINE_MARKUP
                    )));
                }
                Ok(inline.text)
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    #[serde(default)]
    repo: Option<RepoDid>,
    title: TicketTitle,
    #[serde(default)]
    body: Option<TicketBody>,
    #[serde(default)]
    state: Option<TicketState>,
    #[serde(rename = "tangledLabels", default)]
    tangled_labels: Option<Vec<LabelToken>>,
    #[serde(rename = "targetBranch", default)]
    target_branch: Option<TargetBranch>,
    #[serde(default)]
    labels: Option<serde::de::IgnoredAny>,
    #[serde(default)]
    mentions: Option<Vec<AccountDid>>,
    #[serde(default)]
    references: Option<Vec<AtUri<String>>>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
}

struct ParsedTicket {
    prose: Prose,
    state: Option<TicketState>,
    tangled_labels: Option<Vec<LabelToken>>,
    target_branch: Option<TargetBranch>,
    blobs: Option<Vec<knot_record::attachment::Attachment>>,
}

impl TicketDraft {
    fn parse(
        self,
        written_to: &RepoDid,
        collection: &RecordCollection,
    ) -> Result<ParsedTicket, XrpcError> {
        kind_matches(self.kind.as_ref(), collection)?;
        if self.labels.is_some() {
            return Err(XrpcError::invalid_request(
                "labels are atproto self-labels this knot doesn't store; please leave labels out",
            ));
        }
        if let Some(echoed) = &self.repo {
            on_this_knot(echoed, written_to, "record")?;
        }
        let title = self.title.parse()?;
        let target_branch = self.target_branch;
        let (body, blobs) = match self.body {
            Some(TicketBody::Text(text)) => (Some(text), None),
            Some(TicketBody::Markup(markup)) => {
                let markup = markup.parse("Ticket body's")?;
                let attachments = markup.attachments();
                let blobs = (!attachments.is_empty()).then(|| attachments.to_vec());
                (Some(markup.text().as_str().to_owned()), blobs)
            }
            None => (None, None),
        };
        Ok(ParsedTicket {
            prose: prose(title, body, self.mentions, self.references)?,
            state: self.state,
            tangled_labels: self.tangled_labels,
            target_branch,
            blobs,
        })
    }
}

#[derive(Deserialize)]
struct StrongRefInput {
    uri: AtUri<String>,
    cid: StrongCid,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StrongCid {
    Bare(crate::out::CidString),
    Linked {
        #[serde(rename = "$link")]
        link: crate::out::CidString,
    },
}

impl StrongCid {
    fn cid(self) -> crate::out::CidString {
        match self {
            Self::Bare(cid) | Self::Linked { link: cid } => cid,
        }
    }
}

impl StrongRefInput {
    fn record(self, what: &'static str) -> Result<RecordCid, XrpcError> {
        self.cid.cid().record().ok_or_else(|| {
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
    blobs: Option<Vec<knot_record::attachment::Attachment>>,
}

impl MarkupInput {
    fn parse(self, whose: &'static str) -> Result<CommentMarkup, XrpcError> {
        kind_matches(
            self.kind.as_ref(),
            &knot_record::comment::markup_collection(),
        )?;
        let unusable = |what: &'static str| {
            move |error| XrpcError::invalid_request(format!("{whose} {what} is unusable: {error}"))
        };
        let text = MarkdownBody::new(self.text).map_err(unusable("text"))?;
        Ok(CommentMarkup::new(text, self.blobs))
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
    #[serde(default)]
    embed: Option<serde::de::IgnoredAny>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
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
        if subject.address.collection() != &ticket_collection()
            && subject.address.collection() != &patch_collection()
        {
            return Err(XrpcError::invalid_request(format!(
                "this knot takes tickets and patches as comment subjects; the uri's collection is {}",
                subject.address.collection()
            )));
        }
        on_this_knot(&subject.repo, written_to, "subject")?;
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
            markup: self.body.parse("Comment body's")?,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReactionDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    subject: StrongRefInput,
    reaction: ReactionKind,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

impl ReactionDraft {
    fn parse(self, written_to: &RepoDid) -> Result<(CommentRef, ReactionKind), XrpcError> {
        kind_matches(self.kind.as_ref(), &reaction_collection())?;
        let subject = any_target(&self.subject.uri)?;
        on_this_knot(&subject.repo, written_to, "subject")?;
        Ok((
            CommentRef::new(subject.address, self.subject.record("the subject")?),
            self.reaction,
        ))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LabelDefDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    name: LabelName,
    #[serde(default)]
    color: Option<LabelColor>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
}

impl LabelDefDraft {
    fn parse(self, collection: &RecordCollection) -> Result<RecordLabelDef, XrpcError> {
        kind_matches(self.kind.as_ref(), collection)?;
        Ok(RecordLabelDef::new(self.name, self.color))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GrantDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    #[serde(rename = "createdAt", default)]
    _created_at: Option<knot_types::Datetime>,
}

impl GrantDraft {
    fn parse(self, collection: &RecordCollection) -> Result<(), XrpcError> {
        kind_matches(self.kind.as_ref(), collection)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OidDraft {
    oid: Oid,
}

fn deserialize_tid<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Tid, D::Error> {
    let raw = String::deserialize(deserializer)?;
    Tid::new(&raw).map_err(|_| {
        serde::de::Error::custom(format!(
            "a patch's ticket is the TID of the ticket it patches, and {raw} isn't one"
        ))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    #[serde(deserialize_with = "deserialize_tid")]
    ticket: Tid,
    base: OidDraft,
    head: OidDraft,
    #[serde(default)]
    source: Option<PatchSource>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

struct ParsedPatch {
    ticket: Tid,
    range: CommitRange,
    source: Option<PatchSource>,
}

impl PatchDraft {
    fn parse(self, collection: &RecordCollection) -> Result<ParsedPatch, XrpcError> {
        kind_matches(self.kind.as_ref(), collection)?;
        Ok(ParsedPatch {
            ticket: self.ticket,
            range: CommitRange {
                base: self.base.oid,
                head: self.head.oid,
            },
            source: self.source,
        })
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
    // missing when the answer replays a version instead of writing one
    #[serde(rename = "x-tngl-change", skip_serializing_if = "Option::is_none")]
    change: Option<ChangeId>,
}

impl Written {
    fn by(self, change: ChangeId) -> Self {
        Self {
            change: Some(change),
            ..self
        }
    }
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
        change: None,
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

pub(crate) async fn permission<H: HttpTransport, C: Clock>(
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
    ready(knot_acl::permission_of(&acl, &access), "grant list")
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
                        (Some(verb), CobError::AppendRejected { permission, .. }) => {
                            append_denial(B::OPENING, verb, address.collection(), permission)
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
fn collection_type(collection: &RecordCollection) -> knot_types::TypeName {
    knot_types::TypeName::new(collection.as_str()).expect("Record collection is a valid type name")
}

fn tree_body(
    store: &CobStore,
    type_name: &knot_types::TypeName,
    object: CobId,
    version: RecordCid,
) -> Result<Option<RecordBody>, XrpcError> {
    let delta = store.changes_of(type_name, object, knot_cob::HistoryModel::Convergent, None)?;
    Ok(delta
        .changes
        .into_iter()
        .rev()
        .filter_map(|change| change.record.into_body())
        .find(|body| body.cid() == version))
}

fn resolve_due(
    store: &CobStore,
    type_name: &knot_types::TypeName,
    object: CobId,
    version: RecordCid,
    leaf: Option<Cid>,
    context: Option<(&RepoDid, &RecordAddress)>,
) -> Result<Option<chain::Due>, XrpcError> {
    if leaf == Some(version.cid()) {
        return Ok(Some(chain::Due::Keep(version)));
    }
    match tree_body(store, type_name, object, version)? {
        Some(body) => Ok(Some(chain::Due::Write(body))),
        None => {
            if let Some((repo, address)) = context {
                tracing::error!(
                    repo = %repo,
                    uri = %address.at_uri(repo),
                    %version,
                    "A live social record is missing body in the literal actual change tree; the chain will keep the live leaf and leave body out"
                );
            }
            Ok(leaf.and_then(RecordCid::new).map(chain::Due::Keep))
        }
    }
}

#[derive(Default)]
struct Kept {
    due: BTreeMap<MstKey, chain::Due>,
}

impl Kept {
    fn taking(mut self, key: MstKey, due: chain::Due) -> Self {
        self.due.insert(key, due);
        self
    }
}

impl chain::Records for Kept {
    fn due(&self) -> &BTreeMap<MstKey, chain::Due> {
        &self.due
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
    let collections = knot_cobs::social_collections();
    let mut records = serving
        .iter()
        .try_fold(Kept::default(), |kept, (entry, version)| {
            let key = entry.address.mst_key();
            let leaf = standing.get(&key).copied();
            let due = resolve_due(
                &store,
                &collection_type(entry.address.collection()),
                entry.object,
                *version,
                leaf,
                Some((repo, &entry.address)),
            )?;
            Ok::<Kept, XrpcError>(match due {
                Some(due) => kept.taking(key, due),
                None => kept,
            })
        })?;
    for (key, due) in fostered_versions(&store, &standing, &collections)? {
        if !records.due.contains_key(&key) {
            records = records.taking(key, due);
        }
    }
    if chain::tip(git)?.is_none() && chain::Records::due(&records).is_empty() {
        return Ok(Reconciled { commits: 0 });
    }
    let mut emit = crate::firehose::FirehoseEmit::new(&state.firehose, repo, now);
    let chunks = futures::executor::block_on(chain::settle(
        git,
        repo,
        &collections,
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

fn fostered_versions(
    store: &CobStore,
    leaves: &BTreeMap<MstKey, Cid>,
    collections: &[RecordCollection],
) -> Result<Vec<(MstKey, chain::Due)>, XrpcError> {
    let seed_type = knot_types::TypeName::new(crate::foster::Seeded::TYPE)
        .expect("The seed type is a valid type name");
    let mut keeps = Vec::new();
    for (address, object) in crate::foster::fostered_objects(store)? {
        if !collections.contains(address.collection()) {
            continue;
        }
        let changes = store
            .changes_of(&seed_type, object, knot_cob::HistoryModel::Convergent, None)?
            .changes;
        let Some(change) = changes.last() else {
            continue;
        };
        let seeded = crate::foster::Seeded::decode(change.payload())
            .map_err(|error| XrpcError::internal(error.to_string()))?;
        let Some(produces) = seeded.emits().version() else {
            continue;
        };
        let key = address.mst_key();
        let due = resolve_due(
            store,
            &seed_type,
            object,
            produces,
            leaves.get(&key).copied(),
            None,
        )?;
        keeps.extend(due.map(|due| (key, due)));
    }
    Ok(keeps)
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

#[derive(Clone)]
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

/// The manifest's settings write runs in more than one ledger pass, so the
/// critical section lives here and `on_repo` keeps answering with a body.
async fn in_ledger<H, C, T, F>(
    state: &Arc<XrpcState<H, C>>,
    session: Session,
    work: F,
) -> Result<T, XrpcError>
where
    H: HttpTransport,
    C: Clock,
    T: Send + 'static,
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
    in_ledger(state, session, work)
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
    if rkey.is_some() && collection == patch_collection() {
        return Err(XrpcError::invalid_request(
            "a patch's record key is the CID of the record itself; please leave rkey out",
        ));
    }
    if rkey.is_some()
        && [
            ticket_collection(),
            comment_collection(),
            reaction_collection(),
        ]
        .contains(&collection)
    {
        return Err(XrpcError::invalid_request(format!(
            "this knot mints the record key for {collection}; please leave rkey out"
        )));
    }
    if collection == ticket_collection() {
        ticket_open(&state, &headers, &method, repo, record).await
    } else if collection == comment_collection() {
        comment_open(&state, &headers, &method, repo, record).await
    } else if collection == reaction_collection() {
        reaction_open(&state, &headers, &method, repo, record).await
    } else if collection == label_def_collection() {
        label_def_open(&state, &headers, &method, repo, rkey, record).await
    } else if collection == patch_collection() {
        patch_open(&state, &headers, &method, repo, record).await
    } else if grant_of(&collection).is_some() {
        grant_open(&state, &headers, &method, repo, collection, rkey, record).await
    } else {
        Err(rejected_collection(&collection))
    }
}

pub(crate) async fn open_manifest<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: AccountDid,
    repo: RepoDid,
    record: RecordBody,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let permission = permission(state, &actor, &repo).await?;
    let session = Session {
        actor,
        repo,
        permission,
        now,
    };
    let address = RecordAddress::new(
        manifest_collection(),
        RecordRkey::new(MANIFEST_RKEY).expect("Manifest rkey is a valid record key"),
    );
    open_at(state, session, address, None, record, Manifest, |_, _| {
        Ok(None)
    })
    .await
    .map(drop)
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
        let (_, tip, head) = ledger.write(cx, &address, change, Doing::Open { body: &record })?;
        Ok(wrote(ledger.repo, &address, produces, &head).by(tip))
    })
    .await
}

fn require_label_defs<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    tokens: &[LabelToken],
) -> Result<(), XrpcError> {
    tokens.iter().try_for_each(|token| {
        let key = token.key();
        let address = RecordAddress::new(label_def_collection(), RecordRkey::composed(key.clone()));
        let object = ready(
            ledger.state.index.social_object_at(ledger.repo, &address),
            "social",
        )?
        .ok_or_else(|| {
            XrpcError::invalid_request(format!(
                "tangledLabels cites {key}, which isn't a label def on this repository"
            ))
        })?;
        serving_object(ledger.git, &address, object)?.ok_or_else(|| {
            XrpcError::invalid_request(format!(
                "tangledLabels cites {key}, whose label def was deleted"
            ))
        })?;
        Ok(())
    })
}

fn vet_ticket_scope<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    target_branch: Option<&TargetBranch>,
    tokens: Option<&[LabelToken]>,
) -> Result<(), XrpcError> {
    if let Some(branch) = target_branch
        && ledger.git.find_ref(&branch.head_ref())?.is_none()
    {
        return Err(XrpcError::invalid_request(format!(
            "a ticket's targetBranch opens onto a branch in this repository, and {} \
             isn't one of them",
            branch
        )));
    }
    if let Some(tokens) = tokens {
        require_label_defs(ledger, tokens)?;
    }
    Ok(())
}

fn ticket_body_of(
    prose: Prose,
    state: TicketState,
    tangled_labels: Option<Vec<LabelToken>>,
    target_branch: Option<TargetBranch>,
    blobs: Option<Vec<knot_record::attachment::Attachment>>,
    created_at: UnixSeconds,
    editor: AccountDid,
) -> Result<(RecordBody, Ticket), XrpcError> {
    let keys = tangled_labels
        .as_ref()
        .map(|tokens| tokens.iter().map(|token| token.key().clone()).collect());
    let record = TicketRecord::new(
        prose,
        state,
        tangled_labels,
        target_branch,
        blobs,
        created_at,
        editor,
    )?
    .body()?;
    Ok((
        record,
        Ticket {
            state,
            tangled_labels: keys,
        },
    ))
}

async fn ticket_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = ticket_collection();
    let parsed = typed::<TicketDraft>(record, &collection)?.parse(&repo, &collection)?;
    let wanted = parsed.state.unwrap_or(TicketState::Open);
    if wanted != TicketState::Open {
        return Err(XrpcError::invalid_request(
            "a ticket opens in the open state; close or complete it with putRecord",
        ));
    }
    let session = crate::blobs::session_admitting(
        state,
        headers,
        method,
        repo,
        parsed.blobs.as_deref().unwrap_or(&[]),
    )
    .await?;
    let branch = parsed.target_branch.clone();
    let tokens = parsed.tangled_labels.clone();
    let (record, ticket) = ticket_body_of(
        parsed.prose,
        wanted,
        parsed.tangled_labels,
        parsed.target_branch,
        parsed.blobs,
        session.now,
        session.actor.clone(),
    )?;
    open(
        state,
        session,
        collection,
        None,
        record,
        ticket,
        move |ledger, _| {
            vet_ticket_scope(ledger, branch.as_ref(), tokens.as_deref())?;
            Ok(None)
        },
    )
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
    let record = CommentRecord::new(
        session.repo.clone(),
        draft.subject,
        draft.markup,
        draft.reply_to,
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
        Some(subject.address().clone()),
        record,
        Reaction {
            subject: subject.cid(),
            kind: reaction,
        },
        move |ledger, cx| {
            standing_version(ledger, &subject, "subject")?;
            if !cx.permission().contributes().is_allowed() {
                return Ok(None);
            }
            if let Some(object) = ready(
                ledger.state.index.social_live_reaction(
                    ledger.repo,
                    subject.address(),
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
        knot_record::ticket::TICKET_COLLECTION => "ticket",
        knot_record::comment::COMMENT_COLLECTION => "comment",
        knot_record::reaction::REACTION_COLLECTION => "reaction",
        knot_record::label::LABEL_DEF_COLLECTION => "label def",
        knot_record::pull::PATCH_COLLECTION => "patch",
        knot_record::grant::MEMBER_COLLECTION => "member",
        knot_record::grant::COLLABORATOR_COLLECTION => "collaborator",
        knot_record::grant::BLOCK_COLLECTION => "block",
        knot_record::manifest::MANIFEST_COLLECTION => "manifest",
        _ => "record",
    }
}
fn standing<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
) -> Result<(CobId, SocialObject), XrpcError> {
    let object = object_at(ledger.state, ledger.repo, address)?;
    let live = serving_object(ledger.git, address, object)?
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
    serving_object(ledger.git, address, object)?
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

fn serving_object(
    git: &Repo,
    address: &RecordAddress,
    object: CobId,
) -> Result<Option<SocialObject>, XrpcError> {
    Ok(state_at(git, address, object)?
        .0
        .object()
        .filter(|live| !live.is_erased())
        .cloned())
}

fn state_at(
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

fn change_of<B, H, C>(
    ledger: &Ledger<'_, H, C>,
    object: CobId,
    named: &'static str,
    missing: &'static str,
    root: bool,
    read: fn(SocialChange<B>) -> Result<B, XrpcError>,
) -> Result<B, XrpcError>
where
    B: SocialBody,
    H: HttpTransport,
    C: Clock,
{
    let type_name = TypeName::new(B::COLLECTION)
        .unwrap_or_else(|_| panic!("{named} collection is a valid type name"));
    let mut changes = CobStore::new(ledger.git)
        .changes_of(&type_name, object, knot_cob::HistoryModel::Convergent, None)?
        .changes
        .into_iter();
    let change = if root { changes.next() } else { changes.last() }
        .ok_or_else(|| XrpcError::internal(missing))?;
    match <SocialChange<B> as ChangePayload>::decode(change.payload()) {
        Ok(change) => read(change),
        Err(error) => Err(XrpcError::internal(error.to_string())),
    }
}

fn opened_comment<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    object: CobId,
) -> Result<Comment, XrpcError> {
    change_of(
        ledger,
        object,
        "Comment",
        "A comment object's root change went missing",
        true,
        |change| match change {
            SocialChange::Open { body, .. } => Ok(body),
            _ => Err(XrpcError::internal(
                "A comment object's root change isn't the change that created it",
            )),
        },
    )
}

fn opened_ticket<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    object: CobId,
) -> Result<Ticket, XrpcError> {
    change_of(
        ledger,
        object,
        "Ticket",
        "A ticket object's changes went missing",
        false,
        |change| match change {
            SocialChange::Open { body, .. } | SocialChange::Edit { body, .. } => Ok(body),
            SocialChange::Erase { .. } => Err(XrpcError::internal(
                "A live ticket's latest change is an erasure",
            )),
        },
    )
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
        knot_record::reaction::REACTION_COLLECTION => Err(XrpcError::invalid_request(
            "createRecord makes a reaction and deleteRecord removes it; a reaction is never edited",
        )),
        knot_record::ticket::TICKET_COLLECTION => {
            ticket_put(&state, &headers, &method, swap, record).await
        }
        knot_record::comment::COMMENT_COLLECTION => {
            comment_put(&state, &headers, &method, swap, record).await
        }
        knot_record::label::LABEL_DEF_COLLECTION => {
            label_def_put(&state, &headers, &method, swap, record).await
        }
        knot_record::pull::PATCH_COLLECTION => Err(XrpcError::invalid_request(
            "createRecord makes a patch and deleteRecord removes it; a patch is immutable, so \
             resubmit a new patch with createRecord",
        )),
        knot_record::grant::MEMBER_COLLECTION
        | knot_record::grant::COLLABORATOR_COLLECTION
        | knot_record::grant::BLOCK_COLLECTION => Err(XrpcError::invalid_request(
            "a grant is never edited; delete and recreate",
        )),
        knot_record::manifest::MANIFEST_COLLECTION => {
            manifest_put(&state, &headers, &method, swap, record).await
        }
        _ => Err(rejected_collection(&swap.collection)),
    }
}

async fn ticket_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let (repo, rkey, from) = swap.edit_of(&ticket_collection())?;
    let collection = ticket_collection();
    let parsed = typed::<TicketDraft>(record, &collection)?.parse(&repo, &collection)?;
    let session = crate::blobs::session_admitting(
        state,
        headers,
        method,
        repo,
        parsed.blobs.as_deref().unwrap_or(&[]),
    )
    .await?;
    let address = RecordAddress::new(collection, rkey);
    on_repo(state, session, move |ledger, cx| {
        let (object, live) = standing(ledger, &address)?;
        let opened = opened_ticket(ledger, object)?;
        let wanted = parsed.state.unwrap_or(opened.state);
        if parsed.state.is_some_and(|sent| sent != opened.state)
            && live.author() != cx.actor()
            && !cx.permission().moderates().is_allowed()
        {
            return Err(XrpcError::forbidden(NOT_STATE_AUTHORITY));
        }
        vet_ticket_scope(
            ledger,
            parsed.target_branch.as_ref(),
            parsed.tangled_labels.as_deref(),
        )?;
        let (record, body) = ticket_body_of(
            parsed.prose,
            wanted,
            parsed.tangled_labels,
            parsed.target_branch,
            parsed.blobs,
            live.created_at(),
            cx.actor().clone(),
        )?;
        let produces = record.cid();
        if live.version() == Some(produces) {
            if parsed.state.is_some_and(|sent| sent == opened.state) {
                return Err(XrpcError::conflict(format!(
                    "ticket at {} is already {wanted}",
                    address.at_uri(ledger.repo)
                )));
            }
            if from == produces {
                return Ok(wrote(ledger.repo, &address, produces, &ledger.head()?));
            }
        }
        let change: TicketChange = SocialChange::Edit {
            editing: Editing {
                author: cx.actor().clone(),
                from,
                produces,
                edited_at: ledger.now,
            },
            body,
        };
        let (_, tip, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        Ok(wrote(ledger.repo, &address, produces, &head).by(tip))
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
        let record = CommentRecord::new(
            ledger.repo.clone(),
            draft.subject,
            draft.markup,
            draft.reply_to,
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
        let (_, tip, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        Ok(wrote(ledger.repo, &address, produces, &head).by(tip))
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
        knot_record::ticket::TICKET_COLLECTION => {
            erase_of::<Ticket, H, C>(&state, &headers, &method, swap).await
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
        knot_record::pull::PATCH_COLLECTION => {
            erase_of::<Patch, H, C>(&state, &headers, &method, swap).await
        }
        knot_record::grant::MEMBER_COLLECTION
        | knot_record::grant::COLLABORATOR_COLLECTION
        | knot_record::grant::BLOCK_COLLECTION => {
            grant_erase(&state, &headers, &method, swap).await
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

fn grant_of(collection: &RecordCollection) -> Option<knot_record::grant::GrantCollection> {
    [
        knot_record::grant::GrantCollection::Member,
        knot_record::grant::GrantCollection::Collaborator,
        knot_record::grant::GrantCollection::Block,
    ]
    .into_iter()
    .find(|grant| grant.nsid() == collection.as_str())
}

fn grant_subject(
    collection: &RecordCollection,
    rkey: Option<RecordRkey>,
) -> Result<AccountDid, XrpcError> {
    let rkey = rkey.ok_or_else(|| {
        XrpcError::invalid_request(format!(
            "a {}'s record key is the subject's DID; send that DID as the rkey",
            noun_of(collection)
        ))
    })?;
    AccountDid::new(rkey.as_str()).map_err(|_| {
        XrpcError::invalid_request(format!(
            "a {}'s record key is the subject's DID, and {} isn't one",
            noun_of(collection),
            rkey.as_str()
        ))
    })
}

/// Grants live on the knot's own chain for members and blocks, and on the
/// repository's chain for collaborators, so the repo in the request decides
/// which audience the token is minted for.
async fn grant_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    collection: RecordCollection,
    rkey: Option<RecordRkey>,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let subject = grant_subject(&collection, rkey)?;
    typed::<GrantDraft>(record, &collection)?.parse(&collection)?;
    let grant = grant_of(&collection).ok_or_else(|| rejected_collection(&collection))?;
    knot_record::grant::record_key(&subject, grant).map_err(|error| {
        XrpcError::invalid_request(format!(
            "the subject's DID doesn't fit as a record key under {}: {error}",
            collection.as_str()
        ))
    })?;
    let actor = grant_actor(state, headers, method, &repo, &collection).await?;
    match collection.as_str() {
        knot_record::grant::MEMBER_COLLECTION => {
            crate::members::member_add(state, &actor, subject).await
        }
        knot_record::grant::BLOCK_COLLECTION => {
            crate::blocklist::block_add(state, &actor, subject).await
        }
        _ => crate::collaborators::collaborator_add(state, &actor, &repo, subject).await,
    }?;
    Ok(crate::ok_empty())
}

async fn grant_erase<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
) -> Result<Response, XrpcError> {
    let SwapInput {
        repo,
        collection,
        rkey,
        swap_record: _,
        swap_commit,
    } = swap;
    if swap_commit.is_some() {
        return Err(no_swap_commit());
    }
    let subject = grant_subject(&collection, Some(rkey))?;
    let actor = grant_actor(state, headers, method, &repo, &collection).await?;
    match collection.as_str() {
        knot_record::grant::MEMBER_COLLECTION => {
            crate::members::member_remove(state, &actor, subject).await
        }
        knot_record::grant::BLOCK_COLLECTION => {
            crate::blocklist::block_remove(state, &actor, subject).await
        }
        _ => crate::collaborators::collaborator_remove(state, &actor, &repo, subject).await,
    }?;
    Ok(crate::ok_empty())
}

async fn grant_actor<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: &RepoDid,
    collection: &RecordCollection,
) -> Result<AccountDid, XrpcError> {
    if collection.as_str() == knot_record::grant::COLLABORATOR_COLLECTION {
        state
            .authenticate_write_for_repo(headers, method, repo)
            .await
    } else {
        on_this_knot(repo, &state.knot_repo, "record")?;
        if let Some(actor) = state.legacy_admin_actor(headers)? {
            tracing::warn!(
                collection = collection.as_str(),
                actor = actor.as_str(),
                "legacy shared-secret admin path is still in use"
            );
            return Ok(actor);
        }
        state.authenticate_write(headers, method).await
    }
}

const NOT_LABEL_AUTHORITY: &str = "label defs belong to the repository's owner alone";

fn append_denial(
    opening: Opening,
    verb: &str,
    collection: &RecordCollection,
    permission: ContributionPermission,
) -> XrpcError {
    match opening {
        Opening::Ownership => XrpcError::forbidden(NOT_LABEL_AUTHORITY),
        _ if !permission.contributes().is_allowed() => XrpcError::forbidden(format!(
            "Sorry, you're {permission}, so you can't {verb} this {}; {COLLABORATE_REMEDY}",
            noun_of(collection)
        )),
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
    let def = typed::<LabelDefDraft>(record, &collection)?.parse(&collection)?;
    let session = session(state, headers, method, repo).await?;
    if !Opening::Ownership.decide(session.permission).is_allowed() {
        return Err(XrpcError::forbidden(NOT_LABEL_AUTHORITY));
    }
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
            Ok(object) => match serving_object(ledger.git, &address, object) {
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
    let def = typed::<LabelDefDraft>(record, &collection)?.parse(&collection)?;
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
        let (_, tip, head) = ledger.write(
            cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        Ok(wrote(ledger.repo, &address, produces, &head).by(tip))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestDeclaration {
    owner: OwnerDid,
    name: RepoName,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    declaration: ManifestDeclaration,
    #[serde(default)]
    spindle: Option<ServiceDid>,
    #[serde(default)]
    description: Option<RepoDescription>,
    #[serde(default)]
    website: Option<url::Url>,
    #[serde(default)]
    topics: Option<RepoTopics>,
    #[serde(default)]
    source: Option<ManifestSource>,
    #[serde(rename = "contributionPolicy", default)]
    contribution_policy: Option<ContributionPolicy>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
}

/// The live manifest read off the chain, decoded leniently the way the
/// stored ticket is: the knot wrote it, so an unknown field is a newer knot.
#[derive(Deserialize)]
struct StoredManifest {
    declaration: StoredDeclaration,
    #[serde(rename = "contributionPolicy", default)]
    contribution_policy: Option<ContributionPolicy>,
}

#[derive(Deserialize)]
struct StoredDeclaration {
    owner: OwnerDid,
    name: RepoName,
}

fn stored_manifest_of<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
    object: CobId,
    live: &SocialObject,
) -> Result<StoredManifest, XrpcError> {
    let version = live
        .version()
        .ok_or_else(|| XrpcError::internal("A live manifest is missing its version"))?;
    let body = tree_body(
        &CobStore::new(ledger.git),
        &collection_type(address.collection()),
        object,
        version,
    )?
    .ok_or_else(|| XrpcError::internal("A live manifest is missing its record bytes"))?;
    serde_ipld_dagcbor::from_slice(body.as_bytes())
        .map_err(|error| XrpcError::internal(format!("The manifest record doesn't parse: {error}")))
}

const SETTINGS_DENIED: &str = "settings belong to the repository's owner alone";

pub(crate) fn settings_authority(permission: ContributionPermission) -> Result<(), XrpcError> {
    Opening::Ownership
        .decide(permission)
        .is_allowed()
        .then_some(())
        .ok_or_else(|| XrpcError::forbidden(SETTINGS_DENIED))
}

#[derive(Default, Clone)]
struct ManifestEffects {
    rename: Option<(RepoRkey, RepoName)>,
    policy: Option<ContributionPolicy>,
}

struct ManifestPlan {
    /// The draft already matches the live record, so the plan has no effects
    /// and no write left to do.
    reply: Option<Written>,
    effects: ManifestEffects,
    object: CobId,
    from: RecordCid,
    record: RecordBody,
}

/// The settings write validates the whole draft against the live record
/// before any of it takes effect: the rename and the policy are applied to
/// the registry, and only then is the manifest record itself written with
/// the new values.
fn manifest_plan<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    cx: &WriteContext<'_>,
    address: &RecordAddress,
    from: RecordCid,
    draft: ManifestDraft,
) -> Result<ManifestPlan, XrpcError> {
    settings_authority(cx.permission())?;
    let (object, live) = standing(ledger, address)?;
    let stored = stored_manifest_of(ledger, address, object, &live)?;
    if stored.declaration.owner != draft.declaration.owner {
        return Err(XrpcError::invalid_request(format!(
            "the repository's owner is set at creation: the manifest declares {}, and the \
             edit declares {}",
            stored.declaration.owner, draft.declaration.owner,
        )));
    }
    let mut effects = ManifestEffects::default();
    if stored.declaration.name != draft.declaration.name {
        let name = draft.declaration.name.clone();
        RepoRkey::new(name.as_str())
            .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
        let rkey = RepoRkey::new(name.as_str().to_lowercase())
            .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
        match ready(
            ledger
                .state
                .index
                .resolve_repo(&stored.declaration.owner, &rkey),
            "registry",
        )? {
            Some(existing) if existing != *ledger.repo => {
                return Err(XrpcError::conflict(format!(
                    "the record key {rkey} already belongs to another repository"
                )));
            }
            _ => effects.rename = Some((rkey, name)),
        }
    }
    match (stored.contribution_policy, draft.contribution_policy) {
        (Some(_), None) => {
            return Err(XrpcError::invalid_request(
                "clearing the manifest's contributionPolicy isn't supported; set it to a policy",
            ));
        }
        (old, Some(new)) if old != Some(new) => effects.policy = Some(new),
        _ => {}
    }
    let record = ManifestRecord::new(
        stored.declaration.owner.clone(),
        draft.declaration.name.clone(),
        ManifestMeta {
            spindle: draft.spindle,
            description: draft.description,
            website: draft.website,
            topics: draft.topics,
            source: draft.source,
            contribution_policy: draft.contribution_policy,
        },
        live.created_at(),
        cx.actor().clone(),
    )?
    .body()?;
    let produces = record.cid();
    if live.version() == Some(produces) && from == produces {
        return Ok(ManifestPlan {
            reply: Some(wrote(ledger.repo, address, produces, &ledger.head()?)),
            effects: ManifestEffects::default(),
            object,
            from,
            record,
        });
    }
    Ok(ManifestPlan {
        reply: None,
        effects,
        object,
        from,
        record,
    })
}

async fn manifest_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let (repo, rkey, from) = swap.edit_of(&manifest_collection())?;
    if rkey.as_str() != MANIFEST_RKEY {
        return Err(XrpcError::invalid_request(format!(
            "the manifest's record key is `{MANIFEST_RKEY}`, and this knot won't write it as \
             {rkey}",
        )));
    }
    let collection = manifest_collection();
    let draft = typed::<ManifestDraft>(record, &collection)?;
    kind_matches(draft.kind.as_ref(), &collection)?;
    let address = RecordAddress::new(collection, rkey);
    let session = session(state, headers, method, repo).await?;
    let signer = state.secrets.signer(&state.knot_did)?;
    let state = Arc::clone(state);
    let Session {
        actor,
        repo,
        permission,
        now,
    } = session;
    let home = CobHome::from(&state.knot_did);
    let planned = address.clone();
    let written = run_blocking(move || -> Result<Written, XrpcError> {
        let _repo_guard = state.cob_locks.repo(&repo);
        let _meta_guard = state.cob_locks.meta();
        let _social_guard = state.index.guard_social(&repo)?;
        let git = state.layout.open(&repo)?;
        let meta = Repo::open(&state.meta_path)?;
        let ledger = Ledger {
            state: &state,
            git: &git,
            repo: &repo,
            signer: &signer,
            now,
        };
        let cx = WriteContext::new(&actor, &repo, permission);
        let plan = manifest_plan(&ledger, &cx, &planned, from, draft)?;
        let ManifestPlan {
            reply,
            effects,
            object,
            from,
            record,
        } = plan;
        if let Some(reply) = reply {
            return Ok(reply);
        }
        let ManifestEffects { rename, policy } = effects;
        if rename.is_some() || policy.is_some() {
            let owner = match state.index.owner_of(&repo) {
                Resolved::Ready(Some(owner)) => owner,
                Resolved::Ready(None) => {
                    return Err(XrpcError::not_found("no such repository on this knot"));
                }
                Resolved::Warming => {
                    return Err(XrpcError::warming(
                        "registry projection is still warming, please retry shortly",
                    ));
                }
            };
            if let Some((rkey, name)) = rename {
                crate::repos::rename_in_registry(
                    &meta,
                    &home,
                    owner.clone(),
                    &repo,
                    rkey,
                    name,
                    &signer,
                    now,
                )?;
            }
            if let Some(policy) = policy {
                crate::repos::set_policy_in_registry(
                    &meta, &home, owner, &repo, policy, &signer, now,
                )?;
            }
        }
        let produces = record.cid();
        let change: ManifestChange = SocialChange::Edit {
            editing: Editing {
                author: actor.clone(),
                from,
                produces,
                edited_at: now,
            },
            body: Manifest,
        };
        let (_, _, head) = ledger.write(
            &cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        state.index.refresh_registry().map_err(|error| {
            XrpcError::internal(format!(
                "repo {repo} took new settings but registry projection refresh failed: {error}"
            ))
        })?;
        Ok(wrote(&repo, &address, produces, &head))
    })
    .await?;
    Ok(Json(written).into_response())
}

fn require_commit<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    oid: Oid,
    what: &str,
) -> Result<(), XrpcError> {
    ledger.git.find_commit(oid).map(|_| ()).map_err(|_| {
        XrpcError::invalid_request(format!(
            "the patch's {what} {oid} isn't a commit in this repository"
        ))
    })
}

fn require_ancestor<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    base: Oid,
    head: Oid,
) -> Result<(), XrpcError> {
    if ledger
        .git
        .merge_base(base, head)
        .map_err(XrpcError::from)?
        != Some(base)
    {
        return Err(XrpcError::invalid_request(format!(
            "a patch is the range {}..{}, and its base isn't an ancestor of its head",
            base, head,
        )));
    }
    Ok(())
}

fn pinned<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
    range: CommitRange,
    stage: &'static str,
) {
    [range.base, range.head]
        .into_iter()
        .try_for_each(|commit| {
            let name = crate::git::keep_ref(ledger.repo, address, commit)?;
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
        .inspect_err(|error| {
            tracing::warn!(
                repo = %ledger.repo,
                %error,
                "A patch's keep refs wouldn't write {stage}; the boot pass retries them"
            )
        })
        .ok();
}

#[derive(Deserialize)]
struct StoredPatch {
    base: OidDraft,
    head: OidDraft,
}

fn patch_ends(git: &Repo, address: &RecordAddress) -> Result<CommitRange, XrpcError> {
    let tip = chain::tip(git)?
        .ok_or_else(|| XrpcError::internal("a repository with a live patch has its chain tip"))?;
    let tree = chain::load_tree(git, &tip);
    let store = knot_record::blocks::GitBlocks::at(git, tip.blocks);
    let bytes = futures::executor::block_on(async {
        let cid = tree
            .get(address.mst_key().as_str())
            .await
            .map_err(|error| XrpcError::internal(error.to_string()))?
            .ok_or_else(|| {
                XrpcError::internal("a patch that passed its liveness check has a serving leaf")
            })?;
        store
            .get(&cid)
            .await
            .map_err(|error| XrpcError::internal(error.to_string()))?
            .ok_or_else(|| XrpcError::internal("a serving patch's block is missing"))
    })?;
    let stored: StoredPatch = serde_ipld_dagcbor::from_slice(bytes.as_ref())
        .map_err(|error| XrpcError::internal(format!("a patch record doesn't parse: {error}")))?;
    Ok(CommitRange {
        base: stored.base.oid,
        head: stored.head.oid,
    })
}

fn patch_ticket<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    ticket_address: &RecordAddress,
) -> Result<(), XrpcError> {
    if live_record_at(ledger, ticket_address)?.parent().is_some() {
        return Err(XrpcError::invalid_request(format!(
            "a patch's ticket must be a top-level ticket, and {} isn't",
            ticket_address.at_uri(ledger.repo)
        )));
    }
    Ok(())
}

async fn patch_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = patch_collection();
    let parsed = typed::<PatchDraft>(record, &collection)?.parse(&collection)?;
    let session = session(state, headers, method, repo).await?;
    open_patch(state, session, parsed).await
}

async fn open_patch<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    session: Session,
    parsed: ParsedPatch,
) -> Result<Response, XrpcError> {
    let collection = patch_collection();
    let ticket_address = RecordAddress::new(
        ticket_collection(),
        RecordRkey::minted(parsed.ticket.clone()),
    );
    let record = PatchRecord::new(
        parsed.ticket.clone(),
        parsed.range,
        parsed.source,
        session.now,
        session.actor.clone(),
    )?
    .body()?;
    let produces = record.cid();
    let key = RecordRkey::new(produces.to_string()).map_err(|error| {
        XrpcError::internal(format!(
            "a patch's record key is its record's CID, and {produces} wouldn't parse as one: \
             {error}"
        ))
    })?;
    let address = RecordAddress::new(collection.clone(), key);
    open_at(
        state,
        session,
        address.clone(),
        Some(ticket_address.clone()),
        record,
        Patch,
        move |ledger, _cx| match object_at(ledger.state, ledger.repo, &address) {
            Ok(object) => match serving_object(ledger.git, &address, object) {
                Ok(Some(live)) => {
                    let serving = live.version().ok_or_else(|| {
                        XrpcError::internal("a serving patch is missing its version")
                    })?;
                    if serving != produces {
                        return Err(XrpcError::internal(format!(
                            "the patch at {} serves version {serving} under the key of \
                             {produces}, and a patch's key is its own record's CID",
                            address.at_uri(ledger.repo)
                        )));
                    }
                    Ok(Some(wrote(
                        ledger.repo,
                        &address,
                        produces,
                        &ledger.head()?,
                    )))
                }
                Ok(None) => Err(XrpcError::conflict(format!(
                    "a patch was erased at {}, and an erased patch's key stays retired",
                    address.at_uri(ledger.repo)
                ))),
                Err(interrupted) => Err(interrupted),
            },
            Err(missing) if missing.status() == http::StatusCode::NOT_FOUND => {
                patch_ticket(ledger, &ticket_address)?;
                require_commit(ledger, parsed.range.base, "base")?;
                require_commit(ledger, parsed.range.head, "head")?;
                require_ancestor(ledger, parsed.range.base, parsed.range.head)?;
                pinned(ledger, &address, parsed.range, "after the open");
                Ok(None)
            }
            Err(other) => Err(other),
        },
    )
    .await
}

pub(crate) const SUBMIT_PATCH_ROUTE: &str = "/xrpc/org.tangled.review.submitPatch";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitPatchInput {
    repo: RepoDid,
    patch: SubmitPatchDraft,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SubmitPatchDraft {
    #[serde(deserialize_with = "deserialize_tid")]
    ticket: Tid,
    base: OidDraft,
    head: OidDraft,
    source_repo: RepoDid,
    #[serde(default)]
    source_branch: Option<BranchName>,
}

pub(crate) async fn submit_patch<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let SubmitPatchInput { repo, patch } = decode::<SubmitPatchInput>(&body)?;
    let session = session(&state, &headers, &method, repo.clone()).await?;
    if matches!(Patch::OPENING.decide(session.permission()), Decision::Deny) {
        return Err(rejected(CobError::CreateRejected {
            actor: session.actor.clone(),
            type_name: <SocialChange<Patch> as ChangePayload>::type_name(),
            permission: session.permission(),
        }));
    }
    let range = CommitRange {
        base: patch.base.oid,
        head: patch.head.oid,
    };
    let ticket_address = RecordAddress::new(
        ticket_collection(),
        RecordRkey::minted(patch.ticket.clone()),
    );
    let same_repo = patch.source_repo == repo;
    let should_fetch = in_ledger(&state, session.clone(), move |ledger, _| {
        patch_ticket(ledger, &ticket_address)?;
        require_commit(ledger, range.base, "base")?;
        Ok(!same_repo && !ledger.git.contains(range.head))
    })
    .await?;
    if should_fetch {
        crate::forks::fetch_commit(&state, &repo, &patch.source_repo, range.head).await?;
    }
    open_patch(
        &state,
        session,
        ParsedPatch {
            ticket: patch.ticket,
            range,
            source: patch.source_branch.map(|branch| PatchSource {
                repo: patch.source_repo,
                branch,
            }),
        },
    )
    .await
}

const COB_VERSIONS_DEFAULT: usize = 100;

const COB_VERSIONS_MAX: usize = 500;

// not `query::Order`, which defaults to desc while this list reads oldest first
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum VersionOrder {
    #[default]
    OldestFirst,
    NewestFirst,
}

impl<'de> Deserialize<'de> for VersionOrder {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "" | "asc" => Ok(Self::OldestFirst),
            "desc" => Ok(Self::NewestFirst),
            _ => Err(serde::de::Error::custom("order must be 'asc' or 'desc'")),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct VersionsQuery {
    pub(crate) uri: AtUri<String>,
    #[serde(default)]
    pub(crate) limit: crate::query::Limit<COB_VERSIONS_DEFAULT, COB_VERSIONS_MAX>,
    #[serde(default)]
    pub(crate) cursor: crate::query::Offset,
    #[serde(default)]
    pub(crate) order: VersionOrder,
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
    total: usize,
    versions: Vec<Version>,
}

pub(crate) async fn list_record_versions<H: HttpTransport, C: Clock>(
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
    let newest_first = query.order == VersionOrder::NewestFirst;
    let type_name = knot_types::TypeName::new(collection.as_str())
        .map_err(|_| XrpcError::invalid_request("The URI's collection isn't a type name"))?;
    let (versions, total) = run_blocking(move || {
        let git = index_state.layout.open(&repo)?;
        let store = CobStore::new(&git);
        let delta =
            store.changes_of(&type_name, object, knot_cob::HistoryModel::Convergent, None)?;
        let changes = &delta.changes;
        let total = crate::query::Total::new(changes.len());
        let end = cursor.get().saturating_add(limit.get()).min(changes.len());
        let nth = |at: usize| {
            if newest_first {
                changes.len() - 1 - at
            } else {
                at
            }
        };
        (cursor.get()..end)
            .map(|at| &changes[nth(at)])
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
            total: total.get(),
            versions,
        },
        response_limit,
    )
}

pub(crate) const MERGE_PATCH_ROUTE: &str = "/xrpc/org.tangled.review.mergePatch";

const MERGE_DENIED: &str = "merging belongs to the repository's owner and collaborators";

const MERGE_LANDING_ATTEMPTS: usize = 16;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergePatchInput {
    repo: RepoDid,
    patch: RecordRkey,
}

struct MergeMove {
    branch: knot_types::RefName,
    old: Oid,
    new: Oid,
}

struct CompletedMove {
    branch: knot_types::RefName,
    old: Oid,
    new: Oid,
    editor: AccountDid,
}

impl CompletedMove {
    fn by(editor: AccountDid, moved: &MergeMove) -> Self {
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
struct MergePatchOutput {
    tip: Oid,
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

fn move_branch(git: &Repo, moved: &MergeMove) -> Result<(), knot_git::GitError> {
    git.update_ref(&knot_git::RefUpdate::Update {
        name: moved.branch.clone(),
        old: moved.old,
        new: moved.new,
    })
}

struct LiveTicket {
    address: RecordAddress,
    object: CobId,
    live: SocialObject,
}

#[derive(Deserialize)]
struct StoredTicket {
    title: StoredTitle,
    #[serde(default)]
    body: Option<StoredBody>,
    #[serde(rename = "tangledLabels", default)]
    tangled_labels: Option<Vec<LabelToken>>,
    #[serde(rename = "targetBranch", default)]
    target_branch: Option<TargetBranch>,
    #[serde(default)]
    mentions: Option<Vec<AccountDid>>,
    #[serde(default)]
    references: Option<Vec<AtUri<String>>>,
}

#[derive(Deserialize)]
struct StoredTitle {
    text: RecordTicketTitle,
}

#[derive(Deserialize)]
struct StoredBody {
    text: MarkdownBody,
    #[serde(default)]
    blobs: Option<Vec<knot_record::attachment::Attachment>>,
}

fn stored_ticket_of(git: &Repo, ticket: &LiveTicket) -> Result<StoredTicket, XrpcError> {
    let version = ticket
        .live
        .version()
        .ok_or_else(|| XrpcError::internal("A live ticket is missing its version"))?;
    let body = tree_body(
        &CobStore::new(git),
        &collection_type(ticket.address.collection()),
        ticket.object,
        version,
    )?
    .ok_or_else(|| XrpcError::internal("A live ticket is missing its record bytes"))?;
    serde_ipld_dagcbor::from_slice(body.as_bytes())
        .map_err(|error| XrpcError::internal(format!("The ticket record doesn't parse: {error}")))
}

fn merge_target(git: &Repo, stored: &StoredTicket) -> Option<RefName> {
    stored
        .target_branch
        .as_ref()
        .map(TargetBranch::head_ref)
        .or_else(|| git.default_branch())
}

fn complete_ticket<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    cx: &WriteContext<'_>,
    ticket: &LiveTicket,
) -> Result<(), XrpcError> {
    let from = ticket
        .live
        .version()
        .ok_or_else(|| XrpcError::internal("A live ticket is missing its version"))?;
    let stored = stored_ticket_of(ledger.git, ticket)?;
    let unusable = |what: &'static str| {
        move |error| XrpcError::internal(format!("The ticket's {what} is unusable: {error}"))
    };
    let StoredTicket {
        title,
        body,
        tangled_labels,
        target_branch,
        mentions,
        references,
    } = stored;
    let (text, attachments) = match body {
        Some(body) => (Some(body.text), body.blobs),
        None => (None, None),
    };
    let prose = Prose::new(title.text, text, mentions, references).map_err(unusable("prose"))?;
    let (record, body) = ticket_body_of(
        prose,
        TicketState::Completed,
        tangled_labels,
        target_branch,
        attachments,
        ticket.live.created_at(),
        cx.actor().clone(),
    )?;
    let produces = record.cid();
    let change: TicketChange = SocialChange::Edit {
        editing: Editing {
            author: cx.actor().clone(),
            from,
            produces,
            edited_at: ledger.now,
        },
        body,
    };
    ledger.write(
        cx,
        &ticket.address,
        change,
        Doing::Edit {
            object: ticket.object,
            from,
            body: &record,
        },
    )?;
    Ok(())
}

fn committer_at<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    now: UnixSeconds,
) -> knot_git::Identity {
    knot_git::Identity {
        name: state.committer.name.clone(),
        email: state.committer.email.clone(),
        time: now,
        offset_seconds: 0,
    }
}

fn committer_of<H: HttpTransport, C: Clock>(ledger: &Ledger<'_, H, C>) -> knot_git::Identity {
    committer_at(ledger.state, ledger.now)
}

/// The merge a patch landing takes, without any of its writes: fast-forward
/// when the tip already sits under the head, the tip itself when the head is
/// already in, and a replay of the range's commits onto the tip otherwise.
/// The replay writes the commits it lands into the object store, where they
/// stay unreachable until a real merge lands them.
pub(crate) fn merge_dry_run(
    git: &Repo,
    committer: &knot_git::Identity,
    tip: Oid,
    range: CommitRange,
) -> Result<Oid, knot_git::ReplayError> {
    match git.merge_base(tip, range.head)? {
        Some(merged) if merged == tip => Ok(range.head),
        Some(merged) if merged == range.head => Ok(tip),
        _ => knot_git::replay_onto(git, tip, range, committer),
    }
}

fn merge_outcome<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    committer: &knot_git::Identity,
    tip: Oid,
    range: CommitRange,
) -> Result<Oid, XrpcError> {
    merge_dry_run(ledger.git, committer, tip, range).map_err(replay_refused)
}

fn merge_pair<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    cx: &WriteContext<'_>,
    ticket: &LiveTicket,
    range: CommitRange,
    branch: knot_types::RefName,
) -> Result<MergeMove, XrpcError> {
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
    let committer = committer_of(ledger);
    let mut completed = false;
    for attempt in 0..MERGE_LANDING_ATTEMPTS {
        let tip = crate::merge::branch_tip(ledger.git, &branch)?;
        let merged_at = merge_outcome(ledger, &committer, tip, range)?;
        if !completed {
            complete_ticket(ledger, cx, ticket)?;
            completed = true;
        }
        let moved = MergeMove {
            branch: branch.clone(),
            old: tip,
            new: merged_at,
        };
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
                         completed ticket stands, and the boot pass finishes the move",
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
    moved: &MergeMove,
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

fn ticket_of_patch<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    patch_live: &SocialObject,
) -> Result<LiveTicket, XrpcError> {
    let address = patch_live.parent().cloned().ok_or_else(|| {
        XrpcError::internal("A patch's parent is its ticket, and this patch has none")
    })?;
    let (object, live) = standing(ledger, &address)?;
    Ok(LiveTicket {
        address,
        object,
        live,
    })
}

fn mend_patch<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
) -> Result<Option<CompletedMove>, XrpcError> {
    let range = patch_ends(ledger.git, address)?;
    let (_, patch_live) = standing(ledger, address)?;
    let live = ticket_of_patch(ledger, &patch_live)?;
    let ticket = opened_ticket(ledger, live.object)?;
    if ticket.state != TicketState::Completed {
        return Ok(None);
    }
    pinned(ledger, address, range, "at boot");
    let stored = stored_ticket_of(ledger.git, &live)?;
    let branch = merge_target(ledger.git, &stored).ok_or_else(|| {
        XrpcError::internal("A completed patch's repository has no default branch")
    })?;
    let tip = crate::merge::branch_tip(ledger.git, &branch)?;
    let merged_at = merge_outcome(ledger, &committer_of(ledger), tip, range)?;
    let moved = MergeMove {
        branch,
        old: tip,
        new: merged_at,
    };
    match finish_move(ledger, &moved) {
        Ok(true) => Ok(Some(CompletedMove::by(live.live.editor().clone(), &moved))),
        Ok(false) => Ok(None),
        Err(error) => {
            tracing::warn!(
                repo = %ledger.repo,
                %error,
                "A completed patch's branch move didn't finish; the next boot retries it"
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
    let patches = ready(
        state.index.social_of_kind(repo, &patch_collection()),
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
    Ok(patches
        .iter()
        .filter_map(|object| {
            warned(
                repo,
                "A patch's address wouldn't resolve off the projection at boot",
                ready(state.index.social_address_of(repo, *object), "social"),
            )
            .flatten()
            .map(|address| (object, address))
        })
        .filter_map(|(object, address)| {
            warned(
                repo,
                "A patch wouldn't materialize at boot, so its keep refs and branch moves wait",
                state_at(&git, &address, *object).map(|(state, _)| state.object().cloned()),
            )
            .map(|_| address)
        })
        .filter_map(|address| {
            warned(
                repo,
                "A patch wouldn't reconcile at boot; the next boot retries it",
                mend_patch(&ledger, &address),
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

fn patch_not_found(rkey: &RecordRkey) -> XrpcError {
    XrpcError::named(
        http::StatusCode::NOT_FOUND,
        "PatchNotFound",
        format!("no org.tangled.review.patch record stands under the key {rkey}"),
    )
}

pub(crate) struct LivePatch {
    pub(crate) range: CommitRange,
    /// The ticket's target branch, or the repository's default branch; a
    /// caller who sends a branch of its own overrides this.
    pub(crate) target: Option<RefName>,
}

fn live_patch<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    git: &Repo,
    repo: &RepoDid,
    rkey: &RecordRkey,
) -> Result<LivePatch, XrpcError> {
    let address = RecordAddress::new(patch_collection(), rkey.clone());
    let object = match object_at(state, repo, &address) {
        Ok(object) => object,
        Err(missing) if missing.status() == http::StatusCode::NOT_FOUND => {
            return Err(patch_not_found(rkey));
        }
        Err(other) => return Err(other),
    };
    let live = serving_object(git, &address, object)?.ok_or_else(|| patch_not_found(rkey))?;
    let range = patch_ends(git, &address)?;
    let ticket_branch = match live.parent() {
        Some(ticket) => ticket_target(state, git, repo, ticket)?,
        None => None,
    };
    let target = ticket_branch.or_else(|| git.default_branch());
    Ok(LivePatch { range, target })
}

fn ticket_target<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    git: &Repo,
    repo: &RepoDid,
    address: &RecordAddress,
) -> Result<Option<RefName>, XrpcError> {
    let object = match object_at(state, repo, address) {
        Ok(object) => object,
        Err(missing) if missing.status() == http::StatusCode::NOT_FOUND => return Ok(None),
        Err(other) => return Err(other),
    };
    let live = match serving_object(git, address, object)? {
        Some(live) => live,
        None => return Ok(None),
    };
    let stored = stored_ticket_of(
        git,
        &LiveTicket {
            address: address.clone(),
            object,
            live,
        },
    )?;
    Ok(merge_target(git, &stored))
}

pub(crate) enum PatchMerge {
    Clean,
    /// The replay stops at the first file that changed on the target branch
    /// too, so one conflict is all it can report.
    Conflict {
        path: RepoPath,
    },
}

pub(crate) async fn check_patch_merge<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
    rkey: &RecordRkey,
    branch: Option<BranchName>,
) -> Result<PatchMerge, XrpcError> {
    warm_social(state, repo).await?;
    let index_state = Arc::clone(state);
    let layout = state.layout.clone();
    let repo = repo.clone();
    let rkey = rkey.clone();
    let override_branch = branch.map(|branch| branch.head_ref());
    let committer = committer_at(state, state.now());
    run_blocking(move || {
        let git = layout.open(&repo)?;
        let patch = live_patch(&index_state, &git, &repo, &rkey)?;
        let branch = override_branch.or(patch.target).ok_or_else(|| {
            XrpcError::invalid_request(
                "the repository has no default branch to check against, and the patch's \
                 ticket cites no target branch",
            )
        })?;
        let tip = crate::merge::branch_tip(&git, &branch)?;
        match merge_dry_run(&git, &committer, tip, patch.range) {
            Ok(_) => Ok(PatchMerge::Clean),
            Err(knot_git::ReplayError::Conflict { path }) => Ok(PatchMerge::Conflict { path }),
            Err(knot_git::ReplayError::Vanished { .. } | knot_git::ReplayError::Cycle) => Err(
                XrpcError::internal("the patch's history can't be ordered for a replay"),
            ),
            Err(knot_git::ReplayError::Git(error)) => Err(XrpcError::from(error)),
        }
    })
    .await
}
pub(crate) async fn merge_pull<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let input = decode::<MergePatchInput>(&body)?;
    let address = RecordAddress::new(patch_collection(), input.patch);
    let session = session(&state, &headers, &method, input.repo.clone()).await?;
    crate::authorize_push(&state, &session.actor, &input.repo, MERGE_DENIED).await?;
    let moved_refs = Arc::new(Mutex::new(Vec::<CompletedMove>::new()));
    let sink = Arc::clone(&moved_refs);
    let outcome = on_repo(&state, session, move |ledger, cx| {
        let (_, patch_live) = standing(ledger, &address)?;
        let range = patch_ends(ledger.git, &address)?;
        let live = ticket_of_patch(ledger, &patch_live)?;
        let ticket = opened_ticket(ledger, live.object)?;
        match ticket.state {
            TicketState::Completed => {
                return Err(XrpcError::named(
                    http::StatusCode::CONFLICT,
                    "AlreadyMerged",
                    format!("patch at {} is already merged", address.at_uri(ledger.repo)),
                ));
            }
            TicketState::Closed => {
                return Err(XrpcError::named(
                    http::StatusCode::CONFLICT,
                    "ClosedTicket",
                    format!(
                        "the patch at {} is on a closed ticket",
                        address.at_uri(ledger.repo),
                    ),
                ));
            }
            TicketState::Open => {}
        }
        let stored = stored_ticket_of(ledger.git, &live)?;
        let branch = merge_target(ledger.git, &stored).ok_or_else(|| {
            XrpcError::named(
                http::StatusCode::CONFLICT,
                "NoSuchBranch",
                "the repository has no default branch to merge into",
            )
        })?;
        let moved = merge_pair(ledger, cx, &live, range, branch)?;
        if moved.old != moved.new {
            sunk(&sink, CompletedMove::by(cx.actor().clone(), &moved));
        }
        Ok(MergePatchOutput {
            tip: moved.new,
            merged: vec![address.at_uri(ledger.repo)],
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
        "Post-receive after patch merge failed",
    )
    .await;
    outcome
}
