//! The handler type and the request trait.
//!
//! All handlers are a [`Handler`] with a different scope. A scope only has
//! the address of the thing, for example the DID of a repository. A handler
//! has a clone of the client, so it uses the same session, resolver and write
//! policy. To make a handler is free: it does not send a request.
//!
//! Each call of a handler returns a request builder. Set the optional
//! parameters, then call `send()`:
//!
//! ```no_run
//! # async fn run(tangled: tangled::Tangled, core: tangled::RepoDid) -> tangled::Result<()> {
//! let issues = tangled.repo(core).issues();
//!
//! let issue = issues.read(42).send().await?;
//! let page = issues.list().per_page(10).send().await?;
//! # Ok(())
//! # }
//! ```
//!
//! All request builders also have the [`Request`] trait. Use it to write code
//! that takes any request:
//!
//! ```no_run
//! use tangled::handler::Request;
//!
//! async fn twice<R: Request + Clone>(request: R) -> tangled::Result<R::Output> {
//!     match request.clone().send().await {
//!         Ok(output) => Ok(output),
//!         Err(error) if error.is_transient() => request.send().await,
//!         Err(error) => Err(error),
//!     }
//! }
//! ```

use std::fmt;
use std::future::Future;

use futures::future::BoxFuture;

use crate::client::Tangled;
use crate::error::Result;

/// A handler for one part of the API. See the [module](self) documentation.
#[derive(Clone)]
pub struct Handler<S> {
    pub(crate) client: Tangled,
    pub(crate) scope: S,
}

impl<S: fmt::Debug> fmt::Debug for Handler<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handler")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<S> Handler<S> {
    pub(crate) fn new(client: Tangled, scope: S) -> Self {
        Self { client, scope }
    }

    pub(crate) fn with<T>(&self, scope: T) -> Handler<T> {
        Handler {
            client: self.client.clone(),
            scope,
        }
    }

    /// Returns the client of the handler.
    pub fn client(&self) -> &Tangled {
        &self.client
    }
}

/// A request that you can send.
///
/// All request builders of the SDK have this trait. The builders also have
/// an inherent `send()`, so you do not need to import this trait to send a
/// request.
pub trait Request: Send + Sized {
    /// The type that the request returns.
    type Output;

    /// Sends the request.
    fn send(self) -> impl Future<Output = Result<Self::Output>> + Send;
}

mod sealed {
    pub trait Sealed {}
}

pub(crate) use sealed::Sealed;

/// A scope that has items that you can read by a key.
///
/// [`Handler::read`] works for all of these scopes.
pub trait Collection: Sealed + Clone + Send + Sync + 'static {
    /// The key of an item, for example a record key.
    type Key: Clone + Send + Sync + 'static;
    /// The type of an item.
    type Item: Send + 'static;

    #[doc(hidden)]
    fn read<'a>(
        handler: &'a Handler<Self>,
        key: &'a Self::Key,
    ) -> BoxFuture<'a, Result<Self::Item>>;
}

/// A [`Collection`] whose items you can delete.
///
/// [`Handler::delete`] works for all of these scopes.
pub trait Deletable: Collection {
    #[doc(hidden)]
    fn delete<'a>(handler: &'a Handler<Self>, key: &'a Self::Key) -> BoxFuture<'a, Result<()>>;
}

impl<C: Collection> Handler<C> {
    /// Reads one item.
    pub fn read(&self, key: impl Into<C::Key>) -> ReadRequest<C> {
        ReadRequest {
            handler: self.clone(),
            key: key.into(),
        }
    }
}

impl<C: Deletable> Handler<C> {
    /// Deletes one item.
    ///
    /// This needs an account. The SDK reads the record from the knot first, so
    /// that it deletes the record that it read.
    pub fn delete(&self, key: impl Into<C::Key>) -> DeleteRequest<C> {
        DeleteRequest {
            handler: self.clone(),
            key: key.into(),
        }
    }
}

/// A request that reads one item. Get it from [`Handler::read`].
#[must_use]
#[derive(Clone)]
pub struct ReadRequest<C: Collection> {
    handler: Handler<C>,
    key: C::Key,
}

impl<C: Collection> ReadRequest<C> {
    /// Sends the request.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotFound`](crate::Error::NotFound) if the item does not
    /// exist.
    pub async fn send(self) -> Result<C::Item> {
        C::read(&self.handler, &self.key).await
    }
}

impl<C: Collection> Request for ReadRequest<C> {
    type Output = C::Item;

    async fn send(self) -> Result<C::Item> {
        C::read(&self.handler, &self.key).await
    }
}

/// A request that deletes one item. Get it from [`Handler::delete`].
#[must_use]
#[derive(Clone)]
pub struct DeleteRequest<C: Deletable> {
    handler: Handler<C>,
    key: C::Key,
}

impl<C: Deletable> DeleteRequest<C> {
    /// Sends the request.
    ///
    /// # Errors
    ///
    /// - [`Error::Unauthenticated`](crate::Error::Unauthenticated) if the
    ///   client has no account.
    /// - [`Error::NotFound`](crate::Error::NotFound) if the item does not
    ///   exist.
    pub async fn send(self) -> Result<()> {
        C::delete(&self.handler, &self.key).await
    }
}

impl<C: Deletable> Request for DeleteRequest<C> {
    type Output = ();

    async fn send(self) -> Result<()> {
        C::delete(&self.handler, &self.key).await
    }
}

macro_rules! request {
    ($builder:ident, $state:ident, $output:ty) => {
        impl<S: $state::IsComplete> $builder<S> {
            /// Sends the request.
            pub async fn send(self) -> $crate::Result<$output> {
                self.finish().run().await
            }
        }

        impl<S: $state::IsComplete> $crate::handler::Request for $builder<S> {
            type Output = $output;

            async fn send(self) -> $crate::Result<$output> {
                self.finish().run().await
            }
        }
    };
}

pub(crate) use request;
