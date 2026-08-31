// putRecord's input parsing, copied from knot-xrpc social.rs where it's private: a client
// edits a record by sending back what it read with its changes, so the stored shape must parse.

use std::collections::BTreeSet;

use knot_record::Prose;
use knot_record::comment::{COMMIT_EMBED_TYPE, CommentMarkup, CommentRecord, CommentRef};
use knot_record::label::{LabelColor, LabelDef, LabelDefRecord, LabelName, LabelToken};
use knot_record::ticket::{MarkdownBody, TargetBranch, TicketRecord, TicketState, TicketTitle as RecordTicketTitle};
use knot_types::{AccountDid, AtUri, LabelKey, Oid, RecordAddress, RecordBody, RecordCid, RecordRkey, RepoDid, TypeName, UnixSeconds};
use serde::Deserialize;

type Bad = (&'static str, String);

fn bad(reason: &'static str) -> impl Fn(String) -> Bad {
    move |detail| (reason, detail)
}

fn kind_matches(declared: Option<&TypeName>, collection: &str) -> Result<(), String> {
    match declared {
        Some(declared) if declared.as_str() != collection => Err(format!("$type {declared} isn't {collection}")),
        _ => Ok(()),
    }
}

fn on_this_knot(repo: &RepoDid, written_to: &RepoDid, what: &str) -> Result<(), String> {
    (repo == written_to)
        .then_some(())
        .ok_or_else(|| format!("the write is for {written_to}, but the {what}'s repo is {repo}"))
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
    assignees: Option<Vec<AccountDid>>,
    #[serde(rename = "createdAt")]
    _created_at: serde::de::IgnoredAny,
    #[serde(rename = "x-tngl-editor", default)]
    _editor: Option<serde::de::IgnoredAny>,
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
    fn parse(self) -> Result<CommentMarkup, String> {
        kind_matches(self.kind.as_ref(), knot_record::comment::MARKDOWN_COLLECTION)?;
        let text = MarkdownBody::new(self.text).map_err(|e| format!("text: {e}"))?;
        Ok(CommentMarkup::new(text, self.blobs))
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
    Bare(String),
    Linked {
        #[serde(rename = "$link")]
        link: String,
    },
}

impl StrongRefInput {
    fn parse(self, written_to: &RepoDid, collections: &[&str], what: &str) -> Result<CommentRef, String> {
        let (repo, address) = RecordAddress::parse_at_uri(&self.uri).map_err(|e| e.to_string())?;
        if !collections.contains(&address.collection().as_str()) {
            return Err(format!("{what} collection {} isn't one of {collections:?}", address.collection()));
        }
        on_this_knot(&repo, written_to, what)?;
        let (Self { cid: StrongCid::Bare(raw), .. } | Self { cid: StrongCid::Linked { link: raw }, .. }) = self;
        let cid = raw
            .parse::<cid::Cid>()
            .ok()
            .and_then(RecordCid::new)
            .ok_or_else(|| format!("{what}'s strongRef cid isn't a dag-cbor record cid"))?;
        Ok(CommentRef::new(address, cid))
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

/// What putRecord would store if the record were sent back unchanged, by its last editor.
pub fn reencode(
    collection: &str,
    rkey: &str,
    repo: &RepoDid,
    record: &serde_json::Value,
    created_at: UnixSeconds,
    author: &AccountDid,
    labels: &BTreeSet<String>,
) -> Result<Option<RecordBody>, Bad> {
    let editor = record["x-tngl-editor"]
        .as_str()
        .and_then(|editor| AccountDid::new(editor).ok())
        .unwrap_or_else(|| author.clone());
    match collection {
        knot_record::ticket::TICKET_COLLECTION => {
            let draft: TicketDraft = serde_json::from_value(record.clone())
                .map_err(|e| ("putRecord: ticket draft doesn't parse", e.to_string()))?;
            kind_matches(draft.kind.as_ref(), collection).map_err(bad("putRecord: ticket $type"))?;
            if draft.labels.is_some() {
                return Err(("putRecord: ticket carries self-labels", String::new()));
            }
            if let Some(echoed) = &draft.repo {
                on_this_knot(echoed, repo, "record").map_err(bad("putRecord: ticket repo"))?;
            }
            let title = match draft.title {
                TicketTitle::Text(text) => text,
                TicketTitle::Inline(inline) => {
                    if let Some(declared) = inline.kind.filter(|kind| kind != knot_record::ticket::INLINE_MARKUP) {
                        return Err(("putRecord: ticket title $type", declared));
                    }
                    inline.text
                }
            };
            let (body, blobs) = match draft.body {
                Some(TicketBody::Text(text)) => (Some(text), None),
                Some(TicketBody::Markup(markup)) => {
                    let markup = markup.parse().map_err(bad("putRecord: ticket body markup"))?;
                    let attachments = markup.attachments();
                    let blobs = (!attachments.is_empty()).then(|| attachments.to_vec());
                    (Some(markup.text().as_str().to_owned()), blobs)
                }
                None => (None, None),
            };
            let prose = Prose::new(
                RecordTicketTitle::new(title).map_err(|e| ("putRecord: ticket title", e.to_string()))?,
                body.map(MarkdownBody::new)
                    .transpose()
                    .map_err(|e| ("putRecord: ticket body", e.to_string()))?,
            );
            for token in draft.tangled_labels.iter().flatten() {
                let rkey = RecordRkey::composed(token.key().clone());
                if !labels.contains(rkey.as_str()) {
                    return Err(("putRecord: tangledLabels cites a label def the repo lacks", token.key().to_string()));
                }
            }
            let state = draft.state.ok_or(("ticket has no state", String::new()))?;
            TicketRecord::new(prose, state, draft.tangled_labels, draft.assignees, draft.target_branch, blobs, created_at, editor)
                .map_err(|e| ("putRecord: TicketRecord", e.to_string()))?
                .body()
                .map(Some)
                .map_err(|e| ("putRecord: TicketRecord body", e.to_string()))
        }
        knot_record::comment::COMMENT_COLLECTION => {
            let draft: CommentDraft = serde_json::from_value(record.clone())
                .map_err(|e| ("putRecord: comment draft doesn't parse", e.to_string()))?;
            kind_matches(draft.kind.as_ref(), collection).map_err(bad("putRecord: comment $type"))?;
            let embed = draft
                .embed
                .map(|embed| -> Result<Oid, String> {
                    if let Some(kind) = embed.kind.filter(|kind| kind.as_str() != COMMIT_EMBED_TYPE) {
                        return Err(format!("embed $type {kind}"));
                    }
                    on_this_knot(&embed.repo, repo, "embedded commit")?;
                    Ok(embed.commit.oid)
                })
                .transpose()
                .map_err(bad("putRecord: comment embed"))?;
            let subject = draft
                .subject
                .parse(repo, &[knot_record::ticket::TICKET_COLLECTION, knot_record::pull::PATCH_COLLECTION], "subject")
                .map_err(bad("putRecord: comment subject"))?;
            let reply = draft
                .reply_to
                .map(|reply| reply.parse(repo, &[knot_record::comment::COMMENT_COLLECTION], "reply"))
                .transpose()
                .map_err(bad("putRecord: comment replyTo"))?;
            let markup = draft.body.parse().map_err(bad("putRecord: comment body"))?;
            CommentRecord::new(repo.clone(), subject, markup, reply, embed, created_at, editor)
                .map_err(|e| ("putRecord: CommentRecord", e.to_string()))?
                .body()
                .map(Some)
                .map_err(|e| ("putRecord: CommentRecord body", e.to_string()))
        }
        knot_record::label::LABEL_DEF_COLLECTION => {
            if LabelKey::new(rkey).is_err() {
                return Err(("label def rkey isn't a label key", rkey.to_owned()));
            }
            let draft: LabelDefDraft = serde_json::from_value(record.clone())
                .map_err(|e| ("putRecord: label def draft doesn't parse", e.to_string()))?;
            kind_matches(draft.kind.as_ref(), collection).map_err(bad("putRecord: label def $type"))?;
            LabelDefRecord::new(LabelDef::new(draft.name, draft.color), created_at, editor)
                .map_err(|e| ("putRecord: LabelDefRecord", e.to_string()))?
                .body()
                .map(Some)
                .map_err(|e| ("putRecord: LabelDefRecord body", e.to_string()))
        }
        _ => Ok(None),
    }
}
