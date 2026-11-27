//! The API for the account of the client.
//!
//! This page shows all the calls on the account that the client is logged in
//! with. Get a [`CurrentAuthHandler`] with [`Tangled::current`]. All calls need
//! an account (see [`auth`](crate::auth)).
//!
//! # Account
//!
//! Get the DID, the handle and the PDS of the account.
//!
//! ```no_run
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let me = tangled
//!     .current()
//!     .user()
//!     .await?;
//! let pds = tangled.current().pds().await?;
//! println!("{} ({}) on {pds}", me.handle, me.did);
//! # Ok(())
//! # }
//! ```
//!
//! # Service auth tokens
//!
//! Get a short-lived token that lets one service act for the account on one
//! method. Services accept a token for at most
//! [`MAX_SERVICE_AUTH_LIFETIME`].
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use tangled::{Tangled, did_web};
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let token = tangled
//!     .current()
//!     .service_auth_token()
//!     .audience(did_web::from_host("knot.example.com")?)
//!     .method("org.tangled.repo.mintToken".parse().expect("a valid nsid"))
//!     .expires_in(Duration::from_secs(60))
//!     .send()
//!     .await?;
//! println!("for {} until {:?}", token.audience, token.expires);
//! # Ok(())
//! # }
//! ```
//!
//! # Push tokens
//!
//! Get a token that lets git push over HTTP to a knot. Give the host that git
//! pushes to. A git credential helper gives the token to git as the password.
//!
//! ```no_run
//! use secrecy::ExposeSecret as _;
//! use tangled::Tangled;
//!
//! # async fn run(tangled: Tangled) -> tangled::Result<()> {
//! let token = tangled
//!     .current()
//!     .push_token("knot1.tangled.sh")
//!     .send()
//!     .await?;
//! println!("username=x-tangled-token");
//! println!("password={}", token.token.expose_secret());
//! # Ok(())
//! # }
//! ```

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::client::Tangled;
use crate::error::{Error, Result};
use crate::xrpc::{GetSession, SessionInfo};

/// The longest life of a service auth token that services accept.
pub const MAX_SERVICE_AUTH_LIFETIME: Duration = Duration::from_secs(300);

const PROXIED_PUSHES: [(&str, &str); 1] = [("did:web:tangled.org", "did:web:knot1.tangled.sh")];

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

    /// Gets a short-lived service auth token from the PDS of the account.
    ///
    /// The token lets one service, the audience, act for the account on one
    /// method. Services accept a token for at most
    /// [`MAX_SERVICE_AUTH_LIFETIME`]. An OAuth session needs an `rpc:` scope
    /// for the method and the audience.
    ///
    /// ```no_run
    /// # async fn run(tangled: tangled::Tangled) -> tangled::Result<()> {
    /// let token = tangled
    ///     .current()
    ///     .service_auth_token()
    ///     .audience(tangled::did_web::from_host("knot.example.com")?)
    ///     .method("org.tangled.git.receivePack".parse().expect("a valid nsid"))
    ///     .expires_in(std::time::Duration::from_secs(120))
    ///     .send()
    ///     .await?;
    /// println!("valid until {:?}", token.expires);
    /// # Ok(())
    /// # }
    /// ```
    pub fn service_auth_token(&self) -> ServiceAuthTokenBuilder {
        ServiceAuth::builder(self.client.clone())
    }

    /// Gets a service auth token that lets git push over HTTP.
    ///
    /// `host` is the host that git pushes to: the host name of a knot, or its
    /// URL. The token is for that knot and the method
    /// `org.tangled.git.receivePack`, and lasts
    /// [`MAX_SERVICE_AUTH_LIFETIME`] if you do not set
    /// [`expires_in`](PushTokenBuilder::expires_in).
    ///
    /// The website `tangled.org` sends pushes on to `knot1.tangled.sh`, so a
    /// token for `tangled.org` is for `knot1.tangled.sh`.
    ///
    /// ```no_run
    /// # async fn run(tangled: tangled::Tangled) -> tangled::Result<()> {
    /// let token = tangled.current().push_token("knot1.tangled.sh").send().await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn push_token(&self, host: impl Into<String>) -> PushTokenBuilder {
        PushToken::builder(self.client.clone(), host.into())
    }
}

/// A short-lived service auth token. Get it from
/// [`CurrentAuthHandler::service_auth_token`] or
/// [`CurrentAuthHandler::push_token`].
///
/// Send the token as `Authorization: Bearer <token>`. The
/// [`Debug`](std::fmt::Debug) output does not show the token.
#[derive(Clone)]
pub struct ServiceAuthToken {
    /// The token: a JWT that the PDS of the account signed.
    pub token: secrecy::SecretString,
    /// The DID of the service that accepts the token.
    pub audience: jacquard_common::types::string::Did,
    /// The NSID of the method that the token is for.
    pub method: jacquard_common::types::string::Nsid,
    /// The time when the token expires, if the SDK can read it.
    pub expires: Option<SystemTime>,
}

impl std::fmt::Debug for ServiceAuthToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceAuthToken")
            .field("audience", &self.audience)
            .field("method", &self.method)
            .field("expires", &self.expires)
            .finish_non_exhaustive()
    }
}

/// A request for a service auth token. Get it from
/// [`CurrentAuthHandler::service_auth_token`].
#[derive(bon::Builder)]
#[builder(
    builder_type(name = ServiceAuthTokenBuilder, vis = "pub", doc {
        /// A builder for a service auth token. Set the audience and the
        /// method, then call `send()`.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct ServiceAuth {
    #[builder(start_fn)]
    client: Tangled,
    /// Sets the DID of the service that accepts the token.
    audience: jacquard_common::types::string::Did,
    /// Sets the NSID of the method that the token is for.
    method: jacquard_common::types::string::Nsid,
    /// Sets how long the token lasts, at most
    /// [`MAX_SERVICE_AUTH_LIFETIME`]. The default is the default of the PDS.
    expires_in: Option<Duration>,
}

impl ServiceAuth {
    async fn run(self) -> Result<ServiceAuthToken> {
        let exp = self.expires_in.map(expiry).transpose()?;
        let token = self
            .client
            .credentials()?
            .service_token_until(
                &self.client,
                self.audience.as_str(),
                self.method.as_str(),
                exp,
            )
            .await?;
        Ok(ServiceAuthToken {
            expires: crate::auth::expiry_of(&token),
            token: secrecy::SecretString::from(token),
            audience: self.audience,
            method: self.method,
        })
    }
}

crate::handler::request!(
    ServiceAuthTokenBuilder,
    service_auth_token_builder,
    ServiceAuthToken
);

/// A request for a token that lets git push over HTTP. Get it from
/// [`CurrentAuthHandler::push_token`].
#[derive(bon::Builder)]
#[builder(
    builder_type(vis = "pub", doc {
        /// A builder for a push token. Call `send()` to get the token.
    }),
    derive(Clone),
    finish_fn(name = finish, vis = ""),
    start_fn(vis = "pub(crate)"),
    state_mod(vis = "pub"),
)]
pub(crate) struct PushToken {
    #[builder(start_fn)]
    client: Tangled,
    #[builder(start_fn)]
    host: String,
    /// Sets how long the token lasts, at most
    /// [`MAX_SERVICE_AUTH_LIFETIME`]. The default is
    /// [`MAX_SERVICE_AUTH_LIFETIME`].
    expires_in: Option<Duration>,
}

impl PushToken {
    async fn run(self) -> Result<ServiceAuthToken> {
        let mut audience = crate::did_web::from_host(&self.host)?;
        if let Some((_, knot)) = PROXIED_PUSHES
            .iter()
            .find(|(host, _)| *host == audience.as_str())
        {
            audience = jacquard_common::types::string::Did::new_static(knot)
                .map_err(|_| Error::invalid("knot did", *knot))?;
        }
        let method = jacquard_common::types::string::Nsid::new_static(crate::write::RECEIVE_PACK)
            .map_err(|_| Error::invalid("nsid", crate::write::RECEIVE_PACK))?;
        ServiceAuth::builder(self.client)
            .audience(audience)
            .method(method)
            .expires_in(self.expires_in.unwrap_or(MAX_SERVICE_AUTH_LIFETIME))
            .finish()
            .run()
            .await
    }
}

crate::handler::request!(PushTokenBuilder, push_token_builder, ServiceAuthToken);

fn expiry(expires_in: Duration) -> Result<i64> {
    let invalid = || Error::invalid("service auth lifetime", format!("{expires_in:?}"));
    if expires_in.is_zero() || expires_in > MAX_SERVICE_AUTH_LIFETIME {
        return Err(invalid());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from((now + expires_in).as_secs()).map_err(|_| invalid())
}
