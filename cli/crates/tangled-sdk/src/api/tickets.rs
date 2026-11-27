//! The parts of the API that issues and pull requests share.
//!
//! Tangled keeps issues and pull requests in one record type: the ticket. A
//! ticket with no target branch is an issue. A ticket with a target branch is a
//! pull request. See [`models::tickets`](crate::models::tickets).
//!
//! Thus the [`IssueHandler`](crate::issues::IssueHandler) and the
//! [`PullHandler`](crate::pulls::PullHandler) have the same calls to read, list,
//! change, close, reopen, delete and comment. The builders of these calls are in
//! [`tickets`](crate::tickets).
//!
//! Each call below works the same on `issues()` and on `pulls()`.
//!
//! # List
//!
//! Filter the tickets by state, author, labels and text. Set `per_page` to get
//! more tickets in one call.
//!
//! ```no_run
//! use tangled::params::Direction;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let bugs = repo
//!     .issues()
//!     .list()
//!     .labels(["bug"])
//!     .query("crash")
//!     .direction(Direction::Ascending)
//!     .per_page(50)
//!     .send()
//!     .await?;
//! for issue in &bugs {
//!     println!("#{} {}", issue.rkey(), issue.title());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Update
//!
//! Change the title and the body of a ticket. An update that changes nothing
//! returns [`Error::Unchanged`](crate::Error::Unchanged) and writes nothing.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let written = repo
//!     .issues()
//!     .update(42)
//!     .title("Crash on push")
//!     .body("Steps: push a branch.")
//!     .send()
//!     .await?;
//! println!("changed {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Labels and assignees
//!
//! Add and remove labels by key or by name, and set the people who work on the
//! ticket.
//!
//! ```no_run
//! use tangled::Did;
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler, alice: Did) -> tangled::Result<()> {
//! let written = repo
//!     .issues()
//!     .update(42)
//!     .add_labels(["bug"])
//!     .remove_labels(["needs triage"])
//!     .assignees([alice])
//!     .send()
//!     .await?;
//! println!("changed {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Close and reopen
//!
//! Close a ticket, or open it again. `close` and `reopen` are `update` with a
//! state.
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! repo.issues().close(42).send().await?;
//! let written = repo
//!     .pulls()
//!     .reopen(17)
//!     .send()
//!     .await?;
//! println!("reopened {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! # Comments
//!
//! List the comments of a ticket. To write, change or delete a comment, use
//! [`RepoHandler::comments`](crate::repos::RepoHandler::comments).
//!
//! ```no_run
//! use tangled::repos::RepoHandler;
//!
//! # async fn run(repo: RepoHandler) -> tangled::Result<()> {
//! let comments = repo
//!     .pulls()
//!     .comments(17)
//!     .list()
//!     .send()
//!     .await?;
//! for comment in &comments {
//!     println!("{} at {}", comment.uri, comment.created_at);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Search across repositories
//!
//! Search the tickets of all repositories with the syntax of the search box.
//!
//! ```no_run
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let found = tangled
//!     .search()
//!     .tickets("crash")
//!     .send()
//!     .await?;
//! for ticket in &found {
//!     println!("{} {}", ticket.uri, ticket.title());
//! }
//! # Ok(())
//! # }
//! ```

use std::collections::BTreeMap;

use std::marker::PhantomData;

use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::handler::{Collection, Deletable, Handler, Request, Sealed};
use crate::models::comments::{COMMENT_COLLECTION, Comment, CommentRecord};
use crate::models::tickets::{TICKET_COLLECTION, TicketKind};
use crate::models::{Author, Issue, Pull, Ticket, TicketRecord, TicketState};
use crate::page::Page;
use crate::params::{Direction, Rkey};
use crate::resolve::RepoDid;
use crate::util::decode;
use crate::write::{WritePolicy, Written};

const SEARCH: &str = "org.tangled.search.query";
const AUTHOR_SOURCE: &str = "org.tangled.track.ticket:.repo";
const INVALID_HANDLE: &str = "handle.invalid";
const INLINE: &str = "org.tangled.markup.markdown#inline";
pub(crate) const MARKDOWN: &str = "org.tangled.markup.markdown";
const LABEL_TOKEN: &str = "org.tangled.label.defs#labelToken";

pub(crate) type Extra =
    Option<BTreeMap<jacquard_common::SmolStr, jacquard_common::types::value::Data>>;

pub(crate) fn type_tag(nsid: &str) -> Extra {
    Some(
        [(
            jacquard_common::SmolStr::new_static("$type"),
            jacquard_common::types::value::Data::String(
                jacquard_common::types::string::AtprotoStr::new(jacquard_common::SmolStr::new(
                    nsid,
                )),
            ),
        )]
        .into(),
    )
}

pub(crate) fn inline(text: &str) -> lexicons::org_tangled::markup::markdown::Inline {
    lexicons::org_tangled::markup::markdown::Inline {
        text: jacquard_common::SmolStr::new(text),
        extra_data: type_tag(INLINE),
    }
}

pub(crate) fn markdown(text: &str) -> lexicons::org_tangled::markup::markdown::Markdown {
    lexicons::org_tangled::markup::markdown::Markdown {
        blobs: None,
        text: jacquard_common::SmolStr::new(text),
        extra_data: type_tag(MARKDOWN),
    }
}

fn ticket_title(text: &str) -> lexicons::org_tangled::track::ticket::TicketTitle {
    lexicons::org_tangled::track::ticket::TicketTitle::MarkdownInline(Box::new(inline(text)))
}

fn ticket_body(text: &str) -> lexicons::org_tangled::track::ticket::TicketBody {
    lexicons::org_tangled::track::ticket::TicketBody::Markdown(Box::new(markdown(text)))
}

pub(crate) fn record_value<R>(record: &R) -> Result<serde_json::Value>
where
    R: serde::Serialize + jacquard_common::types::collection::Collection,
{
    serde_json::to_value(record).map_err(|error| Error::request(R::NSID, error.to_string()))
}

pub(crate) struct NewTicket<'a> {
    pub title: &'a str,
    pub body: Option<&'a str>,
    pub assignees: Vec<jacquard_common::types::string::Did>,
    pub labels: &'a [String],
    pub target_branch: Option<&'a str>,
}

impl NewTicket<'_> {
    pub(crate) async fn record(self, client: &Tangled, repo: &RepoDid) -> Result<TicketRecord> {
        let keys = match self.labels.is_empty() {
            true => Vec::new(),
            false => {
                let definitions = crate::labels::definitions(client, repo).await?;
                crate::labels::keys_of(&definitions, self.labels)?
            }
        };
        Ok(TicketRecord {
            assignees: (!self.assignees.is_empty()).then_some(self.assignees),
            body: self
                .body
                .filter(|body| !body.trim().is_empty())
                .map(ticket_body),
            created_at: jacquard_common::types::datetime::Datetime::now(),
            labels: None,
            state: jacquard_common::SmolStr::new_static(TicketState::Open.as_str()),
            tangled_labels: label_tokens(&keys)?,
            target_branch: self.target_branch.map(jacquard_common::SmolStr::new),
            title: ticket_title(self.title),
            extra_data: None,
        })
    }
}

fn label_tokens<T: serde::de::DeserializeOwned>(keys: &[String]) -> Result<Option<T>> {
    if keys.is_empty() {
        return Ok(None);
    }
    let tokens: Vec<serde_json::Value> = keys
        .iter()
        .map(|key| serde_json::json!({ "$type": LABEL_TOKEN, "key": key }))
        .collect();
    decode(TICKET_COLLECTION, tokens).map(Some)
}

#[derive(Debug, Clone)]
pub(crate) enum LabelChange {
    Set(Vec<String>),
    Add(Vec<String>),
    Remove(Vec<String>),
}

fn resolve_labels(
    definitions: &[crate::models::LabelDefinition],
    changes: Vec<LabelChange>,
) -> Result<Vec<LabelChange>> {
    changes
        .into_iter()
        .map(|change| match change {
            LabelChange::Set(names) => {
                crate::labels::keys_of(definitions, &names).map(LabelChange::Set)
            }
            LabelChange::Add(names) => {
                crate::labels::keys_of(definitions, &names).map(LabelChange::Add)
            }
            LabelChange::Remove(names) => Ok(LabelChange::Remove(
                names
                    .iter()
                    .map(|name| {
                        crate::labels::find(definitions, name)
                            .map_or_else(|| name.trim().to_owned(), |label| label.key.clone())
                    })
                    .collect(),
            )),
        })
        .collect()
}

fn apply_labels(record: &mut TicketRecord, changes: Vec<LabelChange>) -> Result<()> {
    let mut keys = crate::models::tickets::label_keys_of(record);
    for change in changes {
        match change {
            LabelChange::Set(next) => keys = next,
            LabelChange::Add(more) => keys.extend(more),
            LabelChange::Remove(gone) => keys.retain(|key| !gone.contains(key)),
        }
        let mut seen = std::collections::HashSet::new();
        keys.retain(|key| seen.insert(key.clone()));
    }
    record.tangled_labels = label_tokens(&keys)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub(crate) struct Search {
    pub kind: Option<TicketKind>,
    pub states: Vec<TicketState>,
    pub author: Option<jacquard_common::types::string::Did>,
    pub labels: Vec<String>,
    pub query: Option<String>,
    pub direction: Direction,
    pub per_page: Option<u8>,
}

impl Search {
    fn q(&self) -> Option<jacquard_common::SmolStr> {
        let every = TicketState::ALL
            .iter()
            .all(|state| self.states.contains(state));
        let states = (!self.states.is_empty() && !every).then(|| {
            let names: Vec<&str> = self.states.iter().map(|state| state.as_str()).collect();
            format!("is:{}", names.join(","))
        });
        let parts: Vec<String> = states
            .into_iter()
            .chain(self.query.iter().map(|query| query.trim().to_owned()))
            .filter(|part| !part.is_empty())
            .collect();
        (!parts.is_empty()).then(|| jacquard_common::SmolStr::new(parts.join(" ")))
    }
}

fn nsid(raw: &str) -> Result<jacquard_common::types::string::Nsid> {
    jacquard_common::types::string::Nsid::new_owned(raw).map_err(|_| Error::invalid("nsid", raw))
}

fn handle_of(
    data: &serde_json::Value,
    did: &str,
) -> Option<jacquard_common::types::string::Handle> {
    data.get(did)?
        .get(AUTHOR_SOURCE)?
        .get(crate::models::identity::RESOLVE_IDENTITY)?
        .get("handle")?
        .as_str()
        .filter(|handle| *handle != INVALID_HANDLE)
        .and_then(|handle| jacquard_common::types::string::Handle::new_owned(handle).ok())
}

pub(crate) fn search_page(
    client: &Tangled,
    repo: Option<jacquard_common::types::string::Did>,
    search: Search,
    cursor: Option<String>,
) -> futures::future::BoxFuture<'_, Result<Page<Ticket>>> {
    Box::pin(async move {
        let query = lexicons::org_tangled::search::query::Query {
            author: search.author.clone(),
            cursor: cursor.map(jacquard_common::SmolStr::new),
            kind: search
                .kind
                .map(|kind| jacquard_common::SmolStr::new_static(kind.as_str())),
            label: (!search.labels.is_empty()).then(|| {
                search
                    .labels
                    .iter()
                    .map(jacquard_common::SmolStr::new)
                    .collect()
            }),
            limit: search.per_page.map(i64::from),
            nsid: Some(nsid(TICKET_COLLECTION)?),
            offset: None,
            q: search.q(),
            repo: repo.clone(),
            since: None,
            sort: Some(jacquard_common::SmolStr::new_static(
                search.direction.sort(),
            )),
            until: None,
        };
        let request = lexicons::org_tangled::query::enrich_response::EnrichResponse {
            enrich: vec![lexicons::org_tangled::query::enrich_response::LinkDescriptor {
                source: jacquard_common::SmolStr::new_static(AUTHOR_SOURCE),
                targets: Some(vec![
                    jacquard_common::SmolStr::new_static("hits[].author"),
                    jacquard_common::SmolStr::new_static("hits[].uri"),
                ]),
                r#type: lexicons::org_tangled::query::enrich_response::LinkDescriptorType::BlueMicrocosmIdentityResolveMiniDoc,
                extra_data: None,
            }],
            params: Some(decode(SEARCH, &query)?),
            viewer: None,
            xrpc: nsid(SEARCH)?,
            extra_data: None,
        };
        let enriched = client.xrpc(&request).await?;
        let output: lexicons::org_tangled::search::query::QueryOutput =
            decode(SEARCH, &enriched.output)?;
        let data: serde_json::Value = decode(SEARCH, &enriched.data)?;
        let items = output
            .hits
            .into_iter()
            .map(|hit| {
                let did = match hit.author {
                    Some(did) => did,
                    None => {
                        jacquard_common::types::string::Did::new_owned(hit.uri.authority().as_str())
                            .map_err(|_| Error::invalid("ticket author", hit.uri.as_str()))?
                    }
                };
                let author = Author {
                    handle: handle_of(&data, did.as_str()),
                    did,
                };
                Ticket::from_parts(
                    hit.uri,
                    hit.cid,
                    author,
                    hit.state.as_deref(),
                    hit.comment_count
                        .and_then(|count| u64::try_from(count).ok())
                        .unwrap_or_default(),
                    decode(TICKET_COLLECTION, &hit.value)?,
                )
            })
            .collect::<Result<Vec<_>>>()?;
        let cursor = output.cursor.map(|cursor| cursor.to_string());
        let total = output.total.and_then(|total| u64::try_from(total).ok());
        Ok(Page::with_next(
            items,
            cursor,
            total,
            move |client: &Tangled, cursor: String| {
                let repo = repo.clone();
                let search = search.clone();
                search_page(client, repo, search, Some(cursor))
            },
        ))
    })
}

pub(crate) async fn get(
    client: &Tangled,
    repo: &RepoDid,
    rkey: &str,
    kind: Option<TicketKind>,
) -> Result<Ticket> {
    let uri = crate::models::tickets::ticket_uri(repo, rkey)?;
    let viewing = async {
        client
            .xrpc(
                &lexicons::org_tangled::track::get_ticket_view::GetTicketView { uri: uri.clone() },
            )
            .await
            .map_err(|error| {
                if error.is_not_found() {
                    Error::NotFound {
                        item: uri.to_string(),
                    }
                } else {
                    error
                }
            })
    };
    let count = lexicons::org_tangled::feed::count_comments::CountComments {
        subject: uri.clone(),
    };
    let counting = client.xrpc(&count);
    let (view, counted) = futures::try_join!(viewing, counting)?;
    let view = view.value;
    let author = Author {
        did: view.author.did.clone(),
        handle: Some(view.author.handle.clone()).filter(|handle| handle.as_str() != INVALID_HANDLE),
    };
    let mut record: serde_json::Value = decode(TICKET_COLLECTION, &view)?;
    if let Some(fields) = record.as_object_mut() {
        for key in ["uri", "cid", "author", "repo"] {
            fields.remove(key);
        }
        fields.insert(
            "$type".into(),
            serde_json::Value::String(TICKET_COLLECTION.into()),
        );
    }
    let ticket = Ticket::from_parts(
        view.uri,
        Some(view.cid),
        author,
        Some(view.state.as_str()),
        u64::try_from(counted.count).unwrap_or_default(),
        record,
    )?;
    if let Some(kind) = kind
        && ticket.kind() != kind
    {
        return Err(Error::WrongKind {
            uri: uri.to_string(),
            expected: kind.noun(),
        });
    }
    Ok(ticket)
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Changes {
    pub title: Option<String>,
    pub body: Option<String>,
    pub state: Option<TicketState>,
    pub assignees: Option<Vec<jacquard_common::types::string::Did>>,
    pub labels: Vec<LabelChange>,
}

impl Changes {
    pub(crate) fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.body.is_none()
            && self.state.is_none()
            && self.assignees.is_none()
            && self.labels.is_empty()
    }

    fn apply(self, record: &mut TicketRecord, labels: Vec<LabelChange>) -> Result<()> {
        if let Some(title) = self.title {
            record.title = ticket_title(&title);
        }
        if let Some(body) = self.body {
            if body.trim().is_empty() {
                record.body = None;
            } else {
                match &mut record.body {
                    Some(lexicons::org_tangled::track::ticket::TicketBody::Markdown(current)) => {
                        current.text = jacquard_common::SmolStr::new(body)
                    }
                    _ => record.body = Some(ticket_body(&body)),
                }
            }
        }
        if let Some(state) = self.state {
            record.state = jacquard_common::SmolStr::new_static(state.as_str());
        }
        if let Some(assignees) = self.assignees {
            record.assignees = (!assignees.is_empty()).then_some(assignees);
        }
        if !labels.is_empty() {
            apply_labels(record, labels)?;
        }
        Ok(())
    }
}

pub(crate) async fn update(
    client: &Tangled,
    repo: &RepoDid,
    rkey: &str,
    changes: Changes,
    policy: Option<WritePolicy>,
) -> Result<Written> {
    if changes.is_empty() {
        return Err(Error::request(TICKET_COLLECTION, "no changes requested"));
    }
    let writer = crate::repos::writer(client, repo, policy).await?;
    let uri = crate::models::tickets::ticket_uri(repo, rkey)?;
    let mut changes = changes;
    let labels = match changes.labels.is_empty() {
        true => Vec::new(),
        false => {
            let definitions = crate::labels::definitions(client, repo).await?;
            resolve_labels(&definitions, std::mem::take(&mut changes.labels))?
        }
    };
    let current = writer.read(&uri).await?;
    let mut record: TicketRecord = decode(TICKET_COLLECTION, &current.value)?;
    let before = record.clone();
    changes.apply(&mut record, labels)?;
    if record == before {
        return Err(Error::Unchanged {
            uri: uri.to_string(),
        });
    }
    let next = record_value(&record)?;
    writer.edit_from(current, &next).await
}

pub(crate) async fn delete(client: &Tangled, repo: &RepoDid, rkey: &str) -> Result<()> {
    let writer = crate::repos::writer(client, repo, None).await?;
    let uri = crate::models::tickets::ticket_uri(repo, rkey)?;
    let current = writer.read(&uri).await?;
    writer.erase(&uri, &current.cid).await
}

pub(crate) async fn create_comment(
    client: &Tangled,
    repo: &RepoDid,
    rkey: &str,
    body: &str,
    reply_to: Option<&jacquard_common::types::string::AtUri>,
    policy: Option<WritePolicy>,
) -> Result<Written> {
    let writer = crate::repos::writer(client, repo, policy).await?;
    let uri = crate::models::tickets::ticket_uri(repo, rkey)?;
    let subject = writer.read(&uri).await?;
    let strong = |uri: &jacquard_common::types::string::AtUri,
                  cid: &jacquard_common::types::cid::Cid|
     -> Result<lexicons::com_atproto::repo::strong_ref::StrongRef> {
        decode(
            COMMENT_COLLECTION,
            serde_json::json!({ "uri": uri, "cid": cid }),
        )
    };
    let reply_to = match reply_to {
        Some(parent) => {
            let parent = writer.read(parent).await?;
            Some(strong(&parent.uri, &parent.cid)?)
        }
        None => None,
    };
    let record = CommentRecord {
        body: lexicons::org_tangled::feed::comment::CommentBody::Markdown(Box::new(markdown(body))),
        created_at: jacquard_common::types::datetime::Datetime::now(),
        embed: None,
        reply_to,
        subject: lexicons::org_tangled::feed::comment::CommentSubject::StrongRef(Box::new(strong(
            &subject.uri,
            &subject.cid,
        )?)),
        extra_data: None,
    };
    writer
        .create(repo, COMMENT_COLLECTION, record_value(&record)?)
        .await
}

pub(crate) fn comments_page(
    client: &Tangled,
    subject: jacquard_common::types::string::AtUri,
    direction: Direction,
    per_page: Option<u8>,
    cursor: Option<String>,
) -> futures::future::BoxFuture<'_, Result<Page<Comment>>> {
    Box::pin(async move {
        let request = lexicons::org_tangled::feed::list_comments::ListComments {
            subject: subject.clone(),
            cursor: cursor.map(jacquard_common::SmolStr::new),
            offset: None,
            limit: per_page.map(i64::from),
            order: Some(jacquard_common::SmolStr::new_static(direction.as_str())),
        };
        let output = client.xrpc(&request).await?;
        let cursor = output.cursor.map(|cursor| cursor.to_string());
        Ok(Page::with_next(
            output.items,
            cursor,
            None,
            move |client: &Tangled, cursor: String| {
                let subject = subject.clone();
                comments_page(client, subject, direction, per_page, Some(cursor))
            },
        ))
    })
}

/// A scope of tickets: the issues or the pull requests of a repository.
pub trait TicketScope: Collection<Key = Rkey> + Deletable {
    #[doc(hidden)]
    fn repo(&self) -> &RepoDid;
}

/// A type that a ticket list returns: [`Issue`], [`Pull`] or [`Ticket`].
pub trait TicketItem: Sealed + Send + 'static {
    #[doc(hidden)]
    const KIND: Option<TicketKind>;
    #[doc(hidden)]
    const STATES: &'static [TicketState];
    #[doc(hidden)]
    fn from_ticket(ticket: Ticket) -> Self;
}

impl Sealed for Ticket {}
impl Sealed for Issue {}
impl Sealed for Pull {}

impl TicketItem for Ticket {
    const KIND: Option<TicketKind> = None;
    const STATES: &'static [TicketState] = &[];

    fn from_ticket(ticket: Ticket) -> Self {
        ticket
    }
}

impl TicketItem for Issue {
    const KIND: Option<TicketKind> = Some(TicketKind::Issue);
    const STATES: &'static [TicketState] = &[TicketState::Open];

    fn from_ticket(ticket: Ticket) -> Self {
        Self { ticket }
    }
}

impl TicketItem for Pull {
    const KIND: Option<TicketKind> = Some(TicketKind::Pull);
    const STATES: &'static [TicketState] = &[TicketState::Open];

    fn from_ticket(ticket: Ticket) -> Self {
        Self { ticket }
    }
}

pub(crate) fn read_ticket<'a, T: TicketItem>(
    client: &'a Tangled,
    repo: &'a RepoDid,
    rkey: &'a Rkey,
) -> futures::future::BoxFuture<'a, Result<T>> {
    Box::pin(async move {
        get(client, repo, rkey.as_str(), T::KIND)
            .await
            .map(T::from_ticket)
    })
}

pub(crate) fn delete_ticket<'a>(
    client: &'a Tangled,
    repo: &'a RepoDid,
    rkey: &'a Rkey,
) -> futures::future::BoxFuture<'a, Result<()>> {
    Box::pin(delete(client, repo, rkey.as_str()))
}

impl<T: TicketScope> Handler<T>
where
    T::Item: TicketItem,
{
    /// Lists the tickets of the repository. The newest come first.
    ///
    /// ```no_run
    /// # async fn run(issues: tangled::issues::IssueHandler) -> tangled::Result<()> {
    /// let page = issues
    ///     .list()
    ///     // Optional parameters
    ///     .states([tangled::models::TicketState::Open])
    ///     .labels(["bug"])
    ///     .query("crash")
    ///     .per_page(50)
    ///     // Send the request
    ///     .send()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn list(&self) -> ListTicketsBuilder<T::Item, list_tickets_builder::SetRepo> {
        ListTickets::builder(self.client.clone()).repo(self.scope.repo().clone())
    }

    /// Changes a ticket. Set the changes, then call `send()`.
    ///
    /// ```no_run
    /// # async fn run(issues: tangled::issues::IssueHandler) -> tangled::Result<()> {
    /// issues
    ///     .update(42)
    ///     .title("Crash on push")
    ///     .remove_labels(["needs triage"])
    ///     .send()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn update(&self, rkey: impl Into<Rkey>) -> UpdateTicketBuilder {
        UpdateTicket::builder(self.client.clone(), self.scope.repo().clone(), rkey.into())
    }

    /// Closes a ticket. This is [`update`](Self::update) with the state
    /// [`Closed`](TicketState::Closed).
    pub fn close(
        &self,
        rkey: impl Into<Rkey>,
    ) -> UpdateTicketBuilder<update_ticket_builder::SetState> {
        self.update(rkey).state(TicketState::Closed)
    }

    /// Opens a ticket again. This is [`update`](Self::update) with the state
    /// [`Open`](TicketState::Open).
    pub fn reopen(
        &self,
        rkey: impl Into<Rkey>,
    ) -> UpdateTicketBuilder<update_ticket_builder::SetState> {
        self.update(rkey).state(TicketState::Open)
    }

    /// Creates a [`TicketCommentHandler`](crate::comments::TicketCommentHandler)
    /// for the comments of a ticket.
    pub fn comments(&self, rkey: impl Into<Rkey>) -> crate::comments::TicketCommentHandler {
        self.with(crate::comments::TicketComments::new(
            self.scope.repo().clone(),
            rkey.into(),
        ))
    }
}

/// A request that lists tickets. Get it from `list()` on an
/// [`IssueHandler`](crate::issues::IssueHandler) or a
/// [`PullHandler`](crate::pulls::PullHandler), or from
/// [`SearchHandler::tickets`](crate::search::SearchHandler#method.tickets).
#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a ticket list. Set the filters, then call `send()`.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct ListTickets<T: TicketItem> {
    #[builder(start_fn)]
    client: Tangled,
    /// Lists only the tickets of this repository.
    repo: Option<RepoDid>,
    /// Lists only the tickets in one of these states. An empty list lists all
    /// tickets. The default is open tickets for issue and pull request lists,
    /// and all tickets for a search.
    #[builder(default = T::STATES.to_vec(), with = |states: impl IntoIterator<Item = TicketState>| {
        let mut states: Vec<TicketState> = states.into_iter().collect();
        states.dedup();
        states
    })]
    states: Vec<TicketState>,
    /// Lists only the tickets that this account opened.
    author: Option<jacquard_common::types::string::Did>,
    /// Lists only the tickets that have all of these labels. Use the label
    /// names.
    #[builder(default, with = |labels: impl IntoIterator<Item = impl Into<String>>| {
        labels.into_iter().map(Into::into).collect()
    })]
    labels: Vec<String>,
    /// Search text. It can have qualifiers, for example `label:bug`. The
    /// syntax is the same as the search box of the Tangled web app.
    #[builder(into)]
    query: Option<String>,
    /// The sort order, by the time of creation. The default is newest first.
    #[builder(default)]
    direction: Direction,
    /// The number of tickets on each page.
    per_page: Option<u8>,
    /// The cursor of the page to get.
    #[builder(into)]
    cursor: Option<String>,
    #[builder(skip)]
    item: PhantomData<fn() -> T>,
}

impl<T: TicketItem> ListTickets<T> {
    async fn run(self) -> Result<Page<T>> {
        let search = Search {
            kind: T::KIND,
            states: self.states,
            author: self.author,
            labels: self.labels,
            query: self.query,
            direction: self.direction,
            per_page: self.per_page,
        };
        let repo = self.repo.map(|repo| repo.as_did().clone());
        let page = search_page(&self.client, repo, search, self.cursor).await?;
        Ok(page.map(T::from_ticket))
    }
}

impl<T: TicketItem, S: list_tickets_builder::IsComplete> ListTicketsBuilder<T, S> {
    /// Sends the request.
    pub async fn send(self) -> Result<Page<T>> {
        self.finish().run().await
    }
}

impl<T: TicketItem, S: list_tickets_builder::IsComplete> Request for ListTicketsBuilder<T, S> {
    type Output = Page<T>;

    async fn send(self) -> Result<Page<T>> {
        self.finish().run().await
    }
}

/// A request that changes a ticket. Get it from `update()`, `close()` or
/// `reopen()` on an [`IssueHandler`](crate::issues::IssueHandler) or a
/// [`PullHandler`](crate::pulls::PullHandler).
///
/// The SDK reads the record from the knot, applies the changes, and writes it
/// back. The label calls take label names or label keys.
#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a change to a ticket. Set the changes, then call
        /// `send()`. This needs an account.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
    on(String, into),
)]
pub(crate) struct UpdateTicket {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    repo: RepoDid,
    #[builder(start_fn)]
    rkey: Rkey,
    /// Sets the title.
    title: Option<String>,
    /// Sets the body. An empty body removes the body.
    body: Option<String>,
    /// Sets the state.
    state: Option<TicketState>,
    /// Sets the labels. This removes the labels that are not in the list.
    #[builder(with = |labels: impl IntoIterator<Item = impl Into<String>>| {
        labels.into_iter().map(Into::into).collect()
    })]
    labels: Option<Vec<String>>,
    /// Adds labels. A label that the ticket has already does not change.
    #[builder(with = |labels: impl IntoIterator<Item = impl Into<String>>| {
        labels.into_iter().map(Into::into).collect()
    })]
    add_labels: Option<Vec<String>>,
    /// Removes labels.
    #[builder(with = |labels: impl IntoIterator<Item = impl Into<String>>| {
        labels.into_iter().map(Into::into).collect()
    })]
    remove_labels: Option<Vec<String>>,
    /// Sets the accounts that work on the ticket.
    #[builder(with = |assignees: impl IntoIterator<Item = jacquard_common::types::string::Did>| {
        assignees.into_iter().collect()
    })]
    assignees: Option<Vec<jacquard_common::types::string::Did>>,
    /// Sets the write policy of this request. The default is the policy of
    /// the client.
    policy: Option<WritePolicy>,
}

impl UpdateTicket {
    async fn run(self) -> Result<Written> {
        let labels = [
            self.labels.map(LabelChange::Set),
            self.add_labels.map(LabelChange::Add),
            self.remove_labels.map(LabelChange::Remove),
        ]
        .into_iter()
        .flatten()
        .collect();
        let changes = Changes {
            title: self.title,
            body: self.body,
            state: self.state,
            assignees: self.assignees,
            labels,
        };
        update(
            &self.client,
            &self.repo,
            self.rkey.as_str(),
            changes,
            self.policy,
        )
        .await
    }
}

crate::handler::request!(UpdateTicketBuilder, update_ticket_builder, Written);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_serialize_with_their_type() {
        let ticket = TicketRecord {
            assignees: None,
            body: Some(ticket_body("body")),
            created_at: jacquard_common::types::datetime::Datetime::now(),
            labels: None,
            state: jacquard_common::SmolStr::new_static(TicketState::Open.as_str()),
            tangled_labels: None,
            target_branch: Some(jacquard_common::SmolStr::new_static("main")),
            title: ticket_title("title"),
            extra_data: None,
        };
        let value = record_value(&ticket).unwrap();
        assert_eq!(value["$type"], TICKET_COLLECTION);
        assert_eq!(value["targetBranch"], "main");
        let label = crate::models::labels::LabelRecord {
            color: None,
            created_at: jacquard_common::types::datetime::Datetime::now(),
            name: jacquard_common::SmolStr::new_static("bug"),
            extra_data: None,
        };
        assert_eq!(
            record_value(&label).unwrap()["$type"],
            crate::models::labels::LABEL_COLLECTION
        );
    }
}
