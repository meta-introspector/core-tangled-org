//! The user API.
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance();
//! let did = tangled.resolve_user("tangled.org").await?;
//!
//! let identity = tangled.user(did).identity().send().await?;
//! println!("{} is on {}", identity.handle, identity.pds);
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
