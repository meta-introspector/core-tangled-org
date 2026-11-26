//! Log in with atproto OAuth.
//!
//! This module needs the `oauth` feature. The loopback login needs the
//! `loopback` feature.
//!
//! The SDK uses [`jacquard_oauth`] for the OAuth flow. Start the flow from any
//! client, also from the default instance, with [`Tangled::oauth`]:
//!
//! ```no_run
//! # async fn run() -> tangled::Result<()> {
//!
//! let flow = tangled::instance().oauth(tangled::oauth::OAuthConfig::loopback("atproto transition:generic"))?;
//!
//! let url = flow.authorize("alice.example.com").await?;
//! println!("open {url}");
//! // Your redirect handler gets the callback parameters. Give them to
//! // `flow.callback(params)` to get a client that uses the session.
//! # Ok(())
//! # }
//! ```
//!
//! With the `loopback` feature, the SDK can also run the redirect server for
//! you:
//!
//! ```ignore
//! let tangled = tangled::instance()
//!     .oauth(OAuthConfig::loopback("atproto transition:generic"))?
//!     .loopback("alice.example.com")
//!     .on_url(|url| println!("open {url}"))
//!     .send()
//!     .await?;
//! ```
//!
//! The SDK keeps sessions in the [`SessionStore`] of the client, or in the
//! store of the [`OAuthConfig`]. To keep a session after the program stops,
//! give a store that writes to a file or a keychain, and use
//! [`OAuthFlow::restore`] later.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
#[cfg(feature = "loopback")]
use std::time::Duration;

use jacquard_common::xrpc::XrpcClient as _;

pub use jacquard_oauth;

use crate::client::{Output, Tangled};
use crate::error::{Error, Result};
use crate::transport::Http;

/// The resolver that the OAuth flow uses.
pub type Resolver = jacquard_identity::JacquardResolver<Http>;

/// An atproto OAuth session.
pub type OAuthSession = jacquard_oauth::client::OAuthSession<Resolver, Store>;

/// The jacquard OAuth client that an [`OAuthFlow`] uses.
pub type OAuthClient = jacquard_oauth::client::OAuthClient<Resolver, Store>;

/// The default PLC directory.
pub const DEFAULT_PLC: &str = "https://plc.directory";

pub use crate::auth::{MemoryStore, SessionStore, StoreError};

/// Returns the key that a session has in a [`SessionStore`].
pub fn session_key(did: &str, session_id: &str) -> String {
    format!("oauth:{did}:{session_id}")
}

/// The jacquard auth store of the SDK. It keeps sessions in a
/// [`SessionStore`], and the pending requests in memory.
pub struct Store {
    sessions: Arc<dyn SessionStore>,
    requests: Mutex<HashMap<String, jacquard_oauth::session::AuthRequestData>>,
}

impl Store {
    /// Makes a store over a [`SessionStore`].
    pub fn new(sessions: Arc<dyn SessionStore>) -> Self {
        Self {
            sessions,
            requests: Mutex::new(HashMap::new()),
        }
    }

    fn requests(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<String, jacquard_oauth::session::AuthRequestData>> {
        self.requests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn store_error(error: StoreError) -> jacquard_common::session::SessionStoreError {
    jacquard_common::session::SessionStoreError::Other(error.to_string().into())
}

impl jacquard_oauth::authstore::ClientAuthStore for Store {
    async fn get_session<D: jacquard_common::BosStr + Send + Sync>(
        &self,
        did: &jacquard_common::types::string::Did<D>,
        session_id: &str,
    ) -> std::result::Result<
        Option<jacquard_oauth::session::ClientSessionData>,
        jacquard_common::session::SessionStoreError,
    > {
        let Some(value) = self
            .sessions
            .get(&session_key(did.as_str(), session_id))
            .await
            .map_err(store_error)?
        else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_str(&value)?))
    }

    async fn upsert_session(
        &self,
        session: jacquard_oauth::session::ClientSessionData,
    ) -> std::result::Result<(), jacquard_common::session::SessionStoreError> {
        let key = session_key(session.account_did.as_str(), session.session_id.as_str());
        self.sessions
            .set(&key, serde_json::to_string(&session)?)
            .await
            .map_err(store_error)
    }

    async fn delete_session<D: jacquard_common::BosStr + Send + Sync>(
        &self,
        did: &jacquard_common::types::string::Did<D>,
        session_id: &str,
    ) -> std::result::Result<(), jacquard_common::session::SessionStoreError> {
        self.sessions
            .delete(&session_key(did.as_str(), session_id))
            .await
            .map_err(store_error)
    }

    async fn get_auth_req_info(
        &self,
        state: &str,
    ) -> std::result::Result<
        Option<jacquard_oauth::session::AuthRequestData>,
        jacquard_common::session::SessionStoreError,
    > {
        Ok(self.requests().get(state).cloned())
    }

    async fn save_auth_req_info(
        &self,
        auth_req_info: &jacquard_oauth::session::AuthRequestData,
    ) -> std::result::Result<(), jacquard_common::session::SessionStoreError> {
        self.requests()
            .insert(auth_req_info.state.to_string(), auth_req_info.clone());
        Ok(())
    }

    async fn delete_auth_req_info(
        &self,
        state: &str,
    ) -> std::result::Result<(), jacquard_common::session::SessionStoreError> {
        self.requests().remove(state);
        Ok(())
    }
}

/// The settings of an OAuth client.
#[derive(Clone)]
#[must_use]
pub struct OAuthConfig {
    client_id: Option<String>,
    redirect_uri: String,
    scopes: String,
    client_name: Option<String>,
    plc: String,
    store: Option<Arc<dyn SessionStore>>,
}

impl fmt::Debug for OAuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthConfig")
            .field("client_id", &self.client_id)
            .field("redirect_uri", &self.redirect_uri)
            .field("scopes", &self.scopes)
            .finish_non_exhaustive()
    }
}

impl OAuthConfig {
    /// A loopback client for a local program. The client has no metadata
    /// document. `scopes` is a space-separated list, for example
    /// `atproto transition:generic`.
    pub fn loopback(scopes: impl Into<String>) -> Self {
        Self {
            client_id: None,
            redirect_uri: "http://127.0.0.1/oauth/callback".to_owned(),
            scopes: scopes.into(),
            client_name: None,
            plc: DEFAULT_PLC.to_owned(),
            store: None,
        }
    }

    /// A client with a metadata document at `client_id`.
    pub fn new(
        client_id: impl Into<String>,
        redirect_uri: impl Into<String>,
        scopes: impl Into<String>,
    ) -> Self {
        Self {
            client_id: Some(client_id.into()),
            redirect_uri: redirect_uri.into(),
            scopes: scopes.into(),
            client_name: None,
            plc: DEFAULT_PLC.to_owned(),
            store: None,
        }
    }

    /// Sets the redirect URI.
    pub fn redirect_uri(mut self, redirect_uri: impl Into<String>) -> Self {
        self.redirect_uri = redirect_uri.into();
        self
    }

    /// Sets the name that the authorization server shows.
    pub fn client_name(mut self, name: impl Into<String>) -> Self {
        self.client_name = Some(name.into());
        self
    }

    /// Sets the PLC directory. The default is [`DEFAULT_PLC`].
    pub fn plc(mut self, plc: impl Into<String>) -> Self {
        self.plc = plc.into();
        self
    }

    /// Sets the store of the sessions. The default is the session store of
    /// the client.
    pub fn store(mut self, store: impl SessionStore) -> Self {
        self.store = Some(Arc::new(store));
        self
    }

    /// Sets a shared store of the sessions.
    pub fn shared_store(mut self, store: Arc<dyn SessionStore>) -> Self {
        self.store = Some(store);
        self
    }
}

fn uri(raw: &str) -> Result<jacquard_common::deps::fluent_uri::Uri<String>> {
    jacquard_common::deps::fluent_uri::Uri::parse(raw.to_owned())
        .map_err(|_| Error::invalid("url", raw))
}

fn oauth_error(nsid: &'static str, error: impl fmt::Display) -> Error {
    Error::Auth {
        nsid: nsid.into(),
        message: error.to_string(),
    }
}

/// An OAuth flow. Get it from [`Tangled::oauth`].
pub struct OAuthFlow {
    tangled: Tangled,
    config: OAuthConfig,
    client: OAuthClient,
}

impl OAuthFlow {
    fn client_for(tangled: &Tangled, config: &OAuthConfig, redirect: &str) -> Result<OAuthClient> {
        let scopes =
            jacquard_oauth::scopes::Scopes::new(jacquard_common::SmolStr::new(&config.scopes))
                .map_err(|error| Error::invalid("oauth scopes", format!("{error:?}")))?;
        let mut metadata = match &config.client_id {
            None => jacquard_oauth::atproto::AtprotoClientMetadata::new_localhost(
                Some(vec![uri(redirect)?]),
                Some(scopes),
            ),
            Some(client_id) => jacquard_oauth::atproto::AtprotoClientMetadata::new(
                vec![uri(redirect)?],
                uri(client_id)?,
                Some(scopes),
            ),
        };
        if let Some(name) = &config.client_name {
            metadata.client_name = Some(jacquard_common::SmolStr::new(name));
        }
        let options = jacquard_identity::resolver::ResolverOptions {
            plc_source: jacquard_identity::resolver::PlcSource::PlcDirectory {
                base: uri(&format!("{}/", config.plc.trim_end_matches('/')))?,
            },
            ..jacquard_identity::resolver::ResolverOptions::default()
        };
        let resolver = jacquard_identity::JacquardResolver::new(tangled.http.clone(), options);
        let store = config
            .store
            .as_ref()
            .map_or_else(|| Arc::clone(&tangled.sessions), Arc::clone);
        Ok(OAuthClient::new_from_resolver(
            Store::new(store),
            resolver,
            jacquard_oauth::session::ClientData {
                keyset: None,
                config: metadata,
            },
        ))
    }

    /// Returns the jacquard OAuth client of the flow.
    pub fn client(&self) -> &OAuthClient {
        &self.client
    }

    /// Starts the flow for a handle or a DID, and returns the URL that the
    /// user opens.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] if the authorization server does not start the
    /// flow.
    pub async fn authorize(&self, identifier: &str) -> Result<String> {
        let identifier = identifier.trim().trim_start_matches('@');
        self.client
            .start_auth(
                identifier,
                jacquard_oauth::types::AuthorizeOptions::<jacquard_common::SmolStr>::default(),
            )
            .await
            .map_err(|error| oauth_error("oauth.authorize", error))
    }

    /// Completes the flow with the parameters of the redirect, and returns a
    /// client that uses the new session.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] if the authorization server does not accept the
    /// callback.
    pub async fn callback(&self, params: jacquard_oauth::types::CallbackParams) -> Result<Tangled> {
        let session = self
            .client
            .callback(params)
            .await
            .map_err(|error| oauth_error("oauth.callback", error))?;
        Ok(self.tangled.with_oauth(session))
    }

    /// Restores a session from the store, and returns a client that uses it.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] if the store has no such session, or the
    /// session cannot be refreshed.
    pub async fn restore(
        &self,
        did: &jacquard_common::types::string::Did,
        session_id: &str,
    ) -> Result<Tangled> {
        let session = self
            .client
            .restore(did, session_id)
            .await
            .map_err(|error| oauth_error("oauth.restore", error))?;
        Ok(self.tangled.with_oauth(session))
    }

    /// Starts a loopback login. The SDK runs the redirect server on
    /// `127.0.0.1`.
    #[cfg(feature = "loopback")]
    pub fn loopback(&self, identifier: impl Into<String>) -> LoopbackBuilder<'_> {
        LoopbackBuilder {
            flow: self,
            identifier: identifier.into(),
            timeout: Duration::from_secs(300),
            on_url: None,
            success_page: None,
            failure_page: None,
        }
    }
}

#[cfg(feature = "loopback")]
type OnUrl<'f> = Box<dyn FnOnce(&str) + Send + 'f>;

/// A builder for a loopback login. Get it from [`OAuthFlow::loopback`].
#[cfg(feature = "loopback")]
#[must_use]
pub struct LoopbackBuilder<'f> {
    flow: &'f OAuthFlow,
    identifier: String,
    timeout: Duration,
    on_url: Option<OnUrl<'f>>,
    success_page: Option<std::borrow::Cow<'static, str>>,
    failure_page: Option<std::borrow::Cow<'static, str>>,
}

#[cfg(feature = "loopback")]
impl<'f> LoopbackBuilder<'f> {
    /// Sets how long the SDK waits for the user. The default is five minutes.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets the function that shows the authorization URL to the user.
    pub fn on_url(mut self, on_url: impl FnOnce(&str) + Send + 'f) -> Self {
        self.on_url = Some(Box::new(on_url));
        self
    }

    /// Sets the page that the browser shows when the login completes.
    pub fn success_page(mut self, page: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.success_page = Some(page.into());
        self
    }

    /// Sets the page that the browser shows when the login fails.
    pub fn failure_page(mut self, page: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.failure_page = Some(page.into());
        self
    }

    /// Runs the login, and returns a client that uses the new session.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] if the flow fails or the user does not log in
    /// before the timeout.
    pub async fn send(self) -> Result<Tangled> {
        use jacquard_oauth::loopback::{handle_localhost_callback, one_shot_server};

        let (address, callback) = one_shot_server("127.0.0.1:0")
            .await
            .map_err(|error| oauth_error("oauth.loopback", error))?;
        let redirect = format!("http://127.0.0.1:{}/oauth/callback", address.port());
        let client = OAuthFlow::client_for(&self.flow.tangled, &self.flow.config, &redirect)?;
        let identifier = self.identifier.trim().trim_start_matches('@');
        let url = client
            .start_auth(
                identifier,
                jacquard_oauth::types::AuthorizeOptions::<jacquard_common::SmolStr>::default(),
            )
            .await
            .map_err(|error| oauth_error("oauth.authorize", error))?;
        if let Some(on_url) = self.on_url {
            on_url(&url);
        }
        let defaults = jacquard_oauth::loopback::LoopbackConfig::default();
        let config = jacquard_oauth::loopback::LoopbackConfig {
            timeout_ms: u64::try_from(self.timeout.as_millis()).unwrap_or(u64::MAX),
            success_page: self.success_page.unwrap_or(defaults.success_page.clone()),
            failure_page: self.failure_page.unwrap_or(defaults.failure_page.clone()),
            ..defaults
        };
        let session = handle_localhost_callback(callback, &client, &config)
            .await
            .map_err(|error| oauth_error("oauth.callback", error))?;
        Ok(self.flow.tangled.with_oauth(session))
    }
}

/// # OAuth
impl Tangled {
    /// Starts an atproto OAuth flow with this client.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if the scopes or a URL in `config` is not
    /// valid.
    pub fn oauth(&self, config: OAuthConfig) -> Result<OAuthFlow> {
        let client = OAuthFlow::client_for(self, &config, &config.redirect_uri)?;
        Ok(OAuthFlow {
            tangled: self.without_auth(),
            config,
            client,
        })
    }
}

pub(crate) struct OAuthAccount {
    session: Arc<OAuthSession>,
    did: jacquard_common::types::string::Did,
}

impl OAuthAccount {
    pub(crate) fn new(session: OAuthSession) -> Self {
        let did = match session.data.try_read() {
            Ok(data) => data.account_did.clone(),
            Err(_) => futures::executor::block_on(session.data.read())
                .account_did
                .clone(),
        };
        Self {
            session: Arc::new(session),
            did,
        }
    }

    pub(crate) fn session(&self) -> Arc<OAuthSession> {
        Arc::clone(&self.session)
    }

    pub(crate) fn did(&self) -> &jacquard_common::types::string::Did {
        &self.did
    }

    pub(crate) async fn pds(&self) -> String {
        self.session
            .endpoint()
            .await
            .as_str()
            .trim_end_matches('/')
            .to_owned()
    }

    pub(crate) async fn logout(&self) -> Result<()> {
        self.session
            .logout()
            .await
            .map_err(|error| oauth_error("oauth.logout", error))
    }

    pub(crate) async fn call<R>(&self, request: &R) -> Result<Output<R>>
    where
        R: jacquard_common::xrpc::XrpcRequest + serde::Serialize + Clone + Send + Sync,
        R::Response: Send + Sync,
        Output<R>: serde::de::DeserializeOwned,
    {
        let response = self
            .session
            .send(request.clone())
            .await
            .map_err(|error| Error::from_client(R::NSID, error))?;
        let status = response.status();
        response
            .into_output()
            .map_err(|error| Error::from_xrpc(R::NSID, status, error))
    }
}
