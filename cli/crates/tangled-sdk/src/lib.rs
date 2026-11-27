//! # Tangled: a typed Rust client for the Tangled API
//!
//! The SDK has two sets of APIs. The **semantic API** gives typed handlers,
//! request builders and models for the [Tangled](https://tangled.org) API.
//! The **HTTP API** sends any XRPC request with the same client, for the parts
//! that the semantic API does not have.
//!
//! ## Semantic API
//!
//! The handlers take DIDs. First resolve a name to a DID with the client.
//! Then make a handler for it. A handler does not send a request.
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//!
//! // Resolve the owner and the name to the DID of the repository. The
//! // client keeps the result in its cache.
//! let core = tangled.resolve_repo("tangled.org", "core").await?;
//! let repo = tangled.repo(core);
//! # Ok(())
//! # }
//! ```
//!
//! These modules have the handlers and their request builders:
//!
//! - [`repos`] for a repository.
//! - [`issues`] for the issues of a repository.
//! - [`pulls`] for the pull requests of a repository.
//! - [`patches`] for the patches of a pull request.
//! - [`comments`] for the comments of an issue or a pull request.
//! - [`labels`] for the label definitions of a repository.
//! - [`pipelines`] for the CI pipelines of a repository, on its spindle.
//! - [`tickets`] for the calls that issues and pull requests share.
//! - [`users`] for an account.
//! - [`search`] to search issues and pull requests.
//! - [`current`] for the account of the client.
//! - [`events`] for changes to a repository or a ticket, live. Needs the
//!   `events` feature.
//!
//! The [`models`] module has the types that the requests return. Other
//! modules:
//!
//! - [`resolve`] to resolve handles and repository names, with a cache that
//!   you can replace.
//! - [`auth`] to log in with a password and to keep sessions, and [`oauth`]
//!   to log in with atproto OAuth.
//! - [`write`](mod@write) for the way the SDK writes records to a knot, with
//!   retries, attestation and rollback.
//! - [`handler`] for the handler type and the [`Request`](handler::Request)
//!   trait.
//! - [`params`] for the parameter types of the builders.
//! - [`transport`] to use your own HTTP client.
//!
//! #### Getting an issue
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//! let core = tangled.resolve_repo("tangled.org", "core").await?;
//!
//! // Get issue 42 of the repository.
//! let issue = tangled.repo(core).issues().read(42).send().await?;
//! println!("{} by {}", issue.title(), issue.author.name());
//! # Ok(())
//! # }
//! ```
//!
//! All calls return a request builder. Set the optional parameters, then call
//! `send()`. A missing required parameter is a compile error.
//!
//! #### Listing issues
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! use tangled::{models, params};
//!
//! let tangled = tangled::instance();
//! let core = tangled.resolve_repo("tangled.org", "core").await?;
//!
//! // The first page of all issues.
//! let mut page = tangled
//!     .repo(core)
//!     .issues()
//!     .list()
//!     // Optional parameters
//!     .states(models::TicketState::ALL)
//!     .labels(["bug"])
//!     .direction(params::Direction::Ascending)
//!     .per_page(50)
//!     // Send the request
//!     .send()
//!     .await?;
//!
//! // The next pages. Each page is one request.
//! loop {
//!     for issue in &page {
//!         println!("#{} {}", issue.rkey(), issue.title());
//!     }
//!     match tangled.get_page(&page).await? {
//!         Some(next) => page = next,
//!         None => break,
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! The SDK does not get all pages for you. A list call returns one
//! [`Page`]. Get the next page with [`Tangled::get_page`], or read the items
//! page by page with [`Page::into_stream`]. See the `paginate_tickets`
//! example.
//!
//! #### Reading a pull request and its patches
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//! let pulls = tangled.repo(tangled.resolve_repo("tangled.org", "core").await?).pulls();
//!
//! let pull = pulls.read(17).send().await?;
//! let patches = pulls.patches(17).list().send().await?;
//! println!("{}: {} versions", pull.title(), patches.len());
//! # Ok(())
//! # }
//! ```
//!
//! #### Creating an issue
//!
//! A write needs an account. The builder makes the typed record, and `send()`
//! writes it to the knot of the repository.
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance()
//!     .login("alice.example.com", "app-password")
//!     .send()
//!     .await?;
//! let core = tangled.resolve_repo("tangled.org", "core").await?;
//!
//! let written = tangled
//!     .repo(core)
//!     .issues()
//!     .create()
//!     .title("It crashes on push")
//!     .body("Steps:\n1. push")
//!     .send()
//!     .await?;
//! println!("made {}", written.uri);
//! # Ok(())
//! # }
//! ```
//!
//! #### Following a CI pipeline
//!
//! The pipelines of a repository are on its spindle, not on the appview. The
//! SDK finds the spindle from the manifest of the repository. Streaming a log
//! needs the `events` feature.
//!
//! ```no_run
//! # #[cfg(feature = "events")]
//! # async fn run() -> tangled::Result<()> {
//! use futures::TryStreamExt as _;
//!
//! let tangled = tangled::instance();
//! let pipelines = tangled.repo(tangled.resolve_repo("tangled.org", "core").await?).pipelines();
//!
//! let newest = pipelines.list().per_page(1).send().await?;
//! if let Some(pipeline) = newest.items.first() {
//!     let mut log = pipelines.workflows(pipeline).all_logs().send().await?;
//!     while let Some(frame) = log.try_next().await? {
//!         println!("{frame:?}");
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! ## Tickets, issues and pull requests
//!
//! Tangled keeps issues and pull requests in one record type: the **ticket**
//! (`org.tangled.track.ticket`). A ticket with a target branch is a pull
//! request. A ticket with no target branch is an issue. The code of a pull
//! request is in its **patches** (`org.tangled.review.patch`), one for each
//! version.
//!
//! Thus [`models::Ticket`] and [`models::Patch`] are the types under each
//! issue and pull request. [`models::Issue`] and [`models::Pull`] are
//! tickets. Both dereference to [`models::Ticket`]. See [`models::tickets`]
//! for more.
//!
//! The ticket calls take a [`params::Rkey`]: a record key such as `"42"`,
//! `"#42"` or `42`, or the [`write::Written`] of a ticket that you made.
//!
//! ## HTTP API
//!
//! The semantic API does not cover all of the Tangled API. The client has
//! methods to send any XRPC request with the same configuration:
//!
//! - [`Tangled::get`] and [`Tangled::post`] send a query or a procedure to the
//!   appview, and read the JSON response into your type.
//! - [`Tangled::_get`], [`Tangled::_post`] and [`Tangled::send`] do no other
//!   processing. They do not check the status.
//! - [`Tangled::xrpc`] sends a typed request from [`lexicons`], and
//!   [`Tangled::pds_xrpc`] sends one to the PDS of the account.
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let identity: serde_json::Value = tangled::instance()
//!     .get(
//!         "blue.microcosm.identity.resolveMiniDoc",
//!         Some(&[("identifier", "tangled.org")]),
//!     )
//!     .await?;
//!
//! let response = tangled::instance()
//!     ._get("org.tangled.repo.listRepos?limit=1")
//!     .await?;
//! println!("{}", response.status());
//! # Ok(())
//! # }
//! ```
//!
//! Use these methods to add your own calls to the client:
//!
//! ```
//!
//! trait LanguagesExt {
//!     async fn languages(&self, repo: &str) -> tangled::Result<serde_json::Value>;
//! }
//!
//! impl LanguagesExt for tangled::Tangled {
//!     async fn languages(&self, repo: &str) -> tangled::Result<serde_json::Value> {
//!         self.get("sh.tangled.git.temp.listLanguages", Some(&[("repo", repo), ("ref", "HEAD")]))
//!             .await
//!     }
//! }
//! ```
//!
//! ## Static API
//!
//! The SDK keeps one shared client, so that you do not have to pass a client
//! around.
//!
//! ```
//! // Sets the shared client, and returns it.
//! tangled::initialise(tangled::Tangled::default());
//! // Gets the shared client. If you did not call `initialise`, this is a
//! // default client with no account.
//! let tangled = tangled::instance();
//! ```
//!
//! ## Resolution and caching
//!
//! The client resolves handles and repository names with a
//! [`resolve::NameResolver`]. The resolver keeps its results in a
//! [`resolve::Cache`]. The default cache is in memory. Give your own resolver
//! to the [`TangledBuilder`] to change the cache or how long it keeps each
//! result. See [`resolve`].
//!
//! ## Authentication
//!
//! A login returns a copy of the client that uses the new session. To make it
//! the shared client, give it to [`initialise`]:
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance()
//!     .login("alice.example.com", "app-password")
//!     .send()
//!     .await?;
//! tangled::initialise(tangled);
//!
//! if let Some(session) = tangled::instance().session() {
//!     println!("{session:?}");
//! }
//! # Ok(())
//! # }
//! ```
//!
//! The client writes the session to its [`auth::SessionStore`] after the login
//! and after each refresh. [`Tangled::restore`] reads it back. All the clones
//! of a client share the session. See [`auth`].
//!
//! With the `oauth` feature, [`Tangled::oauth`] starts an atproto OAuth flow.
//! See [`oauth`].
//!
//! ## Writes, retries and attestation
//!
//! Issues, pull requests and comments live on the knot of the repository.
//! Each write has two steps: the SDK writes the record to the knot, then it
//! writes an attestation to the PDS of the account. The [`write::WritePolicy`]
//! of the client tells the SDK how to try each step again, and what to do if
//! the attestation fails. Each write request can have its own policy. See
//! [`write`](mod@write).
//!
//! ```no_run
//! # fn run() -> tangled::Result<()> {
//!
//! let tangled = tangled::Tangled::builder()
//!     .write_policy(tangled::write::WritePolicy {
//!         on_exhausted: tangled::write::OnExhausted::Defer,
//!         ..tangled::write::WritePolicy::retrying(4)
//!     })
//!     .build();
//! # Ok(())
//! # }
//! ```
//!
//! ## Errors
//!
//! All calls return [`Result`]. The [`Error`] type tells you which XRPC method
//! failed and why. [`Error::is_not_found`], [`Error::is_transient`] and
//! [`Error::retry_after`] help you to decide what to do next.
//!
//! ## Features
//!
//! | Feature | What it adds |
//! | --- | --- |
//! | `oauth` | [`oauth`]: log in with atproto OAuth. |
//! | `loopback` | The loopback login of [`oauth`]. Also turns on `oauth`. |
//! | `events` | [`events`], the [`Events`] trait, and the log streams of [`pipelines`]. |
//! | `unstable` | Calls that are not done yet. They can panic. |
//!
//! ## Terms
//!
//! This documentation uses atproto terms. It does not explain them again. The
//! text below is from [atproto.com](https://atproto.com).
//!
//! - **DID**: "DIDs, or Decentralized IDentifiers, are universally-unique
//!   identifiers which represent data repos."
//!   ([glossary](https://atproto.com/guides/glossary#did-decentralized-id))
//! - **Handle**: "Handles are domain names which are used to identify data
//!   repos." ([glossary](https://atproto.com/guides/glossary#handle))
//! - **PDS**: "A PDS, or Personal Data Server, is a server that hosts a user."
//!   ([glossary](https://atproto.com/guides/glossary#pds-personal-data-server))
//! - **AppView**: "An AppView is an application in the Atmosphere."
//!   ([glossary](https://atproto.com/guides/glossary#app-view))
//! - **Record**: "A "record" is a JSON document inside a repo collection."
//!   ([glossary](https://atproto.com/guides/glossary#record))
//! - **Collection**: "The "collection" is a bucket of JSON records in a data
//!   repository." ([glossary](https://atproto.com/guides/glossary#collection))
//! - **NSID**: "NSIDs, or Namespaced IDentifiers, are an identifier format used
//!   in the Atmosphere to identify Lexicon schemas."
//!   ([glossary](https://atproto.com/guides/glossary#nsid-namespaced-id))
//! - **Record key**: "A record key (sometimes shortened to "rkey") is used to
//!   name and reference an individual record within the same collection of an
//!   atproto repository." ([spec](https://atproto.com/specs/record-key))
//! - **AT URI**: "The AT URI scheme (`at://`) makes it easy to reference
//!   individual records in a specific repository, identified by either DID or
//!   handle." ([spec](https://atproto.com/specs/at-uri-scheme))
//! - **CID**: "CIDs, or Content Identifiers, are cryptographic hashes of
//!   records." ([glossary](https://atproto.com/guides/glossary#cid-content-id))
//! - **Blob**: "Blobs are unstructured data stored inside a repo."
//!   ([glossary](https://atproto.com/guides/glossary#blob))
//! - **XRPC**: "XRPC is atproto's HTTP API."
//!   ([glossary](https://atproto.com/guides/glossary#xrpc))
//! - **Lexicon**: "Lexicon is a schema language."
//!   ([glossary](https://atproto.com/guides/glossary#lexicon))
//! - **App password**: "App Passwords are a mechanism to reduce security risks
//!   when logging in to third-party clients and web applications."
//!   ([spec](https://atproto.com/specs/xrpc#app-passwords))
//! - **Service auth**: "The current mechanism is to use short-lived JWTs signed
//!   by the account's atproto signing key."
//!   ([spec](https://atproto.com/specs/xrpc#inter-service-authentication-jwt))
//! - **OAuth**: "OAuth is the primary mechanism in atproto for clients to make
//!   authorized requests to PDS instances."
//!   ([spec](https://atproto.com/specs/oauth))
//!
//! These terms are Tangled terms:
//!
//! - **Knot**: a server that keeps the Git data and the records of a
//!   repository.
//! - **Ticket**: an issue or a pull request. Both use the
//!   `org.tangled.track.ticket` record.
//! - **Attestation**: a record in your PDS that says you wrote a record on a
//!   knot.
//! - **Spindle**: the CI server of a repository. The manifest of the
//!   repository names it as a `did:web`.
//! - **Pipeline**: the workflows that one event, for example a push, started
//!   on one commit, on the spindle.
//! - **Workflow**: a file in `.tangled/workflows/` with steps to run.

#![warn(missing_docs)]

mod api;
mod client;
mod page;
mod util;

pub mod auth;
pub mod did_web;
pub mod error;
#[cfg(feature = "events")]
pub mod events;
pub mod handler;
pub mod models;
#[cfg(feature = "oauth")]
pub mod oauth;
pub mod params;
pub mod resolve;
pub mod transport;
pub mod write;
pub mod xrpc;

use std::sync::{Arc, LazyLock, RwLock};

pub use api::{
    comments, current, issues, labels, patches, pipelines, pulls, repos, search, tickets, users,
};
pub use client::{DEFAULT_APPVIEW, Output, Tangled, TangledBuilder, base_url};
pub use error::{Error, Result};
pub use gix_hash::ObjectId;
pub use jacquard_common::types::cid::Cid;
pub use jacquard_common::types::string::{AtUri, Did, Handle, Nsid};
pub use lexicons;
pub use page::Page;
pub use resolve::RepoDid;

static INSTANCE: LazyLock<RwLock<Arc<Tangled>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Tangled::default())));

/// Sets the shared client, and returns it.
///
/// ```
/// let tangled = tangled::initialise(tangled::Tangled::default());
/// ```
pub fn initialise(tangled: Tangled) -> Arc<Tangled> {
    let tangled = Arc::new(tangled);
    let mut shared = INSTANCE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *shared = Arc::clone(&tangled);
    tangled
}

/// Returns the shared client.
///
/// If you did not call [`initialise`], this is a default client with no
/// account.
///
/// ```
/// let tangled = tangled::instance();
/// ```
pub fn instance() -> Arc<Tangled> {
    let shared = INSTANCE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(&shared)
}

/// A thing that you can receive events for.
///
/// [`Repo`](models::Repo) and [`Ticket`](models::Ticket) use this trait.
/// [`Issue`](models::Issue) and [`Pull`](models::Pull) dereference to
/// [`Ticket`](models::Ticket), so they also have it. Call
/// [`events`](Events::events) to get an [`events::Events`] builder. Then call
/// [`subscribe`](events::Events::subscribe) to get the stream.
///
/// # Example
///
/// ```no_run
/// use futures::TryStreamExt as _;
/// use tangled::Events as _;
/// # async fn run() -> tangled::Result<()> {
/// let tangled = tangled::instance();
/// let core = tangled.resolve_repo("tangled.org", "core").await?;
/// let repo = tangled.repo(core).get().send().await?;
/// let mut stream = repo
///     .events()
///     .collections([tangled::events::Collection::Ticket])
///     .subscribe()
///     .await?;
/// while let Some(event) = stream.try_next().await? {
///     println!("{event:?}");
/// }
/// # Ok(())
/// # }
/// ```
#[cfg(feature = "events")]
pub trait Events {
    /// Makes an event builder for this thing.
    fn events(&self) -> events::Events;
}
