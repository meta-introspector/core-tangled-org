use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use cid::Cid;
use http::HeaderMap;
use jacquard_common::types::tid::Ticker;
use knot_acl::{ContributeGrant, KnotAcl, Member, ReadGrant, RepoAccess, Viewer};
use knot_cob::{
    Approved, ChangePayload, CobError, CobHome, CobStore, Materialized, Record, WriteContext,
};
use knot_cobs::{
    Artifact, Comment, Creation, Editing, Erasure, IndexerList, IndexerListChange, LabelDef,
    LabelDefChange, Manifest, ManifestChange, Opening, Patch, Reaction, SocialBody, SocialChange,
    SocialCob, SocialObject, Ticket, TicketChange,
};
use knot_git::{CommitRange, Repo};
use knot_index::{Resolved, SocialEntry, SocialView};
use knot_record::Prose;
use knot_record::artifact::{ArtifactBlob, ArtifactRecord, artifact_collection};
use knot_record::chain::{self, RecordOp};
use knot_record::comment::{
    COMMIT_EMBED_TYPE, CommentMarkup, CommentRecord, CommentRef, comment_collection,
};
use knot_record::indexers::{
    INDEXERS_RKEY, IndexerEntry, IndexersRecord, indexers_collection, indexers_of,
};
use knot_record::label::{
    LabelColor, LabelDef as RecordLabelDef, LabelDefRecord, LabelName, LabelToken,
    label_def_collection,
};
use knot_record::manifest::{
    MANIFEST_RKEY, ManifestMeta, ManifestRecord, ManifestSource, RepoDescription, RepoTopics,
    manifest_collection,
};
use knot_record::pull::{PatchRecord, PatchSource, patch_collection};
use knot_record::reaction::{ReactionKind, ReactionRecord, reaction_collection};
use knot_record::ticket::{
    MAX_ASSIGNEES, MarkdownBody, TargetBranch, TicketRecord, TicketState,
    TicketTitle as RecordTicketTitle, ticket_collection,
};
use knot_resource::StructureBytes;
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, AtUri, Blocked, BranchName, ChangeId, CobId, ContributionPermission,
    ContributionPolicy, Decision, Indexers, MstKey, Oid, OwnerDid, RecordAddress, RecordBody,
    RecordCid, RecordCollection, RecordRkey, RepoDid, RepoName, RepoRkey, ServiceDid, SubjectNumber,
    Tid, TypeName, UnixMicros, UnixSeconds, Visibility,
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
const NOT_ASSIGN_AUTHORITY: &str = "Assignees belong to a maintainer";
const NOT_PATCH_AUTHORITY: &str = "Patches on a ticket belong to its author or a maintainer";
const STILL_MOVING: &str = "This repository is still moving to this knot, so it can't take new issues or pulls yet. Please try again in a few minutes.";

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

fn prose(title: String, body: Option<String>) -> Result<Prose, XrpcError> {
    let unusable = |what: &'static str| {
        move |error| XrpcError::invalid_request(format!("{what} is unusable: {error}"))
    };
    Ok(Prose::new(
        RecordTicketTitle::new(title).map_err(unusable("title"))?,
        body.map(MarkdownBody::new)
            .transpose()
            .map_err(unusable("body"))?,
    ))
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
    #[serde(default)]
    assignees: Option<Vec<AccountDid>>,
    #[serde(rename = "targetBranch", default)]
    target_branch: Option<TargetBranch>,
    #[serde(default)]
    labels: Option<serde::de::IgnoredAny>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
}

struct ParsedTicket {
    prose: Prose,
    state: Option<TicketState>,
    tangled_labels: Option<Vec<LabelToken>>,
    assignees: Option<Vec<AccountDid>>,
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
        let assignees = self.assignees.filter(|assignees| !assignees.is_empty());
        if let Some(assignees) = &assignees {
            if assignees.len() > MAX_ASSIGNEES {
                return Err(XrpcError::invalid_request(format!(
                    "{} assignees are over the {MAX_ASSIGNEES} limit",
                    assignees.len()
                )));
            }
            if assignees.iter().collect::<BTreeSet<_>>().len() != assignees.len() {
                return Err(XrpcError::invalid_request("assignees lists someone twice"));
            }
        }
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
            prose: prose(title, body)?,
            state: self.state,
            tangled_labels: self.tangled_labels,
            assignees,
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
        let bare =
            self.text.trim().is_empty() && self.blobs.as_ref().is_none_or(|blobs| blobs.is_empty());
        if bare {
            return Err(XrpcError::invalid_request(format!(
                "{whose} text is unusable: empty, with no attachments"
            )));
        }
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
    embed: Option<CommitEmbedInput>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommitEmbedInput {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    repo: RepoDid,
    commit: GitOidInput,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GitOidInput {
    #[serde(rename = "$type", default)]
    _kind: Option<serde::de::IgnoredAny>,
    oid: Oid,
}

struct ParsedComment {
    subject: CommentRef,
    reply_to: Option<CommentRef>,
    embed: Option<Oid>,
    markup: CommentMarkup,
}

impl CommentDraft {
    fn parse(self, written_to: &RepoDid) -> Result<ParsedComment, XrpcError> {
        kind_matches(self.kind.as_ref(), &comment_collection())?;
        let embed = self
            .embed
            .map(|embed| -> Result<Oid, XrpcError> {
                if let Some(kind) = embed.kind.filter(|kind| kind.as_str() != COMMIT_EMBED_TYPE) {
                    return Err(XrpcError::invalid_request(format!(
                        "this knot takes {COMMIT_EMBED_TYPE} as a comment embed, and the embed's \
                         $type is {kind}"
                    )));
                }
                on_this_knot(&embed.repo, written_to, "embedded commit")?;
                Ok(embed.commit.oid)
            })
            .transpose()?;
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
            embed,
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
struct ArtifactDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    subject: GitOidInput,
    name: String,
    artifact: ArtifactBlob,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
}

impl ArtifactDraft {
    fn parse(self) -> Result<(Oid, String, ArtifactBlob), XrpcError> {
        kind_matches(self.kind.as_ref(), &artifact_collection())?;
        Ok((self.subject.oid, self.name, self.artifact))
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
    #[serde(rename = "$type", default)]
    _kind: Option<serde::de::IgnoredAny>,
    oid: Oid,
}

struct ParsedPatch {
    ticket: RecordRkey,
    range: CommitRange,
    source: Option<PatchSource>,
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
    grant: &ReadGrant,
) -> Result<(), XrpcError> {
    let social = state.social.clone();
    let grant = grant.clone();
    run_blocking(move || social.of(&grant).ensure().map_err(XrpcError::from)).await
}

fn next_number(
    social: &SocialView<'_>,
    collection: &RecordCollection,
) -> Result<SubjectNumber, XrpcError> {
    ready(social.next_subject_number(collection), "social")?
        .ok_or_else(|| XrpcError::internal("This repository has numbered past what fits"))
}

fn object_at(social: &SocialView<'_>, address: &RecordAddress) -> Result<CobId, XrpcError> {
    ready(social.object_at(address), "social")?.ok_or_else(|| {
        XrpcError::not_found(format!("no record at {}", address.at_uri(social.repo())))
    })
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
    grant: &'a ReadGrant,
    signer: &'a dyn Signer,
    now: UnixSeconds,
}

impl<H: HttpTransport, C: Clock> Ledger<'_, H, C> {
    fn repo(&self) -> &RepoDid {
        self.grant.repo()
    }

    fn social(&self) -> SocialView<'_> {
        self.state.social.of(self.grant)
    }

    fn charge_for(&self, adding: StructureBytes, replaced: Option<CobId>) -> Result<(), XrpcError> {
        let current = ready(self.social().serving_bytes(), "social")?;
        let freed = replaced
            .map(|object| ready(self.social().serving_bytes_of(object), "social"))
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
        let feed = crate::firehose::feed_of(self.state, self.repo());
        let mut emit = feed.emit(self.repo(), self.now);
        let applied = futures::executor::block_on(chain::apply(
            self.git,
            self.repo(),
            &[(address.clone(), op)],
            self.signer,
            &mut *emit,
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
                    repo = %self.repo(),
                    uri = %address.at_uri(self.repo()),
                    %drift,
                    "Chain stood where the projection didn't expect it, so the write reconciled the chain to the projection before answering"
                );
                reconcile(self.state, self.git, self.grant, self.signer, self.now)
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
                self.social()
                    .refresh_object(type_name, object)
                    .map_err(XrpcError::from)?;
                Ok(done)
            })
            .inspect_err(|error| self.repair(error))
    }

    fn repair(&self, cause: &XrpcError) {
        match reconcile(self.state, self.git, self.grant, self.signer, self.now) {
            Ok(reconciled) => tracing::warn!(
                repo = %self.repo(),
                %cause,
                commits = reconciled.commits,
                "A social write failed after its change was committed, so the chain was \
                    reconciled to the projection"
            ),
            Err(error) => tracing::error!(
                repo = %self.repo(),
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
                    &CobHome::from(self.repo()),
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
                        &CobHome::from(self.repo()),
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

pub(crate) fn tree_body(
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
    extras: BTreeMap<Cid, Bytes>,
}

impl Kept {
    fn taking(mut self, key: MstKey, due: chain::Due) -> Self {
        self.due.insert(key, due);
        self
    }

    fn holding(mut self, cid: Cid, bytes: Bytes) -> Self {
        self.extras.insert(cid, bytes);
        self
    }
}

impl chain::Records for Kept {
    fn due(&self) -> &BTreeMap<MstKey, chain::Due> {
        &self.due
    }

    fn extra_blocks(&self) -> BTreeMap<Cid, Bytes> {
        self.extras.clone()
    }
}

pub(crate) struct Converted {
    pub(crate) version: crate::foster::SeededVersion,
    pub(crate) body: RecordBody,
    pub(crate) settled: knot_cobs::Settled,
}

pub(crate) fn convert_seeded(
    git: &Repo,
    repo: &RepoDid,
    signer: &dyn Signer,
) -> Result<Vec<Converted>, XrpcError> {
    let store = CobStore::new(git);
    let home = CobHome::from(repo);
    let seeded = crate::foster::seeded_versions(&store)?;
    let seed_type = crate::foster::seed_type_name();
    let mut settled = Vec::with_capacity(seeded.len());
    let mut numbers: BTreeMap<RecordCollection, SubjectNumber> = BTreeMap::new();
    let mut spent: BTreeMap<RecordCollection, BTreeMap<SubjectNumber, RecordAddress>> =
        BTreeMap::new();
    let mut homes: BTreeMap<RecordAddress, CobId> = BTreeMap::new();
    for (type_name, object) in store.cobs()? {
        if let Some(address) = knot_cobs::social_root_address(&store, &type_name, object)? {
            homes.entry(address).or_insert(object);
        }
        if let Some((state, _)) = knot_cobs::social_state(&store, &type_name, object)?
            && let Some(live) = state.object()
        {
            spent
                .entry(live.address().collection().clone())
                .or_default()
                .insert(live.number(), live.address().clone());
        }
    }
    for version in seeded {
        let seeds = crate::foster::seeds_of(&store, version.object)?;
        let first = seeds
            .first()
            .ok_or_else(|| XrpcError::internal("a seeded record has no seed"))?;
        let (author, created_at, seeded_number) =
            (first.author.clone(), first.created_at, first.number);
        let first_body = tree_body(&store, &seed_type, version.object, first.produces)?
            .ok_or_else(|| XrpcError::internal("a seeded record has no body"))?;
        let edits = seeds
            .windows(2)
            .map(|pair| {
                let body = tree_body(&store, &seed_type, version.object, pair[1].produces)?
                    .ok_or_else(|| XrpcError::internal("a seeded record has no body"))?;
                Ok((
                    Editing {
                        author: pair[1].author.clone(),
                        from: pair[0].produces,
                        produces: pair[1].produces,
                        edited_at: pair[1].created_at,
                    },
                    body,
                ))
            })
            .collect::<Result<Vec<_>, XrpcError>>()?;
        let body = tree_body(&store, &seed_type, version.object, version.produces)?
            .ok_or_else(|| XrpcError::internal("a seeded record has no body"))?;
        let taken = spent
            .entry(version.address.collection().clone())
            .or_default();
        let number = match seeded_number
            .filter(|number| taken.get(number).is_none_or(|at| at == &version.address))
        {
            _ if version.address.collection() == &ticket_collection() => {
                let rkey = version.address.rkey().as_str();
                let number = rkey
                    .parse()
                    .ok()
                    .and_then(SubjectNumber::new)
                    .filter(|number| number.get().to_string() == rkey)
                    .ok_or_else(|| {
                        XrpcError::bad_gateway(format!(
                            "a seeded ticket's rkey {rkey} isn't its subject number"
                        ))
                    })?;
                if taken.get(&number).is_some_and(|at| at != &version.address) {
                    return Err(XrpcError::conflict(format!(
                        "a seeded ticket at rkey {rkey} wants {number}, which is already spent"
                    )));
                }
                number
            }
            Some(number) => number,
            None => {
                let mut number = numbers
                    .get(version.address.collection())
                    .copied()
                    .unwrap_or(SubjectNumber::FIRST);
                while taken.contains_key(&number) {
                    number = number.after().ok_or_else(|| {
                        XrpcError::internal("a collection has numbered past what fits")
                    })?;
                }
                numbers.insert(
                    version.address.collection().clone(),
                    number.after().ok_or_else(|| {
                        XrpcError::internal("a collection has numbered past what fits")
                    })?,
                );
                number
            }
        };
        taken.insert(number, version.address.clone());
        let collection = version.address.collection().clone();
        let parent = seeded_parent(&version.address, repo, &first_body)?;
        let creation = Creation {
            address: version.address.clone(),
            author,
            number,
            parent,
            created_at,
            produces: first.produces,
        };
        let outcome = knot_cobs::settle_stored(
            &store,
            &home,
            repo,
            signer,
            &collection,
            homes.get(&version.address).copied(),
            creation,
            first_body,
            edits,
        )?
        .ok_or_else(|| {
            XrpcError::bad_gateway(format!(
                "the foster knot serves {collection} under an unknown history model"
            ))
        })?;
        settled.push(Converted {
            version,
            body,
            settled: outcome,
        });
    }
    Ok(settled)
}
fn seeded_parent(
    address: &RecordAddress,
    repo: &RepoDid,
    body: &RecordBody,
) -> Result<Option<RecordAddress>, XrpcError> {
    match address.collection() {
        collection
            if *collection == comment_collection() || *collection == reaction_collection() =>
        {
            let subject = knot_cobs::stored_subject(body).map_err(|error| {
                XrpcError::bad_gateway(format!(
                    "the foster knot serves {} whose subject won't decode: {error}",
                    address.at_uri(repo)
                ))
            })?;
            Ok(Some(subject.address().clone()))
        }
        _ => Ok(None),
    }
}

pub(crate) fn reconcile<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    grant: &ReadGrant,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<Reconciled, XrpcError> {
    let repo = grant.repo();
    let social = state.social.of(grant);
    social.refresh()?;
    let entries = ready(social.entries(), "social")?;
    let serving: Vec<(&SocialEntry, RecordCid)> = entries
        .iter()
        .filter_map(|entry| entry.state.serving().map(|version| (entry, version)))
        .collect();
    let store = CobStore::new(git);
    let leaves = futures::executor::block_on(chain::leaves(git))?;
    let mut collections: Vec<RecordCollection> = knot_cobs::social_collections().to_vec();
    let mut records = serving
        .iter()
        .try_fold(Kept::default(), |kept, (entry, version)| {
            let key = entry.address.mst_key();
            let leaf = leaves.get(&key).copied();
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
    let (fostered, extras) = fostered_state(&store, git, &leaves)?;
    let missing: Vec<RecordCollection> = fostered
        .iter()
        .map(|(_, collection, _)| collection.clone())
        .filter(|collection| !collections.contains(collection))
        .collect();
    collections.extend(missing);
    let erased: Vec<MstKey> = entries
        .iter()
        .filter(|entry| entry.state.erased())
        .map(|entry| entry.address.mst_key())
        .collect();
    let unheld: Vec<_> = fostered
        .into_iter()
        .filter(|(key, _, _)| !records.due.contains_key(key) && !erased.contains(key))
        .collect();
    records = unheld
        .into_iter()
        .fold(records, |records, (key, _, due)| records.taking(key, due));
    records = extras
        .into_iter()
        .fold(records, |records, (cid, bytes)| records.holding(cid, bytes));
    if chain::tip(git)?.is_none() && chain::Records::due(&records).is_empty() {
        return Ok(Reconciled { commits: 0 });
    }
    let feed = crate::firehose::feed_of(state, repo);
    let mut emit = feed.emit(repo, now);
    let chunks = futures::executor::block_on(chain::settle(
        git,
        repo,
        &collections,
        &records,
        signer,
        &mut *emit,
        now,
    ))?;
    emit.finish()?;
    Ok(Reconciled {
        commits: chunks.len(),
    })
}

type FosteredDue = (MstKey, RecordCollection, chain::Due);
type FosteredState = (Vec<FosteredDue>, BTreeMap<Cid, Bytes>);
type FosteredGraph = (Option<FosteredDue>, BTreeMap<Cid, Bytes>);

fn fostered_state(
    store: &CobStore,
    git: &Repo,
    leaves: &BTreeMap<MstKey, Cid>,
) -> Result<FosteredState, XrpcError> {
    let seed_type = crate::foster::seed_type_name();
    let held = chain::tip(git)?.map(|tip| knot_record::blocks::GitBlocks::at(git, tip.blocks));
    let graphs = crate::foster::seeded_versions(store)?
        .into_iter()
        .map(|version| fostered_graph(store, &seed_type, held.as_ref(), leaves, version))
        .collect::<Result<Vec<_>, XrpcError>>()?;
    Ok(graphs.into_iter().fold(
        (Vec::new(), BTreeMap::new()),
        |(mut dues, mut extras), (due, graph_extras)| {
            dues.extend(due);
            extras.extend(graph_extras);
            (dues, extras)
        },
    ))
}

fn fostered_graph(
    store: &CobStore,
    seed_type: &knot_types::TypeName,
    held: Option<&knot_record::blocks::GitBlocks>,
    leaves: &BTreeMap<MstKey, Cid>,
    version: crate::foster::SeededVersion,
) -> Result<FosteredGraph, XrpcError> {
    let key = version.address.mst_key();
    let bodies: Vec<RecordBody> = store
        .changes_of(
            seed_type,
            version.object,
            knot_cob::HistoryModel::Convergent,
            None,
        )?
        .changes
        .into_iter()
        .filter_map(|change| change.record.into_body())
        .collect();
    let leaf = leaves.get(&key).copied();
    let due = if leaf == Some(version.produces.cid()) {
        Some(chain::Due::Keep(version.produces))
    } else {
        bodies
            .iter()
            .find(|body| body.cid() == version.produces)
            .map(|body| chain::Due::Write(body.clone()))
            .or_else(|| leaf.and_then(RecordCid::new).map(chain::Due::Keep))
    };
    let extras = bodies
        .into_iter()
        .filter(|body| body.cid() != version.produces)
        .map(|body| (body.cid().cid(), Bytes::copy_from_slice(body.as_bytes())))
        .filter(|(cid, _)| !already_held(held, cid))
        .collect();
    Ok((
        due.map(|due| (key, version.address.collection().clone(), due)),
        extras,
    ))
}

fn already_held(held: Option<&knot_record::blocks::GitBlocks>, cid: &Cid) -> bool {
    use jacquard_repo::BlockStore as _;
    held.is_some_and(|blocks| {
        futures::executor::block_on(async { blocks.has(cid).await }).unwrap_or(false)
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

#[derive(Clone)]
pub(crate) struct Session {
    pub(crate) actor: AccountDid,
    grant: ReadGrant,
    permission: ContributionPermission,
    pub(crate) now: UnixSeconds,
}

impl Session {
    pub(crate) fn repo(&self) -> &RepoDid {
        self.grant.repo()
    }

    pub(crate) fn grant(&self) -> &ReadGrant {
        &self.grant
    }

    pub(crate) fn permission(&self) -> ContributionPermission {
        self.permission
    }

    pub(crate) fn require_contribution(self, act: &'static str) -> Result<Contributor, XrpcError> {
        match ContributeGrant::of(&self.grant, self.permission) {
            Some(grant) => Ok(Contributor { grant }),
            None => Err(XrpcError::forbidden(format!(
                "`{act}` belong to contributors this repo's policy allows, and it leaves \
                 you out; {COLLABORATE_REMEDY}"
            ))),
        }
    }
}

pub(crate) struct Contributor {
    pub(crate) grant: ContributeGrant,
}

fn require_native<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> Result<(), XrpcError> {
    if ready(state.index.is_fostered(repo), "registry")? {
        return Err(XrpcError::forbidden(
            "this repo is only fostered here. its records change on its origin knot",
        ));
    }
    Ok(())
}

pub(crate) async fn session<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
) -> Result<Session, XrpcError> {
    let authed = state
        .authenticate_write_for_repo(headers, method, &repo)
        .await?;
    require_native(state, &repo)?;
    let (actor, viewer) = crate::actor_and_viewer(authed);
    let grant = crate::reads::require_hosted(state, repo.clone(), &viewer)?;
    let permission = permission(state, &actor, &repo).await?;
    Ok(Session {
        actor,
        grant,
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
        grant,
        permission,
        now,
    } = session;
    run_blocking(move || {
        let repo = grant.repo();
        let _guard = state.cob_locks.repo(repo);
        let _guard = state.social.of(&grant).guard()?;
        let git = state.repos.open(&grant)?;
        let ledger = Ledger {
            state: &state,
            git: &git,
            grant: &grant,
            signer: &signer,
            now,
        };
        let cx = WriteContext::new(&actor, repo, permission);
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
    if rkey.is_some()
        && [
            ticket_collection(),
            comment_collection(),
            reaction_collection(),
            artifact_collection(),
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
    } else if collection == artifact_collection() {
        artifact_open(&state, &headers, &method, repo, record).await
    } else if collection == indexers_collection() {
        Err(XrpcError::invalid_request(
            "a private repo already has its indexer list, edit it with putRecord",
        ))
    } else if grant_of(&collection).is_some() {
        grant_open(&state, &headers, &method, repo, collection, rkey, record).await
    } else {
        Err(rejected_collection(&collection))
    }
}

async fn creator_session<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: AccountDid,
    viewer: &Viewer,
    repo: RepoDid,
    now: UnixSeconds,
) -> Result<Session, XrpcError> {
    let grant = crate::reads::require_hosted(state, repo.clone(), viewer)?;
    let permission = permission(state, &actor, &repo).await?;
    Ok(Session {
        actor,
        grant,
        permission,
        now,
    })
}

pub(crate) async fn open_manifest<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: AccountDid,
    viewer: &Viewer,
    repo: RepoDid,
    record: RecordBody,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let session = creator_session(state, actor, viewer, repo, now).await?;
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

pub(crate) async fn replace_manifest<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: AccountDid,
    repo: RepoDid,
    record: RecordBody,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let permission = permission(state, &actor, &repo).await?;
    let grant = crate::reads::require_hosted(state, repo.clone(), &Viewer::anonymous())?;
    let signer = state.secrets.signer(&state.knot_did)?;
    let state = Arc::clone(state);
    run_blocking(move || {
        let _repo_guard = state.cob_locks.repo(&repo);
        let _social_guard = state.social.of(&grant).guard()?;
        let git = state.repos.open(&grant)?;
        let ledger = Ledger {
            state: &state,
            git: &git,
            grant: &grant,
            signer: &signer,
            now,
        };
        let cx = WriteContext::new(&actor, &repo, permission);
        let address = RecordAddress::new(
            manifest_collection(),
            RecordRkey::new(MANIFEST_RKEY).expect("Manifest rkey is a valid record key"),
        );
        let (object, live) = standing(&ledger, &address)?;
        let from = live
            .version()
            .ok_or_else(|| XrpcError::internal("The live manifest is missing its version"))?;
        let produces = record.cid();
        if from == produces {
            return Ok(());
        }
        let change: ManifestChange = SocialChange::Edit {
            editing: Editing {
                author: actor.clone(),
                from,
                produces,
                edited_at: now,
            },
            body: Manifest,
        };
        ledger.write(
            &cx,
            &address,
            change,
            Doing::Edit {
                object,
                from,
                body: &record,
            },
        )?;
        Ok(())
    })
    .await
}

pub(crate) fn declared_policy<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    grant: &ReadGrant,
    signer: &dyn Signer,
) -> Result<Option<ContributionPolicy>, XrpcError> {
    let ledger = Ledger {
        state,
        git,
        grant,
        signer,
        now: state.now(),
    };
    let address = RecordAddress::new(
        manifest_collection(),
        RecordRkey::new(MANIFEST_RKEY).expect("Manifest rkey is a valid record key"),
    );
    let (object, live) = standing(&ledger, &address)?;
    Ok(stored_manifest_of(&ledger, &address, object, &live)?.contribution_policy)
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
    let collection = address.collection().clone();
    open_keyed(
        state,
        session,
        collection,
        |_| Ok(address),
        parent,
        record,
        body,
        admit,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn open_keyed<B, H, C, F, K>(
    state: &Arc<XrpcState<H, C>>,
    session: Session,
    collection: RecordCollection,
    key: K,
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
    K: FnOnce(SubjectNumber) -> Result<RecordAddress, XrpcError> + Send + 'static,
{
    let produces = record.cid();
    on_repo(state, session, move |ledger, cx| {
        if let Some(answered) = admit(ledger, cx)? {
            return Ok(answered);
        }

        let number = next_number(&ledger.social(), &collection)?;
        let address = key(number)?;
        let change = SocialChange::Open {
            creation: Creation {
                address: address.clone(),
                author: cx.actor().clone(),
                number,
                parent,
                created_at: ledger.now,
                produces,
            },
            body,
        };
        let (_, tip, head) = ledger.write(cx, &address, change, Doing::Open { body: &record })?;
        Ok(wrote(ledger.repo(), &address, produces, &head).by(tip))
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
        let object = ready(ledger.social().object_at(&address), "social")?.ok_or_else(|| {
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

#[allow(clippy::too_many_arguments)]
fn ticket_body_of(
    prose: Prose,
    state: TicketState,
    tangled_labels: Option<Vec<LabelToken>>,
    assignees: Option<Vec<AccountDid>>,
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
        assignees.clone(),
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
            assignees,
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
    let assigning = parsed.assignees.is_some();
    let (record, ticket) = ticket_body_of(
        parsed.prose,
        wanted,
        parsed.tangled_labels,
        parsed.assignees,
        parsed.target_branch,
        parsed.blobs,
        session.now,
        session.actor.clone(),
    )?;
    open_keyed(
        state,
        session,
        collection.clone(),
        move |number| {
            RecordRkey::new(number.get().to_string())
                .map(|rkey| RecordAddress::new(collection, rkey))
                .map_err(|error| {
                    XrpcError::internal(format!("a ticket number isn't a record key: {error}"))
                })
        },
        None,
        record,
        ticket,
        move |ledger, cx| {
            // a ticket opened before the foster's tickets come home would take a number one of them holds
            if crate::handover::pending(ledger.state, ledger.repo()) {
                return Err(XrpcError::conflict(STILL_MOVING));
            }
            if assigning && !cx.permission().moderates().is_allowed() {
                return Err(XrpcError::forbidden(NOT_ASSIGN_AUTHORITY));
            }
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
        session.repo().clone(),
        draft.subject,
        draft.markup,
        draft.reply_to,
        draft.embed,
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
            reference.address().at_uri(ledger.repo()),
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
        session.repo().clone(),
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
                ledger
                    .social()
                    .live_reaction(subject.address(), cx.actor(), reaction),
                "social",
            )? {
                let address =
                    ready(ledger.social().address_of(object), "social")?.ok_or_else(|| {
                        XrpcError::internal("The matching reaction is missing its address")
                    })?;
                let version = live_record_at(ledger, &address)?.version().ok_or_else(|| {
                    XrpcError::internal("The matching reaction should have a version and doesn't")
                })?;
                return Ok(Some(wrote(
                    ledger.repo(),
                    &address,
                    version,
                    &ledger.head()?,
                )));
            }
            Ok(None)
        },
    )
    .await
}
async fn artifact_open<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let (oid, name, artifact) = typed::<ArtifactDraft>(record, &artifact_collection())?.parse()?;
    let session =
        crate::blobs::session_admitting_artifact(state, headers, method, repo, &artifact).await?;
    let record =
        ArtifactRecord::new(oid, name, artifact, session.now, session.actor.clone())?.body()?;
    open(
        state,
        session,
        artifact_collection(),
        None,
        record,
        Artifact,
        |_, _| Ok(None),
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
        knot_record::artifact::ARTIFACT_COLLECTION => "artifact",
        knot_record::indexers::INDEXERS_COLLECTION => "indexer list",
        _ => "record",
    }
}
fn standing<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
) -> Result<(CobId, SocialObject), XrpcError> {
    let object = object_at(&ledger.social(), address)?;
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
    let object = ready(ledger.social().object_at(address), "social")?.ok_or_else(|| {
        XrpcError::invalid_request(format!(
            "{} isn't a record on this knot",
            address.at_uri(ledger.repo())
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
        address.at_uri(ledger.repo())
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
            "submitPatch makes a patch and deleteRecord removes it; a patch is immutable, so \
             resubmit a new patch with submitPatch",
        )),
        knot_record::grant::MEMBER_COLLECTION
        | knot_record::grant::COLLABORATOR_COLLECTION
        | knot_record::grant::BLOCK_COLLECTION => Err(XrpcError::invalid_request(
            "a grant is never edited; delete and recreate",
        )),
        knot_record::manifest::MANIFEST_COLLECTION => {
            manifest_put(&state, &headers, &method, swap, record).await
        }
        knot_record::indexers::INDEXERS_COLLECTION => {
            indexers_put(&state, &headers, &method, swap, record).await
        }
        knot_record::artifact::ARTIFACT_COLLECTION => Err(XrpcError::invalid_request(
            "an artifact is never edited; delete it and create a new one",
        )),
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
        let assigned = |assignees: &Option<Vec<AccountDid>>| {
            assignees.iter().flatten().cloned().collect::<BTreeSet<_>>()
        };
        if assigned(&parsed.assignees) != assigned(&opened.assignees)
            && !cx.permission().moderates().is_allowed()
        {
            return Err(XrpcError::forbidden(NOT_ASSIGN_AUTHORITY));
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
            parsed.assignees,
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
                    address.at_uri(ledger.repo())
                )));
            }
            if from == produces {
                return Ok(wrote(ledger.repo(), &address, produces, &ledger.head()?));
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
        Ok(wrote(ledger.repo(), &address, produces, &head).by(tip))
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
                |parent| format!("was created on {}", parent.at_uri(ledger.repo())),
            );
            return Err(XrpcError::invalid_request(format!(
                "a comment's subject is set at creation: {} {}, and the edit's subject is {}",
                address.at_uri(ledger.repo()),
                opened_on,
                draft.subject.address().at_uri(ledger.repo()),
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
                describe(opened.reply.as_ref(), ledger.repo()),
                describe(draft.reply_to.as_ref(), ledger.repo()),
            )));
        }
        let record = CommentRecord::new(
            ledger.repo().clone(),
            draft.subject,
            draft.markup,
            draft.reply_to,
            draft.embed,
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
        Ok(wrote(ledger.repo(), &address, produces, &head).by(tip))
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
        knot_record::artifact::ARTIFACT_COLLECTION => {
            erase_of::<Artifact, H, C>(&state, &headers, &method, swap).await
        }
        knot_record::grant::MEMBER_COLLECTION
        | knot_record::grant::COLLABORATOR_COLLECTION
        | knot_record::grant::BLOCK_COLLECTION => {
            grant_erase(&state, &headers, &method, swap).await
        }
        knot_record::indexers::INDEXERS_COLLECTION => Err(XrpcError::invalid_request(
            "a private repo always has an indexer list, put an empty one to remove every indexer",
        )),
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
    match collection.as_str() {
        knot_record::grant::MEMBER_COLLECTION => {
            let actor = knot_grant_actor(state, headers, method, &repo, &collection).await?;
            crate::members::member_add(state, &actor, subject).await
        }
        knot_record::grant::BLOCK_COLLECTION => {
            let actor = knot_grant_actor(state, headers, method, &repo, &collection).await?;
            crate::blocklist::block_add(state, &actor, subject).await
        }
        _ => {
            let authed = state
                .authenticate_write_for_repo(headers, method, &repo)
                .await?;
            require_native(state, &repo)?;
            let (actor, viewer) = crate::actor_and_viewer(authed);
            crate::collaborators::collaborator_add(state, &actor, &viewer, &repo, subject).await
        }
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
    match collection.as_str() {
        knot_record::grant::MEMBER_COLLECTION => {
            let actor = knot_grant_actor(state, headers, method, &repo, &collection).await?;
            crate::members::member_remove(state, &actor, subject).await
        }
        knot_record::grant::BLOCK_COLLECTION => {
            let actor = knot_grant_actor(state, headers, method, &repo, &collection).await?;
            crate::blocklist::block_remove(state, &actor, subject).await
        }
        _ => {
            let authed = state
                .authenticate_write_for_repo(headers, method, &repo)
                .await?;
            require_native(state, &repo)?;
            let (actor, viewer) = crate::actor_and_viewer(authed);
            crate::collaborators::collaborator_remove(state, &actor, &viewer, &repo, subject).await
        }
    }?;
    Ok(crate::ok_empty())
}

// the legacy shared secret names the service owner with no token. that can't make a viewer
// so it only reaches the knot's own member and block grants
async fn knot_grant_actor<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: &RepoDid,
    collection: &RecordCollection,
) -> Result<AccountDid, XrpcError> {
    on_this_knot(repo, &state.knot_repo, "record")?;
    if let Some(actor) = state.legacy_admin_actor(headers)? {
        tracing::warn!(
            collection = collection.as_str(),
            actor = actor.as_str(),
            "legacy shared-secret admin path is still in use"
        );
        return Ok(actor);
    }
    state
        .authenticate_write(headers, method)
        .await
        .map(Member::into_did)
}

const NOT_LABEL_AUTHORITY: &str = "label defs belong to the repository's owner alone";
const NOT_LABEL_COLLABORATOR: &str =
    "only the repository's owner and collaborators can add, change or remove label defs";

fn append_denial(
    opening: Opening,
    verb: &str,
    collection: &RecordCollection,
    permission: ContributionPermission,
) -> XrpcError {
    match opening {
        Opening::Ownership => XrpcError::forbidden(NOT_LABEL_AUTHORITY),
        Opening::Contribution if verb == "erase" => XrpcError::forbidden(format!(
            "Sorry, only a collaborator can erase this {}",
            noun_of(collection)
        )),
        Opening::Collaboration => XrpcError::forbidden(NOT_LABEL_COLLABORATOR),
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
    let slug = rkey.and_then(|rkey| rkey.as_label_key()).ok_or_else(|| {
        XrpcError::invalid_request(
            "a label def's record key is the slug the owner chooses; send that slug \
                 as the rkey",
        )
    })?;
    let def = typed::<LabelDefDraft>(record, &collection)?.parse(&collection)?;
    let session = session(state, headers, method, repo).await?;
    if !LabelDef::OPENING.decide(session.permission).is_allowed() {
        return Err(XrpcError::forbidden(NOT_LABEL_COLLABORATOR));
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
        move |ledger, _| match object_at(&ledger.social(), &address) {
            Ok(object) => match serving_object(ledger.git, &address, object) {
                Ok(Some(_)) => Err(XrpcError::conflict(format!(
                    "a label def already stands at {}",
                    address.at_uri(ledger.repo())
                ))),
                Ok(None) => Err(XrpcError::conflict(format!(
                    "a label def was erased at {}, and an erased def's slug stays \
                     retired while the versions stay in the change graph",
                    address.at_uri(ledger.repo())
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
            return Ok(wrote(ledger.repo(), &address, produces, &ledger.head()?));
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
        Ok(wrote(ledger.repo(), &address, produces, &head).by(tip))
    })
    .await
}

fn indexers_address() -> RecordAddress {
    RecordAddress::new(
        indexers_collection(),
        RecordRkey::new(INDEXERS_RKEY).expect("Indexers rkey is a valid record key"),
    )
}

pub(crate) async fn open_indexers<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: AccountDid,
    viewer: &Viewer,
    repo: RepoDid,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let record = IndexersRecord::new(state.indexers.clone(), now, actor.clone())?.body()?;
    let session = creator_session(state, actor, viewer, repo.clone(), now).await?;
    open_at(
        state,
        session,
        indexers_address(),
        None,
        record,
        IndexerList,
        |_, _| Ok(None),
    )
    .await?;
    let index = Arc::clone(&state.index);
    run_blocking(move || {
        index.refresh_indexers(&repo).map_err(|error| {
            XrpcError::internal(format!(
                "repo {repo} has its indexer list but the index couldn't read it: {error}"
            ))
        })
    })
    .await
}

fn refresh_indexers<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
) -> Result<(), XrpcError> {
    ledger
        .state
        .index
        .refresh_indexers(ledger.repo())
        .map_err(|error| {
            XrpcError::internal(format!(
                "repo {} wrote its indexer list but the index couldn't read it back: {error}",
                ledger.repo()
            ))
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexersDraft {
    #[serde(rename = "$type", default)]
    kind: Option<TypeName>,
    #[serde(rename = "syncers")]
    indexers: Vec<IndexerEntry>,
    #[serde(rename = "createdAt", default)]
    _created_at: Option<serde::de::IgnoredAny>,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
}

fn listed_indexers(entries: Vec<IndexerEntry>) -> Result<Indexers, XrpcError> {
    let unread = entries
        .iter()
        .flat_map(|entry| &entry.lxm)
        .find(|method| !crate::indexer_may_call(method.as_str()));
    if let Some(method) = unread {
        return Err(XrpcError::invalid_request(format!(
            "indexers can only be given read methods, and {method} isn't one"
        )));
    }
    indexers_of(entries).map_err(|error| XrpcError::invalid_request(error.to_string()))
}

async fn indexers_put<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    headers: &HeaderMap,
    method: &crate::Method,
    swap: SwapInput,
    record: serde_json::Value,
) -> Result<Response, XrpcError> {
    let collection = indexers_collection();
    let (repo, rkey, from) = swap.edit_of(&collection)?;
    if rkey.as_str() != INDEXERS_RKEY {
        return Err(XrpcError::invalid_request(format!(
            "the indexer list's record key is `{INDEXERS_RKEY}`, not {rkey}"
        )));
    }
    let draft = typed::<IndexersDraft>(record, &collection)?;
    kind_matches(draft.kind.as_ref(), &collection)?;
    let indexers = listed_indexers(draft.indexers)?;
    let session = session(state, headers, method, repo).await?;
    settings_authority(session.permission)?;
    on_repo(state, session, move |ledger, cx| {
        let address = indexers_address();
        let (object, live) = standing(ledger, &address)?;
        let dropped = dropped_indexers(ledger, &indexers);
        let record =
            IndexersRecord::new(indexers, live.created_at(), cx.actor().clone())?.body()?;
        let produces = record.cid();
        if live.version() == Some(produces) && from == produces {
            return Ok(wrote(ledger.repo(), &address, produces, &ledger.head()?));
        }
        let change: IndexerListChange = SocialChange::Edit {
            editing: Editing {
                author: cx.actor().clone(),
                from,
                produces,
                edited_at: ledger.now,
            },
            body: IndexerList,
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
        refresh_indexers(ledger)?;
        for (indexer, leased) in dropped {
            ledger.state.index.drop_lease(ledger.repo(), &indexer);
            if leased {
                ledger.state.notify.dropped(&indexer, ledger.repo().clone());
            }
        }
        Ok(wrote(ledger.repo(), &address, produces, &head).by(tip))
    })
    .await
}

// read before the write because the index forgets dropped indexers after it
fn dropped_indexers<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    kept: &Indexers,
) -> Vec<(ServiceDid, bool)> {
    let index = &ledger.state.index;
    index
        .indexers_of(ledger.repo())
        .ready_or_default()
        .iter()
        .filter(|indexer| kept.get(&indexer.did().into()).is_none())
        .map(|indexer| {
            let leased = index
                .lease_expiry(ledger.repo(), indexer.did(), ledger.now)
                .is_some();
            (indexer.did().clone(), leased)
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestDeclaration {
    #[serde(rename = "$type", default)]
    _kind: Option<serde::de::IgnoredAny>,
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
    #[serde(default)]
    visibility: Option<Visibility>,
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
    #[serde(default)]
    spindle: Option<ServiceDid>,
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
    spindle: Option<Option<ServiceDid>>,
    publish: bool,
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
        let rkey = RepoRkey::new(name.as_str().to_lowercase())
            .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
        match ready(
            ledger
                .state
                .index
                .resolve_repo(&stored.declaration.owner, &rkey),
            "registry",
        )? {
            Some(existing) if existing != *ledger.repo() => {
                return Err(XrpcError::conflict(format!(
                    "the record key {rkey} already belongs to another repository"
                )));
            }
            _ => effects.rename = Some((rkey, name)),
        }
    }
    if stored.spindle != draft.spindle {
        effects.spindle = Some(draft.spindle.clone());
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
    let visibility = ready(ledger.state.index.visibility_of(ledger.repo()), "registry")?;
    match (visibility.unwrap_or_default(), draft.visibility) {
        (Visibility::Private, None) => {
            return Err(XrpcError::invalid_request(
                "a private repo's manifest has to say its visibility, and setting it to public publishes the repo",
            ));
        }
        (Visibility::Private, Some(Visibility::Public)) => effects.publish = true,
        (Visibility::Public, Some(Visibility::Private)) => {
            return Err(XrpcError::invalid_request(
                "a public repo can't be made private because its data is already out on the firehose",
            ));
        }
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
            visibility: draft.visibility,
        },
        live.created_at(),
        cx.actor().clone(),
    )?
    .body()?;
    let produces = record.cid();
    if live.version() == Some(produces) && from == produces {
        return Ok(ManifestPlan {
            reply: Some(wrote(ledger.repo(), address, produces, &ledger.head()?)),
            effects: ManifestEffects {
                publish: effects.publish,
                ..ManifestEffects::default()
            },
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
        grant,
        permission,
        now,
    } = session;
    let repo = grant.repo().clone();
    let home = CobHome::from(&state.knot_did);
    let planned = address.clone();
    let written = run_blocking(move || -> Result<Written, XrpcError> {
        let _repo_guard = state.cob_locks.repo(&repo);
        let _meta_guard = state.cob_locks.meta();
        let _social_guard = state.social.of(&grant).guard()?;
        let git = state.repos.open(&grant)?;
        let meta = state.repos.open_meta(&state.knot_did)?;
        let ledger = Ledger {
            state: &state,
            git: &git,
            grant: &grant,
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
            // a publish that died after writing the manifest still has to flip on the retry
            if effects.publish {
                go_public(&ledger, &cx, &meta, &home)?;
            }
            return Ok(reply);
        }
        let ManifestEffects {
            rename,
            policy,
            spindle,
            publish,
        } = effects;
        if rename.is_some() || policy.is_some() || spindle.is_some() {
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
            if let Some(policy) = policy {
                crate::repos::set_policy_in_registry(
                    &meta,
                    &home,
                    owner.clone(),
                    &repo,
                    policy,
                    &signer,
                    now,
                )?;
            }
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
            if let Some(spindle) = spindle {
                crate::repos::set_spindle_in_registry(
                    &meta, &home, owner, &repo, spindle, &signer, now,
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
        if publish {
            go_public(&ledger, &cx, &meta, &home)?;
        }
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

// has to run after the manifest write so the indexers hear the flip as a private write first
fn go_public<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    cx: &WriteContext<'_>,
    meta: &Repo,
    home: &CobHome,
) -> Result<(), XrpcError> {
    let repo = ledger.repo();
    let index = &ledger.state.index;
    let owner = ready(index.owner_of(repo), "registry")?
        .ok_or_else(|| XrpcError::not_found("no such repository on this knot"))?;
    let listed = index.indexers_of(repo).ready_or_default();
    crate::repos::publish_in_registry(meta, home, owner, repo, ledger.signer, ledger.now)?;
    index.refresh_registry().map_err(|error| {
        XrpcError::internal(format!(
            "repo {repo} went public but registry projection refresh failed: {error}"
        ))
    })?;
    let tip = chain::tip(ledger.git)?;
    // the private chain never moved the public log, so its revs can sit above the next seq
    if let Some(tip) = &tip {
        ledger
            .state
            .firehose
            .raise_floor(UnixMicros::new(tip.rev.timestamp()));
    }
    let feed = crate::firehose::feed_of(ledger.state, repo);
    feed.reserve_birth().announce(repo, ledger.now);
    if let Some(tip) = tip {
        let commit = chain::raw_commit_bytes(ledger.git, tip.git)?;
        feed.publish_sync(repo, &tip.rev, &commit, ledger.now);
    }
    let address = indexers_address();
    let (object, live) = standing(ledger, &address)?;
    let from = live
        .version()
        .ok_or_else(|| XrpcError::internal("The live indexer list is missing its version"))?;
    let change: IndexerListChange = SocialChange::Erase {
        erasure: Erasure {
            author: cx.actor().clone(),
            from,
            erased_at: ledger.now,
        },
    };
    ledger.write(cx, &address, change, Doing::Erase { object, from })?;
    refresh_indexers(ledger)?;
    for indexer in listed.iter() {
        index.drop_lease(repo, indexer.did());
    }
    Ok(())
}

fn require_commit(
    git: &knot_git::Repo,
    oid: Oid,
    what: &str,
) -> Result<knot_git::CommitOid, XrpcError> {
    git.peel_to_commit(oid).map_err(|_| {
        XrpcError::invalid_request(format!(
            "the patch's {what} {oid} isn't a commit in this repository"
        ))
    })
}

fn require_ancestor(
    git: &knot_git::Repo,
    base: knot_git::CommitOid,
    head: knot_git::CommitOid,
) -> Result<(), XrpcError> {
    if git.merge_base(base, head).map_err(XrpcError::from)? != Some(base) {
        return Err(XrpcError::invalid_request(format!(
            "a patch is the range {}..{}, and its base isn't an ancestor of its head",
            base, head,
        )));
    }
    Ok(())
}

// the branch may have moved past the head since, but the head has to be on it
fn require_on_branch(
    git: &knot_git::Repo,
    branch: &BranchName,
    head: Oid,
) -> Result<(), XrpcError> {
    let tip = git.find_ref(&branch.head_ref())?.ok_or_else(|| {
        XrpcError::invalid_request(format!(
            "the patch's source branch {branch} isn't a branch of this repository"
        ))
    })?;
    let head = require_commit(git, head, "head")?;
    let tip = git.peel_to_commit(tip).map_err(XrpcError::from)?;
    if git.merge_base(head, tip).map_err(XrpcError::from)? != Some(head) {
        return Err(XrpcError::invalid_request(format!(
            "the patch's head {head} isn't on its source branch {branch}"
        )));
    }
    Ok(())
}

fn pinned<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    address: &RecordAddress,
    range: CommitRange,
) {
    [range.base, range.head]
        .into_iter()
        .try_for_each(|commit| {
            let name = crate::git::keep_ref(ledger.repo(), address, commit)?;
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
                repo = %ledger.repo(),
                %error,
                "A patch's keep refs wouldn't write after the open"
            )
        })
        .ok();
}

fn require_ticket<H: HttpTransport, C: Clock>(
    ledger: &Ledger<'_, H, C>,
    ticket_address: &RecordAddress,
) -> Result<SocialObject, XrpcError> {
    let ticket = live_record_at(ledger, ticket_address)?;
    if ticket.parent().is_some() {
        return Err(XrpcError::invalid_request(format!(
            "a patch's ticket must be a top-level ticket, and {} isn't",
            ticket_address.at_uri(ledger.repo())
        )));
    }
    Ok(ticket)
}

async fn open_patch<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    session: Session,
    parsed: ParsedPatch,
) -> Result<Response, XrpcError> {
    let collection = patch_collection();
    let ticket_address = RecordAddress::new(ticket_collection(), parsed.ticket.clone());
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
        move |ledger, _cx| match object_at(&ledger.social(), &address) {
            Ok(object) => match serving_object(ledger.git, &address, object) {
                Ok(Some(live)) => {
                    let serving = live.version().ok_or_else(|| {
                        XrpcError::internal("a serving patch is missing its version")
                    })?;
                    if serving != produces {
                        return Err(XrpcError::internal(format!(
                            "the patch at {} serves version {serving} under the key of \
                             {produces}, and a patch's key is its own record's CID",
                            address.at_uri(ledger.repo())
                        )));
                    }
                    Ok(Some(wrote(
                        ledger.repo(),
                        &address,
                        produces,
                        &ledger.head()?,
                    )))
                }
                Ok(None) => Err(XrpcError::conflict(format!(
                    "a patch was erased at {}, and an erased patch's key stays retired",
                    address.at_uri(ledger.repo())
                ))),
                Err(interrupted) => Err(interrupted),
            },
            Err(missing) if missing.status() == http::StatusCode::NOT_FOUND => {
                require_ticket(ledger, &ticket_address)?;
                let base = require_commit(ledger.git, parsed.range.base, "base")?;
                let head = require_commit(ledger.git, parsed.range.head, "head")?;
                require_ancestor(ledger.git, base, head)?;
                pinned(ledger, &address, parsed.range);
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
    ticket: RecordRkey,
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
    let ticket_address = RecordAddress::new(ticket_collection(), patch.ticket.clone());
    let same_repo = patch.source_repo == repo;
    let source_branch = patch.source_branch.clone();
    let should_fetch = in_ledger(&state, session.clone(), move |ledger, cx| {
        let ticket = require_ticket(ledger, &ticket_address)?;
        let own = ticket.author() == cx.actor() && cx.permission().blocked() == Blocked::No;
        if !Ticket::OPENING.admits_edit(cx.permission(), own) {
            return Err(XrpcError::forbidden(NOT_PATCH_AUTHORITY));
        }
        require_commit(ledger.git, range.base, "base")?;
        if !same_repo {
            return Ok(!ledger.git.contains(range.head));
        }
        if let Some(branch) = &source_branch {
            require_on_branch(ledger.git, branch, range.head)?;
        }
        Ok(false)
    })
    .await?;
    if should_fetch {
        crate::forks::fetch_commit(&state, &session.grant, &patch.source_repo, range.head).await?;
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
    headers: HeaderMap,
    method: crate::Method,
    ValidatedQuery(query): ValidatedQuery<VersionsQuery>,
) -> Result<Response, XrpcError> {
    let Target { repo, address } = any_target(&query.uri)?;
    let collection = address.collection().clone();
    if !knot_cobs::social_collections().contains(&collection) {
        return Err(XrpcError::invalid_request(format!(
            "{collection} isn't a collection this knot keeps version chains for"
        )));
    }
    let viewer = state.reader(&headers, &method, &repo).await?;
    let grant = ready(
        knot_acl::read_grant(&state.index, repo.clone(), &viewer),
        "registry",
    )?
    .ok_or_else(|| XrpcError::not_found("No such repository on this knot"))?;
    warm_social(&state, &grant).await?;
    let object = object_at(&state.social.of(&grant), &address)?;
    let index_state = Arc::clone(&state);
    let listing = address.at_uri(&repo);
    let response_limit = state.byte_limits.response;
    let (limit, cursor) = (query.limit, query.cursor);
    let newest_first = query.order == VersionOrder::NewestFirst;
    let type_name = knot_types::TypeName::new(collection.as_str())
        .map_err(|_| XrpcError::invalid_request("The URI's collection isn't a type name"))?;
    let (versions, total) = run_blocking(move || {
        let git = index_state.repos.open(&grant)?;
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
