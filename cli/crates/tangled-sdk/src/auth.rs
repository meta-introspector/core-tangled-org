//! Log in, and keep the session.
//!
//! A write call needs an account. A client has one account, or none. There
//! are two kinds of [`Session`]:
//!
//! - A password session. Log in with [`Tangled::login`].
//! - An atproto OAuth session. Log in with [`Tangled::oauth`]. It needs the
//!   `oauth` feature.
//!
//! A login returns a new client that uses the session. The client that you
//! called it on does not change:
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//! let tangled = tangled::instance()
//!     .login("alice.example.com", "app-password")
//!     .send()
//!     .await?;
//!
//! let me = tangled.current().user().await?;
//! println!("logged in as {}", me.handle);
//!
//! // To make it the shared client:
//! tangled::initialise(tangled);
//! # Ok(())
//! # }
//! ```
//!
//! The SDK refreshes the access token before it expires, and again if the PDS
//! says that it expired. One refresh runs at a time. A request that waits for
//! a refresh uses the new tokens, and does not refresh again. All the clones
//! of a client share the session. [`Tangled::session`] returns the session
//! now, with the newest tokens.
//!
//! The SDK writes the session to the [`SessionStore`] of the client after a
//! login and after each refresh. The default store keeps sessions in memory.
//! To keep a session after the program stops, give a store that writes to a
//! file or a keychain:
//!
//! ```no_run
//! # async fn run(store: impl tangled::auth::SessionStore, did: tangled::Did) -> tangled::Result<()> {
//! let tangled = tangled::Tangled::builder().session_store(store).build();
//!
//! // Later: get the session back from the store.
//! if let Some(tangled) = tangled.restore(&did).await? {
//!     let me = tangled.current().user().await?;
//! }
//! # Ok(())
//! # }
//! ```

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use secrecy::ExposeSecret as _;
use serde::Deserialize as _;

use crate::client::{Output, Tangled, base_url};
use crate::error::{Error, Result};
use crate::xrpc::{CreateSession, DeleteSession, GetServiceAuth, RefreshSession, SessionTokens};

fn expose<S: serde::Serializer>(
    secret: &secrecy::SecretString,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(secret.expose_secret())
}

fn conceal<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<secrecy::SecretString, D::Error> {
    String::deserialize(deserializer).map(secrecy::SecretString::from)
}

/// An error from a [`SessionStore`].
pub type StoreError = Box<dyn std::error::Error + Send + Sync>;

/// Keeps sessions, as text, by key.
///
/// The client keeps password sessions under [`session_key`]. The OAuth flow
/// keeps its sessions under `oauth:<did>:<session id>`.
/// The values have secret tokens. Keep them in a safe place.
pub trait SessionStore: Send + Sync + 'static {
    /// Returns the value for `key`, or `None` if there is none.
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> futures::future::BoxFuture<'a, std::result::Result<Option<String>, StoreError>>;
    /// Sets the value for `key`.
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: String,
    ) -> futures::future::BoxFuture<'a, std::result::Result<(), StoreError>>;
    /// Removes the value for `key`.
    fn delete<'a>(
        &'a self,
        key: &'a str,
    ) -> futures::future::BoxFuture<'a, std::result::Result<(), StoreError>>;
}

/// A [`SessionStore`] that keeps sessions in memory only. This is the
/// default.
#[derive(Debug, Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl MemoryStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl SessionStore for MemoryStore {
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> futures::future::BoxFuture<'a, std::result::Result<Option<String>, StoreError>> {
        Box::pin(async move { Ok(self.lock().get(key).cloned()) })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: String,
    ) -> futures::future::BoxFuture<'a, std::result::Result<(), StoreError>> {
        Box::pin(async move {
            self.lock().insert(key.to_owned(), value);
            Ok(())
        })
    }

    fn delete<'a>(
        &'a self,
        key: &'a str,
    ) -> futures::future::BoxFuture<'a, std::result::Result<(), StoreError>> {
        Box::pin(async move {
            self.lock().remove(key);
            Ok(())
        })
    }
}

/// Returns the key of a password session in a [`SessionStore`].
///
/// ```
/// let did = tangled::Did::new_owned("did:plc:alice").unwrap();
/// assert_eq!(tangled::auth::session_key(&did), "password:did:plc:alice");
/// ```
pub fn session_key(did: &jacquard_common::types::string::Did) -> String {
    format!("password:{did}")
}

pub(crate) async fn persist(store: &dyn SessionStore, session: &PasswordSession) -> Result<()> {
    let key = session_key(&session.did);
    let text = serde_json::to_string(session)
        .map_err(|error| Error::decode("session.store", error.to_string()))?;
    store
        .set(&key, text)
        .await
        .map_err(|error| store_error(&key, error))
}

pub(crate) fn store_error(key: &str, error: StoreError) -> Error {
    Error::Auth {
        nsid: "session.store".into(),
        message: format!("{key}: {error}"),
    }
}

/// The account of a client. Get it with [`Tangled::session`].
///
/// ```no_run
/// # fn run(tangled: tangled::Tangled) {
/// match tangled.session() {
///     Some(tangled::auth::Session::Password(session)) => {
///         println!("{} until {:?}", session.handle, session.access_expires());
///     }
///     Some(_) => println!("an OAuth session"),
///     None => println!("no account"),
/// }
/// # }
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub enum Session {
    /// A password session.
    Password(PasswordSession),
    /// An atproto OAuth session.
    #[cfg(feature = "oauth")]
    OAuth(Arc<crate::oauth::OAuthSession>),
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password(session) => f.debug_tuple("Password").field(session).finish(),
            #[cfg(feature = "oauth")]
            Self::OAuth(_) => f.debug_tuple("OAuth").finish_non_exhaustive(),
        }
    }
}

/// The tokens and the identity of a password session.
///
/// You can serialize a session to keep it, and use it again later. The serialized
/// form has the tokens in plain text. Keep it in a safe place.
///
/// The [`Debug`](std::fmt::Debug) output does not show the tokens.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct PasswordSession {
    /// The DID of the account.
    pub did: jacquard_common::types::string::Did,
    /// The handle of the account.
    pub handle: String,
    /// The URL of the PDS of the account.
    pub pds: String,
    /// The access token.
    #[serde(serialize_with = "expose", deserialize_with = "conceal")]
    pub access_jwt: secrecy::SecretString,
    /// The refresh token.
    #[serde(serialize_with = "expose", deserialize_with = "conceal")]
    pub refresh_jwt: secrecy::SecretString,
}

impl fmt::Debug for PasswordSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordSession")
            .field("did", &self.did)
            .field("handle", &self.handle)
            .field("pds", &self.pds)
            .finish_non_exhaustive()
    }
}

impl PasswordSession {
    fn from_tokens(pds: String, tokens: SessionTokens) -> Self {
        Self {
            did: tokens.did,
            handle: tokens.handle,
            pds,
            access_jwt: secrecy::SecretString::from(tokens.access_jwt),
            refresh_jwt: secrecy::SecretString::from(tokens.refresh_jwt),
        }
    }

    /// Returns the time when the access token expires, if the SDK can read it.
    pub fn access_expires(&self) -> Option<SystemTime> {
        expiry_of(self.access_jwt.expose_secret())
    }
}

pub(crate) fn expiry_of(jwt: &str) -> Option<SystemTime> {
    #[derive(serde::Deserialize)]
    struct Claims {
        exp: u64,
    }
    let payload = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let claims: Claims = serde_json::from_slice(&bytes).ok()?;
    UNIX_EPOCH.checked_add(Duration::from_secs(claims.exp))
}

const REFRESH_MARGIN: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct State {
    session: PasswordSession,
    refreshed: bool,
}

pub(crate) struct PasswordAuth {
    did: jacquard_common::types::string::Did,
    state: Mutex<State>,
    refreshing: futures::lock::Mutex<()>,
    store: Arc<dyn SessionStore>,
}

impl fmt::Debug for PasswordAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordAuth")
            .field("did", &self.did)
            .finish_non_exhaustive()
    }
}

impl PasswordAuth {
    pub(crate) fn new(session: PasswordSession, store: Arc<dyn SessionStore>) -> Self {
        Self {
            did: session.did.clone(),
            state: Mutex::new(State {
                session,
                refreshed: false,
            }),
            refreshing: futures::lock::Mutex::new(()),
            store,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn session(&self) -> PasswordSession {
        self.lock().session.clone()
    }

    pub(crate) fn did_ref(&self) -> &jacquard_common::types::string::Did {
        &self.did
    }

    pub(crate) fn pds(&self) -> String {
        self.lock().session.pds.clone()
    }

    pub(crate) fn was_refreshed(&self) -> bool {
        self.lock().refreshed
    }

    fn replace(&self, session: PasswordSession) {
        let mut state = self.lock();
        state.session = session;
        state.refreshed = true;
    }

    fn access(&self) -> (String, secrecy::SecretString) {
        let state = self.lock();
        (state.session.pds.clone(), state.session.access_jwt.clone())
    }

    fn is_current(&self, access: &secrecy::SecretString) -> bool {
        self.lock().session.access_jwt.expose_secret() == access.expose_secret()
    }

    fn expires_soon(&self) -> bool {
        self.lock()
            .session
            .access_expires()
            .is_some_and(|at| at <= SystemTime::now() + REFRESH_MARGIN)
    }
}

/// The account of a client.
pub(crate) enum Credentials {
    Password(Box<PasswordAuth>),
    #[cfg(feature = "oauth")]
    OAuth(Box<crate::oauth::OAuthAccount>),
}

impl Credentials {
    pub(crate) fn did(&self) -> &jacquard_common::types::string::Did {
        match self {
            Self::Password(auth) => auth.did_ref(),
            #[cfg(feature = "oauth")]
            Self::OAuth(account) => account.did(),
        }
    }

    pub(crate) async fn pds(&self) -> String {
        match self {
            Self::Password(auth) => auth.pds(),
            #[cfg(feature = "oauth")]
            Self::OAuth(account) => account.pds().await,
        }
    }

    pub(crate) async fn call<R>(&self, client: &Tangled, request: &R) -> Result<Output<R>>
    where
        R: jacquard_common::xrpc::XrpcRequest + serde::Serialize + Clone + Send + Sync,
        R::Response: Send + Sync,
        Output<R>: serde::de::DeserializeOwned,
    {
        match self {
            Self::Password(auth) => client.password_call(auth, request).await,
            #[cfg(feature = "oauth")]
            Self::OAuth(account) => account.call(request).await,
        }
    }

    pub(crate) async fn service_token(
        &self,
        client: &Tangled,
        aud: &str,
        lxm: &str,
    ) -> Result<String> {
        self.service_token_until(client, aud, lxm, None).await
    }

    pub(crate) async fn service_token_until(
        &self,
        client: &Tangled,
        aud: &str,
        lxm: &str,
        exp: Option<i64>,
    ) -> Result<String> {
        let request = GetServiceAuth {
            aud: aud.to_owned(),
            lxm: lxm.to_owned(),
            exp,
        };
        self.call(client, &request).await.map(|out| out.token)
    }
}

/// A builder for a password login. Get it from [`Tangled::login`].
#[must_use]
pub struct LoginBuilder {
    client: Tangled,
    identifier: String,
    password: secrecy::SecretString,
    auth_factor: Option<String>,
    pds: Option<String>,
}

impl LoginBuilder {
    /// Sets the code from the email, if the PDS asks for a second factor.
    pub fn auth_factor(mut self, code: impl Into<String>) -> Self {
        self.auth_factor = Some(code.into());
        self
    }

    /// Sets the URL of the PDS. If you do not set it, the SDK finds the PDS
    /// from the identifier.
    pub fn pds(mut self, pds: impl Into<String>) -> Self {
        self.pds = Some(pds.into());
        self
    }

    /// Logs in, and returns a copy of the client that uses the new session.
    ///
    /// The SDK writes the session to the [`SessionStore`] of the client.
    ///
    /// # Errors
    ///
    /// - [`Error::NotFound`] if the SDK cannot resolve the identifier.
    /// - [`Error::Xrpc`] if the PDS does not accept the login. The code is
    ///   `AuthFactorTokenRequired` if the PDS needs a second factor.
    /// - [`Error::Auth`] if the session store fails.
    pub async fn send(self) -> Result<Tangled> {
        let identifier = self.identifier.trim().trim_start_matches('@').to_owned();
        let pds = match &self.pds {
            Some(pds) => base_url(pds)?,
            None => {
                let did = self.client.resolve_user(&identifier).await?;
                base_url(&self.client.resolver().lookup_user(&did).await?.pds)?
            }
        };
        let tokens = self
            .client
            .xrpc_at(
                &pds,
                &CreateSession {
                    identifier,
                    password: self.password.expose_secret().to_owned(),
                    auth_factor_token: self.auth_factor,
                },
                &Default::default(),
            )
            .await?;
        let session = PasswordSession::from_tokens(pds, tokens);
        persist(self.client.session_store().as_ref(), &session).await?;
        Ok(self.client.with_password(session))
    }
}

/// # Password sessions
impl Tangled {
    /// Starts a password login.
    ///
    /// `identifier` is the handle, the DID or the email address of the
    /// account. Use an app password if you can.
    ///
    /// ```no_run
    /// # async fn run() -> tangled::Result<()> {
    /// let tangled = tangled::instance()
    ///     .login("alice.example.com", "app-password")
    ///     .send()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn login(
        &self,
        identifier: impl Into<String>,
        password: impl Into<String>,
    ) -> LoginBuilder {
        LoginBuilder {
            client: self.clone(),
            identifier: identifier.into(),
            password: secrecy::SecretString::from(password.into()),
            auth_factor: None,
            pds: None,
        }
    }

    /// Ends the session on the PDS, and removes it from the session store.
    ///
    /// For an OAuth session, this also revokes the tokens. Returns a copy of
    /// the client with no account.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unauthenticated`] if the client has no account.
    pub async fn logout(&self) -> Result<Tangled> {
        match self.credentials()? {
            Credentials::Password(auth) => {
                let PasswordSession {
                    pds, refresh_jwt, ..
                } = auth.session();
                let ended = match self
                    .xrpc_authed(&pds, &DeleteSession, refresh_jwt.expose_secret())
                    .await
                {
                    Ok(_) | Err(Error::Decode { .. }) => Ok(()),
                    Err(error) => Err(error),
                };
                let key = session_key(auth.did_ref());
                auth.store
                    .delete(&key)
                    .await
                    .map_err(|error| store_error(&key, error))?;
                ended?;
            }
            #[cfg(feature = "oauth")]
            Credentials::OAuth(account) => account.logout().await?,
        }
        Ok(self.without_auth())
    }

    async fn refresh_from(&self, auth: &PasswordAuth, stale: &secrecy::SecretString) -> Result<()> {
        let _single = auth.refreshing.lock().await;
        if !auth.is_current(stale) {
            return Ok(());
        }
        let PasswordSession {
            pds, refresh_jwt, ..
        } = auth.session();
        let tokens = self
            .xrpc_authed(&pds, &RefreshSession, refresh_jwt.expose_secret())
            .await?;
        let fresh = PasswordSession::from_tokens(pds, tokens);
        auth.replace(fresh.clone());
        persist(auth.store.as_ref(), &fresh).await
    }

    pub(crate) async fn password_call<R>(
        &self,
        auth: &PasswordAuth,
        request: &R,
    ) -> Result<Output<R>>
    where
        R: jacquard_common::xrpc::XrpcRequest + serde::Serialize,
        Output<R>: serde::de::DeserializeOwned,
    {
        if auth.expires_soon() {
            let (_, stale) = auth.access();
            self.refresh_from(auth, &stale).await?;
        }
        let (pds, access) = auth.access();
        match self
            .xrpc_authed(&pds, request, access.expose_secret())
            .await
        {
            Err(error) if error.is_expired_token() => {
                self.refresh_from(auth, &access).await?;
                let (pds, access) = auth.access();
                self.xrpc_authed(&pds, request, access.expose_secret())
                    .await
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(claims: &str) -> String {
        format!("e30.{}.sig", URL_SAFE_NO_PAD.encode(claims))
    }

    #[test]
    fn reads_the_expiry_of_a_jwt() {
        let at = expiry_of(&jwt(r#"{"exp":1700000000,"sub":"did:plc:x"}"#)).unwrap();
        assert_eq!(at, UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        assert!(expiry_of("not-a-jwt").is_none());
        assert!(expiry_of(&jwt(r#"{"sub":"no exp"}"#)).is_none());
    }

    #[test]
    fn session_round_trips_and_hides_tokens_in_debug() {
        let session = PasswordSession {
            did: jacquard_common::types::string::Did::new_owned("did:plc:x").unwrap(),
            handle: "x.test".into(),
            pds: "https://pds.test".into(),
            access_jwt: secrecy::SecretString::from("access-secret".to_owned()),
            refresh_jwt: secrecy::SecretString::from("refresh-secret".to_owned()),
        };
        assert!(!format!("{session:?}").contains("secret"));
        let json = serde_json::to_string(&session).unwrap();
        let back: PasswordSession = serde_json::from_str(&json).unwrap();
        assert_eq!(back.access_jwt.expose_secret(), "access-secret");
        assert_eq!(back.refresh_jwt.expose_secret(), "refresh-secret");
    }
}
