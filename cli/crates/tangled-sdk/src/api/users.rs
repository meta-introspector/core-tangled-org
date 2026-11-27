//! The user API.
//!
//! This page shows all the calls on a user. Get a [`UserHandler`] with
//! [`Tangled::user`](crate::Tangled::user). It takes the DID of the user. To
//! find the DID from a handle, use
//! [`Tangled::resolve_user`](crate::Tangled::resolve_user).
//!
//! # Resolve
//!
//! Find the DID of a handle, then get the handler of that user.
//!
//! ```no_run
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let did = tangled
//!     .resolve_user("tangled.org")
//!     .await?;
//! let user = tangled.user(did);
//! println!("{}", user.did());
//! # Ok(())
//! # }
//! ```
//!
//! # Identity
//!
//! Get the handle and the PDS of the user.
//!
//! ```no_run
//! use tangled::users::UserHandler;
//!
//! # async fn run(user: UserHandler) -> tangled::Result<()> {
//! let identity = user
//!     .identity()
//!     .send()
//!     .await?;
//! println!("{} is on {}", identity.handle, identity.pds);
//! # Ok(())
//! # }
//! ```
//!
//! # Profile and activity
//!
//! Get the profile, the activity and the strings of the user. These return the
//! JSON of the appview, and need the `unstable` feature.
//!
//! ```no_run
//! # #[cfg(feature = "unstable")]
//! use tangled::users::UserHandler;
//!
//! # #[cfg(feature = "unstable")]
//! # async fn run(user: UserHandler) -> tangled::Result<()> {
//! let profile = user.profile().await?;
//! let activity = user.activity().await?;
//! println!(
//!     "{}: {}",
//!     profile["description"].as_str().unwrap_or(""),
//!     activity,
//! );
//! # Ok(())
//! # }
//! ```
//!
//! # Social graph
//!
//! Get the accounts that the user follows, the followers and the vouches. These
//! need the `unstable` feature.
//!
//! ```no_run
//! # #[cfg(feature = "unstable")]
//! use tangled::users::UserHandler;
//!
//! # #[cfg(feature = "unstable")]
//! # async fn run(user: UserHandler) -> tangled::Result<()> {
//! let follows = user.follows().await?;
//! let followers = user.followers().await?;
//! println!("follows: {follows}");
//! println!("followers: {followers}");
//! # Ok(())
//! # }
//! ```

use std::future::Future;

use crate::error::Result;
use crate::handler::{Handler, Request};
use crate::models::identity::Identity;

/// The scope of a [`UserHandler`]: one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    did: jacquard_common::types::string::Did,
}

impl User {
    pub(crate) fn new(did: jacquard_common::types::string::Did) -> Self {
        Self { did }
    }
}

/// A handler for an account.
///
/// Created with [`Tangled::user`](crate::Tangled::user).
pub type UserHandler = Handler<User>;

impl Handler<User> {
    /// Returns the DID of the account.
    pub fn did(&self) -> &jacquard_common::types::string::Did {
        &self.scope.did
    }

    /// Gets the identity of the account: the DID, the handle, the PDS and the
    /// signing key. The resolver of the client keeps the result.
    pub fn identity(&self) -> IdentityRequest {
        IdentityRequest {
            handler: self.clone(),
        }
    }

    /// TODO
    #[cfg(feature = "unstable")]
    #[expect(clippy::todo)]
    pub async fn profile(&self) -> Result<serde_json::Value> {
        todo!("org.tangled.actor.getProfile")
    }

    /// TODO
    #[cfg(feature = "unstable")]
    #[expect(clippy::todo)]
    pub async fn activity(&self) -> Result<serde_json::Value> {
        todo!("org.tangled.actor.getProfileActivity")
    }

    /// TODO
    #[cfg(feature = "unstable")]
    #[expect(clippy::todo)]
    pub async fn strings(&self) -> Result<serde_json::Value> {
        todo!("org.tangled.string.listStrings")
    }

    /// TODO
    #[cfg(feature = "unstable")]
    #[expect(clippy::todo)]
    pub async fn follows(&self) -> Result<serde_json::Value> {
        todo!("org.tangled.graph.listFollows")
    }

    /// TODO
    #[cfg(feature = "unstable")]
    #[expect(clippy::todo)]
    pub async fn followers(&self) -> Result<serde_json::Value> {
        todo!("org.tangled.graph.listFollowsBy")
    }

    /// TODO
    #[cfg(feature = "unstable")]
    #[expect(clippy::todo)]
    pub async fn vouches(&self) -> Result<serde_json::Value> {
        todo!("org.tangled.graph.listNetworkVouches")
    }
}

/// A request that gets the identity of an account. Get it from
/// [`UserHandler::identity`](UserHandler#method.identity).
#[must_use]
#[derive(Clone, Debug)]
pub struct IdentityRequest {
    handler: UserHandler,
}

impl IdentityRequest {
    /// Sends the request.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`](crate::Error::NotFound) if the account does
    /// not exist.
    pub async fn send(self) -> Result<Identity> {
        self.handler
            .client
            .resolver()
            .lookup_user(&self.handler.scope.did)
            .await
    }
}

impl Request for IdentityRequest {
    type Output = Identity;

    fn send(self) -> impl Future<Output = Result<Identity>> + Send {
        IdentityRequest::send(self)
    }
}
