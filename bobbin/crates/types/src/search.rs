use alloc::string::String;
use alloc::vec::Vec;
use core::future::Future;

use jacquard_common::types::ident::AtIdentifier;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::{AtUri, Did};
use jacquard_common::{BosStr, DefaultStr, IntoStatic};
use serde::Serialize;

use crate::edges::{ExtractError, Record, TICKET_PULL_KIND, ticket_editor, ticket_kind};
use crate::ids::nsid_static;
use crate::org_tangled::actor::profile::Profile;
use crate::org_tangled::feed::comment::{Comment as FeedCommentRecord, CommentBody};
use crate::org_tangled::label::definition::Definition as LabelDefinitionRecord;
use crate::org_tangled::repo::manifest::{Manifest, ManifestSource};
use crate::org_tangled::snippet::string::{SnippetString, SnippetStringSnippet};
use crate::org_tangled::track::ticket::{Ticket, TicketBody, TicketTangledLabelsItem, TicketTitle};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchDoc {
    pub uri: AtUri<DefaultStr>,
    pub nsid: Nsid<DefaultStr>,
    pub title: String,
    pub body: String,
    pub author: Option<Did<DefaultStr>>,
    pub created_at: Option<i64>,
    pub repo: Option<Did<DefaultStr>>,
    pub ticket: Option<TicketFacets>,
    pub repo_text: Option<RepoText>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RepoText {
    pub topics: Vec<String>,
    pub website: Option<String>,
    pub is_fork: bool,
}

/// the ticket fields that a search can filter
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TicketFacets {
    /// issue or pull
    pub kind: &'static str,
    /// the state of the record
    pub state: String,
    /// the rkeys of label definitions
    pub labels: Vec<Rkey<DefaultStr>>,
    pub assignees: Vec<Did<DefaultStr>>,
}

pub const TICKET_FACET_ISSUE: &str = "issue";
pub const TICKET_FACET_PULL: &str = "pull";

/// the facet kind of an issue or a pull
pub const fn ticket_facet_kind(pull: bool) -> &'static str {
    if pull {
        TICKET_FACET_PULL
    } else {
        TICKET_FACET_ISSUE
    }
}

pub trait SearchSink: Send + Sync {
    fn upsert(&self, doc: SearchDoc) -> impl Future<Output = ()> + Send;
    fn remove(&self, uri: &AtUri<DefaultStr>) -> impl Future<Output = ()> + Send;
}

pub struct NoopSearchSink;

impl SearchSink for NoopSearchSink {
    async fn upsert(&self, _doc: SearchDoc) {}
    async fn remove(&self, _uri: &AtUri<DefaultStr>) {}
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum SearchableRecord {
    Profile(Profile<DefaultStr>),
    Repo(Manifest<DefaultStr>),
    Ticket(Ticket<DefaultStr>),
    FeedComment(FeedCommentRecord<DefaultStr>),
    SnippetString(SnippetString<DefaultStr>),
    LabelDefinition(LabelDefinitionRecord<DefaultStr>),
}

impl SearchableRecord {
    pub fn try_from_record(record: Record) -> Option<Self> {
        match record {
            Record::Profile(r) => Some(Self::Profile(r)),
            Record::Repo(r) => Some(Self::Repo(r)),
            Record::Ticket(r) => Some(Self::Ticket(r)),
            Record::FeedComment(r) => Some(Self::FeedComment(r)),
            Record::SnippetString(r) => Some(Self::SnippetString(r)),
            Record::LabelDefinition(r) => Some(Self::LabelDefinition(r)),
            Record::Reaction(_)
            | Record::Star(_)
            | Record::Subscription(_)
            | Record::Follow(_)
            | Record::Vouch(_)
            | Record::SshKey(_)
            | Record::RepoArtifact(_)
            | Record::Collaborator(_)
            | Record::Declaration(_)
            | Record::GitRefs(_)
            | Record::Patch(_)
            | Record::Member(_)
            | Record::Acceptance(_) => None,
        }
    }

    pub fn from_json_bytes<S: BosStr + AsRef<str>>(
        nsid: &Nsid<S>,
        bytes: &[u8],
    ) -> Result<Self, ExtractError> {
        let parsed = Record::from_json_bytes(nsid, bytes)?;
        Self::try_from_record(parsed).ok_or_else(|| {
            ExtractError::UnknownCollection(
                Nsid::new_owned(nsid.as_ref()).expect("a validated NSID should revalidate"),
            )
        })
    }

    pub fn nsid(&self) -> Nsid<DefaultStr> {
        let s: &'static str = match self {
            Self::Profile(_) => "org.tangled.actor.profile",
            Self::Repo(_) => "org.tangled.repo.manifest",
            Self::Ticket(_) => "org.tangled.track.ticket",
            Self::FeedComment(_) => "org.tangled.feed.comment",
            Self::SnippetString(_) => "org.tangled.snippet.string",
            Self::LabelDefinition(_) => "org.tangled.label.definition",
        };
        nsid_static(s)
    }

    pub fn to_search_doc(&self, source: &AtUri<DefaultStr>) -> SearchDoc {
        match self {
            Self::Profile(r) => profile_doc(source, r),
            Self::Repo(r) => repo_doc(source, r),
            Self::Ticket(r) => ticket_doc(source, r),
            Self::FeedComment(r) => feed_comment_doc(source, r),
            Self::SnippetString(r) => string_doc(source, r),
            Self::LabelDefinition(r) => label_definition_doc(source, r),
        }
    }
}

fn author_of(source: &AtUri<DefaultStr>) -> Option<Did<DefaultStr>> {
    match source.authority() {
        AtIdentifier::Did(d) => Some(d.into_static()),
        AtIdentifier::Handle(_) => None,
    }
}

fn doc(
    source: &AtUri<DefaultStr>,
    nsid: &'static str,
    title: &str,
    body_parts: Vec<String>,
    created_at: Option<i64>,
    repo: Option<Did<DefaultStr>>,
) -> SearchDoc {
    SearchDoc {
        uri: source.clone(),
        nsid: nsid_static(nsid),
        title: title.to_owned(),
        body: body_parts.join(" "),
        author: author_of(source),
        created_at,
        repo,
        ticket: None,
        repo_text: None,
    }
}

fn profile_doc(source: &AtUri<DefaultStr>, r: &Profile<DefaultStr>) -> SearchDoc {
    let title = r
        .preferred_handle
        .as_ref()
        .map(|h| h.as_str().to_owned())
        .unwrap_or_default();
    let mut parts: Vec<String> = Vec::new();
    if let Some(d) = &r.description {
        parts.push(d.as_str().to_owned());
    }
    if let Some(loc) = &r.location {
        parts.push(loc.as_str().to_owned());
    }
    if let Some(p) = &r.pronouns {
        parts.push(p.as_str().to_owned());
    }
    doc(
        source,
        "org.tangled.actor.profile",
        &title,
        parts,
        None,
        None,
    )
}

fn repo_doc(source: &AtUri<DefaultStr>, r: &Manifest<DefaultStr>) -> SearchDoc {
    let parts = r
        .description
        .iter()
        .map(|d| d.as_str().to_owned())
        .collect();
    SearchDoc {
        author: Some(r.declaration.owner.clone()),
        repo_text: Some(RepoText {
            topics: r
                .topics
                .iter()
                .flatten()
                .map(|t| t.as_str().to_owned())
                .collect(),
            website: r.website.as_ref().map(|w| w.as_str().to_owned()),
            is_fork: matches!(r.source, Some(ManifestSource::SourceTangled(_))),
        }),
        ..doc(
            source,
            "org.tangled.repo.manifest",
            r.declaration.name.0.as_str(),
            parts,
            Some(r.created_at.timestamp()),
            author_of(source),
        )
    }
}

fn ticket_doc(source: &AtUri<DefaultStr>, r: &Ticket<DefaultStr>) -> SearchDoc {
    let body = r
        .body
        .as_ref()
        .and_then(|b| match b {
            TicketBody::Markdown(b) => Some(Vec::from([b.text.as_str().to_owned()])),
            _ => None,
        })
        .unwrap_or_default();
    let labels = r
        .tangled_labels
        .iter()
        .flatten()
        .filter_map(|t| match t {
            TicketTangledLabelsItem::LabelToken(t) => Some(t.key.0.clone()),
            _ => None,
        })
        .collect();
    let title = match &r.title {
        TicketTitle::MarkdownInline(t) => t.text.as_str(),
        _ => "",
    };
    SearchDoc {
        ticket: Some(TicketFacets {
            kind: ticket_facet_kind(ticket_kind(r) == TICKET_PULL_KIND),
            state: r.state.as_str().to_owned(),
            labels,
            assignees: r.assignees.clone().unwrap_or_default(),
        }),
        // the editor stands in for the opener until ingest swaps it
        author: ticket_editor(r).or_else(|| author_of(source)),
        ..doc(
            source,
            "org.tangled.track.ticket",
            title,
            body,
            Some(r.created_at.timestamp()),
            author_of(source),
        )
    }
}

fn feed_comment_doc(source: &AtUri<DefaultStr>, r: &FeedCommentRecord<DefaultStr>) -> SearchDoc {
    doc(
        source,
        "org.tangled.feed.comment",
        "",
        match &r.body {
            CommentBody::Markdown(b) => Vec::from([b.text.as_str().to_owned()]),
            _ => Vec::new(),
        },
        Some(r.created_at.timestamp()),
        None,
    )
}

fn string_doc(source: &AtUri<DefaultStr>, r: &SnippetString<DefaultStr>) -> SearchDoc {
    doc(
        source,
        "org.tangled.snippet.string",
        match &r.snippet {
            SnippetStringSnippet::TextFile(f) => f.name.as_str(),
            _ => "",
        },
        r.description
            .iter()
            .map(|d| d.as_str().to_owned())
            .collect(),
        Some(r.created_at.timestamp()),
        None,
    )
}

fn label_definition_doc(
    source: &AtUri<DefaultStr>,
    r: &LabelDefinitionRecord<DefaultStr>,
) -> SearchDoc {
    doc(
        source,
        "org.tangled.label.definition",
        r.name.as_str(),
        Vec::new(),
        Some(r.created_at.timestamp()),
        author_of(source),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_testkit::{at, nsid, rkey};
    use jacquard_common::types::nsid::Nsid;
    use serde_json::json;

    fn extract(
        collection: &Nsid<DefaultStr>,
        source: &AtUri<DefaultStr>,
        body: serde_json::Value,
    ) -> SearchDoc {
        let parsed = Record::from_json_value(collection, body).expect("parse");
        let searchable = SearchableRecord::try_from_record(parsed).expect("indexable record");
        searchable.to_search_doc(source)
    }

    #[test]
    fn ticket_titles_and_body_indexable() {
        let doc = extract(
            &nsid("org.tangled.track.ticket"),
            &at("at://did:plc:squid/org.tangled.track.ticket/1"),
            json!({
                "$type": "org.tangled.track.ticket",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "barnacle pagination overflow" },
                "body": { "$type": "org.tangled.markup.markdown", "text": "scrolling resets when the cursor wraps" },
                "state": "open",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(doc.title, "barnacle pagination overflow");
        assert_eq!(doc.body, "scrolling resets when the cursor wraps");
        assert_eq!(doc.nsid, nsid("org.tangled.track.ticket"));
        assert_eq!(doc.repo.as_ref().map(|d| d.as_str()), Some("did:plc:squid"));
    }

    #[test]
    fn ticket_without_body_yields_empty_body() {
        let doc = extract(
            &nsid("org.tangled.track.ticket"),
            &at("at://did:plc:squid/org.tangled.track.ticket/1"),
            json!({
                "$type": "org.tangled.track.ticket",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "kelp ate my newline" },
                "state": "open",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(doc.title, "kelp ate my newline");
        assert!(doc.body.is_empty());
    }

    #[test]
    fn ticket_facets_come_from_the_record() {
        let doc = extract(
            &nsid("org.tangled.track.ticket"),
            &at("at://did:plc:squid/org.tangled.track.ticket/1"),
            json!({
                "$type": "org.tangled.track.ticket",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "merge the reef" },
                "state": "completed",
                "targetBranch": "main",
                "tangledLabels": [
                    { "$type": "org.tangled.label.defs#labelToken", "key": "bug" },
                    { "$type": "org.tangled.label.defs#labelToken", "key": "3lxyz" }
                ],
                "x-tngl-editor": "did:plc:octopus",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        let facets = doc.ticket.expect("ticket facets");
        assert_eq!(facets.kind, TICKET_FACET_PULL);
        assert_eq!(facets.state, "completed");
        assert_eq!(facets.labels, vec![rkey("bug"), rkey("3lxyz")]);
        assert_eq!(
            doc.author.as_ref().map(|d| d.as_str()),
            Some("did:plc:octopus")
        );
    }

    #[test]
    fn issue_facets_default_to_no_labels() {
        let doc = extract(
            &nsid("org.tangled.track.ticket"),
            &at("at://did:plc:squid/org.tangled.track.ticket/2"),
            json!({
                "$type": "org.tangled.track.ticket",
                "title": { "$type": "org.tangled.markup.markdown#inline", "text": "kelp" },
                "state": "open",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        let facets = doc.ticket.expect("ticket facets");
        assert_eq!(facets.kind, TICKET_FACET_ISSUE);
        assert_eq!(facets.state, "open");
        assert!(facets.labels.is_empty());
        assert_eq!(
            doc.author.as_ref().map(|d| d.as_str()),
            Some("did:plc:squid"),
            "a ticket without an editor isn't knot hosted, so its repo is its author"
        );
    }

    #[test]
    fn label_definitions_are_scoped_to_their_repo() {
        let doc = extract(
            &nsid("org.tangled.label.definition"),
            &at("at://did:plc:squid/org.tangled.label.definition/bug"),
            json!({
                "$type": "org.tangled.label.definition",
                "name": "Bug",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(doc.title, "Bug");
        assert_eq!(doc.repo.as_ref().map(|d| d.as_str()), Some("did:plc:squid"));
        assert!(doc.ticket.is_none());
    }

    #[test]
    fn repo_indexes_slug_description_topics_and_website() {
        let doc = extract(
            &nsid("org.tangled.repo.manifest"),
            &at("at://did:plc:scallop/org.tangled.repo.manifest/self"),
            json!({
                "$type": "org.tangled.repo.manifest",
                "declaration": { "owner": "did:plc:teq", "name": "scallop" },
                "description": "shell index for tide pools",
                "topics": ["intertidal", "molluscs"],
                "website": "https://scallop.example",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(doc.title, "scallop");
        assert_eq!(doc.author.as_ref().map(|d| d.as_str()), Some("did:plc:teq"));
        assert_eq!(
            doc.repo.as_ref().map(|d| d.as_str()),
            Some("did:plc:scallop")
        );
        assert_eq!(doc.body, "shell index for tide pools");
        assert_eq!(
            doc.repo_text,
            Some(RepoText {
                topics: vec!["intertidal".into(), "molluscs".into()],
                website: Some("https://scallop.example".into()),
                is_fork: false,
            })
        );
    }

    #[test]
    fn non_text_records_have_no_searchable_view() {
        let parsed = Record::from_json_value(
            &nsid("org.tangled.feed.star"),
            json!({
                "$type": "org.tangled.feed.star",
                "createdAt": "2026-05-01T00:00:00Z",
                "subject": {
                    "$type": "org.tangled.feed.star#repo",
                    "identity": "did:plc:squid"
                }
            }),
        )
        .expect("parse");
        assert!(SearchableRecord::try_from_record(parsed).is_none());
    }

    #[test]
    fn string_indexes_name_and_description() {
        let doc = extract(
            &nsid("org.tangled.snippet.string"),
            &at("at://did:plc:teq/org.tangled.snippet.string/k1"),
            json!({
                "$type": "org.tangled.snippet.string",
                "snippet": {
                    "$type": "org.tangled.snippet.string#textFile",
                    "name": "anemone.md",
                    "content": {"$type": "blob", "ref": {"$link": "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u"}, "mimeType": "text/plain", "size": 27}
                },
                "description": "field notes on tide pools",
                "createdAt": "2026-05-01T00:00:00Z"
            }),
        );
        assert_eq!(doc.title, "anemone.md");
        assert_eq!(doc.body, "field notes on tide pools");
    }

    #[test]
    fn from_json_bytes_round_trips_via_serialize() {
        let body = json!({
            "$type": "org.tangled.track.ticket",
            "title": { "$type": "org.tangled.markup.markdown#inline", "text": "uni shell" },
            "state": "open",
            "createdAt": "2026-05-01T00:00:00Z"
        });
        let bytes = serde_json::to_vec(&body).unwrap();
        let view =
            SearchableRecord::from_json_bytes(&nsid("org.tangled.track.ticket"), &bytes).unwrap();
        assert_eq!(view.nsid(), nsid("org.tangled.track.ticket"));
        let serialized = serde_json::to_value(&view).unwrap();
        assert_eq!(serialized["title"]["text"], json!("uni shell"));
        assert_eq!(serialized["$type"], json!("org.tangled.track.ticket"));
    }

    #[test]
    fn from_json_bytes_rejects_unknown_nsid() {
        let body = json!({
            "$type": "org.tangled.feed.star",
            "createdAt": "2026-05-01T00:00:00Z",
            "subject": {
                "$type": "org.tangled.feed.star#repo",
                "identity": "did:plc:squid"
            }
        });
        let bytes = serde_json::to_vec(&body).unwrap();
        let err = SearchableRecord::from_json_bytes(&nsid("org.tangled.feed.star"), &bytes)
            .expect_err("non-searchable nsid must be rejected at search hydration");
        assert!(matches!(err, ExtractError::UnknownCollection(_)));
    }
}
