//! The API for the account of the client.

use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::xrpc::{GetSession, SessionInfo};

/// The handler for the account of the client.
///
/// Created with [`Tangled::current`].
///
/// ```no_run
/// # async fn run(tangled: tangled::Tangled) -> tangled::Result<()> {
/// let me = tangled.current().user().await?;
/// println!("logged in as {} ({})", me.handle, me.did);
/// # Ok(())
/// # }
/// ```
pub struct CurrentAuthHandler<'t> {
    client: &'t Tangled,
}

impl<'t> CurrentAuthHandler<'t> {
    pub(crate) fn new(client: &'t Tangled) -> Self {
        Self { client }
    }

    /// Gets the DID and the handle of the account from its PDS.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unauthenticated`] if the client has no account.
    pub async fn user(&self) -> Result<SessionInfo> {
        self.client.pds_xrpc(&GetSession).await
    }

    /// Returns the DID of the account, with no request.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unauthenticated`] if the client has no account.
    pub fn did(&self) -> Result<jacquard_common::types::string::Did> {
        self.client.did().cloned().ok_or(Error::Unauthenticated)
    }

    /// Returns the URL of the PDS of the account.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unauthenticated`] if the client has no account.
    pub async fn pds(&self) -> Result<String> {
        Ok(self.client.credentials()?.pds().await)
    }
}
