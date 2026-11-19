//! Receive changes to a repository or a ticket.
//!
//! This module needs the `events` feature. It connects to a Jetstream server. The
//! default server is [`DEFAULT_JETSTREAM`].
//!
//! Use the [`Events`](crate::Events) trait to start. [`Repo`] and
//! [`Ticket`] use it. Call `events()` to get an [`Events`] builder.
//! Set the options, then call [`subscribe`](Events::subscribe).
//!
//! # Example
//!
//! ```no_run
//! use futures::TryStreamExt as _;
//! use tangled::Events as _;
//! use tangled::events;
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//! let repo = tangled.repo(tangled.resolve_repo("tangled.org", "core").await?).get().send().await?;
//! let mut stream = repo
//!     .events()
//!     .collections([tangled::events::Collection::Ticket])
//!     .subscribe()
//!     .await?;
//!
//! while let Some(event) = stream.try_next().await? {
//!     if let Some(ticket) = events::record::<serde_json::Value>(&event)? {
//!         println!("{}", ticket["title"]["text"]);
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Scopes
//!
//! A repository stream can receive all [`Collection`]s. It receives each event
//! for the repository.
//!
//! A ticket stream receives the ticket, and the comments, reactions and patches
//! that are about the ticket. It can only receive [`Collection::Ticket`],
//! [`Collection::Comment`], [`Collection::Reaction`] and [`Collection::Patch`].
//!
//! The SDK finds the records that are about a ticket from the events that it
//! receives. A delete has no subject. Thus the SDK cannot connect the delete of a
//! record to the ticket if it did not receive that record before. A
//! [`cursor`](Events::cursor) can send old events to the SDK first.
//!
//! # Reconnection
//!
//! By default, the stream connects again after the connection stops. It starts
//! from the last cursor that it received. Thus you can receive an event two times.
//! The first wait is 1 second. Each wait after a failure is two times longer, to
//! a maximum of 30 seconds.
//!
//! When you drop the stream, the SDK closes the connection.

mod filter;
mod stream;

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use crate::error::{Error, Result};
use crate::models::Repo;
use crate::models::Ticket;

pub use jacquard_common::jetstream::{CommitOperation, JetstreamCommit, JetstreamMessage};
pub use stream::EventStream;

/// The Jetstream server that [`Events`] uses by default.
pub const DEFAULT_JETSTREAM: &str = "wss://index.tangled.network/subscribe";

/// A collection that a stream can receive.
///
/// You can parse a collection from its NSID or its short name:
///
/// ```
///
/// assert_eq!("ticket".parse::<tangled::events::Collection>().unwrap(), tangled::events::Collection::Ticket);
/// assert_eq!("org.tangled.git.refs".parse::<tangled::events::Collection>().unwrap(), tangled::events::Collection::Refs);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Collection {
    /// `org.tangled.git.refs`: the branches and tags of the repository.
    Refs,
    /// `org.tangled.track.ticket`: issues and pull requests.
    Ticket,
    /// `org.tangled.feed.comment`: comments.
    Comment,
    /// `org.tangled.feed.reaction`: reactions.
    Reaction,
    /// `org.tangled.repo.artifact`: commit artifacts. Only a repository stream gets these.
    Artifact,
    /// `org.tangled.review.patch`: the patches of pull requests.
    Patch,
}

impl Collection {
    /// All collections.
    pub const ALL: [Self; 6] = [
        Self::Refs,
        Self::Ticket,
        Self::Comment,
        Self::Reaction,
        Self::Artifact,
        Self::Patch,
    ];

    /// Returns the NSID of the collection.
    pub const fn nsid(self) -> &'static str {
        match self {
            Self::Refs => <lexicons::org_tangled::git::refs::Refs as jacquard_common::types::collection::Collection>::NSID,
            Self::Ticket => crate::models::tickets::TICKET_COLLECTION,
            Self::Comment => crate::models::comments::COMMENT_COLLECTION,
            Self::Reaction => <lexicons::org_tangled::feed::reaction::Reaction as jacquard_common::types::collection::Collection>::NSID,
            Self::Artifact => <lexicons::org_tangled::repo::artifact::Artifact as jacquard_common::types::collection::Collection>::NSID,
            Self::Patch => <lexicons::org_tangled::review::patch::Patch as jacquard_common::types::collection::Collection>::NSID,
        }
    }
}

impl fmt::Display for Collection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Refs => "refs",
            Self::Ticket => "ticket",
            Self::Comment => "comment",
            Self::Reaction => "reaction",
            Self::Artifact => "artifact",
            Self::Patch => "patch",
        })
    }
}

impl FromStr for Collection {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|collection| value == collection.nsid() || value == collection.to_string())
            .ok_or_else(|| Error::invalid("event collection", value))
    }
}

#[derive(Debug, Clone)]
enum Scope {
    Repo(jacquard_common::types::string::Did),
    Ticket {
        uri: jacquard_common::types::string::AtUri,
    },
}

impl Scope {
    fn repo(&self) -> String {
        match self {
            Self::Repo(repo) => repo.as_str().to_owned(),
            Self::Ticket { uri } => uri.authority().as_str().to_owned(),
        }
    }

    fn collections(&self) -> &[Collection] {
        match self {
            Self::Repo(_) => &Collection::ALL,
            Self::Ticket { .. } => &[
                Collection::Ticket,
                Collection::Comment,
                Collection::Reaction,
                Collection::Patch,
            ],
        }
    }
}

/// The options of a stream.
///
/// Get this from [`Events::events`](crate::Events::events). By default, the
/// stream receives all collections of its scope, from now, and connects again
/// when the connection stops.
#[derive(Debug, Clone)]
pub struct Events {
    scope: Scope,
    endpoint: url::Url,
    collections: BTreeSet<Collection>,
    cursor: Option<i64>,
    reconnect: bool,
    retry_delay: Duration,
}

impl Events {
    fn new(scope: Scope) -> Self {
        Self {
            collections: scope.collections().iter().copied().collect(),
            scope,
            endpoint: url::Url::parse(DEFAULT_JETSTREAM).expect("valid default jetstream URL"),
            cursor: None,
            reconnect: true,
            retry_delay: Duration::from_secs(1),
        }
    }

    /// Makes the options of a repository stream, from the DID of the
    /// repository.
    ///
    /// This is the same as [`Repo::events`](crate::Events::events), but you do
    /// not need to read the repository first.
    pub fn for_repo(repo: &jacquard_common::types::string::Did) -> Self {
        Self::new(Scope::Repo(repo.clone()))
    }

    /// Makes the options of a ticket stream, from the AT URI of the ticket.
    ///
    /// This is the same as [`Ticket::events`](crate::Events::events), but you
    /// do not need to read the ticket first.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `uri` is not the AT URI of a ticket.
    pub fn for_ticket(uri: &jacquard_common::types::string::AtUri) -> Result<Self> {
        let is_ticket = uri.collection().is_some_and(|collection| {
            collection.as_str() == crate::models::tickets::TICKET_COLLECTION
        });
        if !is_ticket || uri.rkey().is_none() {
            return Err(Error::invalid("ticket AT-URI", uri.as_str()));
        }
        Ok(Self::new(Scope::Ticket { uri: uri.clone() }))
    }

    /// Sets the Jetstream server.
    ///
    /// The URL must use `ws` or `wss`. Its path must end with `/subscribe`. If the
    /// path is `/`, the SDK adds `/subscribe`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if the URL does not obey these rules.
    pub fn endpoint(mut self, endpoint: &str) -> Result<Self> {
        let mut url =
            url::Url::parse(endpoint).map_err(|_| Error::invalid("jetstream URL", endpoint))?;
        if !matches!(url.scheme(), "ws" | "wss")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::invalid("jetstream URL", endpoint));
        }
        if url.path() == "/" {
            url.set_path("/subscribe");
        }
        if !url.path().ends_with("/subscribe") {
            return Err(Error::invalid("jetstream subscription URL", endpoint));
        }
        self.endpoint = url;
        Ok(self)
    }

    /// Sets the collections that the stream receives.
    ///
    /// Each collection must be in the scope of the stream. See [Scopes](self#scopes).
    pub fn collections(mut self, collections: impl IntoIterator<Item = Collection>) -> Self {
        self.collections = collections.into_iter().collect();
        self
    }

    /// Starts the stream from a cursor, in microseconds since the Unix epoch.
    ///
    /// Get the cursor of an event with [`cursor`](fn@cursor). The server keeps old
    /// events for a limited time only.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `cursor` is less than zero.
    pub fn cursor(mut self, cursor: i64) -> Result<Self> {
        if cursor < 0 {
            return Err(Error::invalid("jetstream cursor", cursor.to_string()));
        }
        self.cursor = Some(cursor);
        Ok(self)
    }

    /// Sets if the stream connects again after the connection stops.
    ///
    /// If this is `false`, the stream ends when the server closes it. It returns an
    /// error after a transport failure.
    pub fn reconnect(mut self, reconnect: bool) -> Self {
        self.reconnect = reconnect;
        self
    }

    /// Sets the first wait before the stream connects again.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `delay` is zero or more than 30 seconds.
    pub fn retry_delay(mut self, delay: Duration) -> Result<Self> {
        if delay.is_zero() || delay > Duration::from_secs(30) {
            return Err(Error::invalid(
                "reconnect delay (0 < delay <= 30s)",
                format!("{delay:?}"),
            ));
        }
        self.retry_delay = delay;
        Ok(self)
    }
}

impl crate::Events for Repo {
    fn events(&self) -> Events {
        Events::new(Scope::Repo(self.did.clone()))
    }
}

impl crate::Events for Ticket {
    fn events(&self) -> Events {
        Events::new(Scope::Ticket {
            uri: self.uri.clone(),
        })
    }
}

/// Reads the record of a commit event as `T`.
///
/// Returns `None` for a delete, and for an event that is not a commit.
///
/// # Errors
///
/// Returns [`Error::Decode`] if the record is not a valid `T`.
pub fn record<T: serde::de::DeserializeOwned>(event: &JetstreamMessage) -> Result<Option<T>> {
    match event {
        JetstreamMessage::Commit { commit, .. } => commit
            .record
            .as_ref()
            .map(|record| {
                serde_json::to_vec(record)
                    .and_then(|json| serde_json::from_slice(&json))
                    .map_err(|error| Error::Decode {
                        nsid: "jetstream".into(),
                        message: error.to_string(),
                    })
            })
            .transpose(),
        _ => Ok(None),
    }
}

/// Returns the AT URI of the record of a commit event.
///
/// Returns `None` for an event that is not a commit.
pub fn uri(event: &JetstreamMessage) -> Result<Option<jacquard_common::types::string::AtUri>> {
    match event {
        JetstreamMessage::Commit { did, commit, .. } => {
            jacquard_common::types::string::AtUri::from_parts_owned(
                did.as_str(),
                commit.collection.as_str(),
                commit.rkey.as_str(),
            )
            .map(Some)
            .map_err(|error| Error::Decode {
                nsid: "jetstream".into(),
                message: error.to_string(),
            })
        }
        _ => Ok(None),
    }
}

/// Returns the cursor of an event. Give it to [`Events::cursor`] to start from this event.
pub fn cursor(event: &JetstreamMessage) -> i64 {
    match event {
        JetstreamMessage::Commit { time_us, .. }
        | JetstreamMessage::Identity { time_us, .. }
        | JetstreamMessage::Account { time_us, .. } => *time_us,
    }
}
