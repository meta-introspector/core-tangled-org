use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use http::header::{CONTENT_TYPE, RETRY_AFTER};
use jacquard_common::xrpc::{build_http_request, process_response};

use crate::auth::{Credentials, MemoryStore, PasswordAuth, PasswordSession, Session, SessionStore};
use crate::error::{Error, Result};
use crate::page::Page;
use crate::resolve::{NameResolver, RepoDid};
use crate::transport::{Http, Transport};
#[cfg(feature = "testing")]
use crate::write::Observe;
use crate::write::WritePolicy;

/// The appview that a default client uses.
pub const DEFAULT_APPVIEW: &str = "https://api.tangled.org";

/// The output type of the XRPC request `R`.
pub type Output<R> = <<R as jacquard_common::xrpc::XrpcRequest>::Response as jacquard_common::xrpc::XrpcResp>::Output<jacquard_common::SmolStr>;

/// Checks a service URL and removes the `/` at the end.
///
/// The URL must use `http` or `https` and must have a host. It must not have a
/// query, a fragment, a user name or a password.
///
/// # Errors
///
/// Returns [`Error::Invalid`] if the URL does not obey these rules.
///
/// # Example
///
/// ```
/// assert_eq!(
///     tangled::base_url("https://api.tangled.org/").unwrap(),
///     "https://api.tangled.org",
/// );
/// assert!(tangled::base_url("api.tangled.org").is_err());
/// ```
pub fn base_url(raw: &str) -> Result<String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|_| Error::invalid("service url", raw))?;
    let usable = matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(|host| !host.is_empty())
        && parsed.query().is_none()
        && parsed.fragment().is_none()
        && parsed.username().is_empty()
        && parsed.password().is_none();
    if !usable {
        return Err(Error::invalid("service url", raw));
    }
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

#[derive(Clone, Default)]
pub(crate) struct Writes {
    pub policy: Option<WritePolicy>,
    #[cfg(feature = "testing")]
    pub observe: Option<Arc<dyn Observe>>,
    pub knot: Option<String>,
    pub spindle: Option<String>,
}

/// The Tangled API client.
///
/// Get one from [`instance`](crate::instance), [`Tangled::default`] or
/// [`Tangled::builder`]. The client is cheap to clone. The clones share the
/// session, the resolver and its cache.
///
/// The handlers take DIDs. Resolve a name to a DID first, then make the
/// handler:
///
/// ```no_run
/// # async fn run() -> tangled::Result<()> {
/// let tangled = tangled::instance();
/// let core = tangled.resolve_repo("tangled.org", "core").await?;
///
/// let repo = tangled.repo(&core).get().send().await?;
/// let issue = tangled.repo(&core).issues().read(42).send().await?;
/// let pull = tangled.repo(&core).pulls().read(17).send().await?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Tangled {
    pub(crate) http: Http,
    pub(crate) appview: String,
    pub(crate) resolver: Arc<NameResolver>,
    pub(crate) sessions: Arc<dyn SessionStore>,
    pub(crate) credentials: Option<Arc<Credentials>>,
    pub(crate) writes: Writes,
}

impl fmt::Debug for Tangled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tangled")
            .field("appview", &self.appview)
            .field("did", &self.did())
            .finish_non_exhaustive()
    }
}

impl Default for Tangled {
    fn default() -> Self {
        TangledBuilder::new().build()
    }
}

fn default_resolver(http: &Http, appview: &str) -> NameResolver {
    match NameResolver::new(http.clone(), appview) {
        Ok(resolver) => resolver,
        Err(_) => NameResolver::new(http.clone(), DEFAULT_APPVIEW)
            .unwrap_or_else(|_| unreachable!("the default appview is a valid url")),
    }
}

/// Configures a [`Tangled`] client.
///
/// ```no_run
/// # fn run() -> tangled::Result<()> {
///
/// let tangled = tangled::Tangled::builder()
///     .appview("https://api.tangled.org")?
///     .write_policy(tangled::write::WritePolicy::retrying(4))
///     .build();
/// # Ok(())
/// # }
/// ```
#[must_use]
pub struct TangledBuilder {
    http: Option<Http>,
    appview: String,
    resolver: Option<NameResolver>,
    sessions: Option<Arc<dyn SessionStore>>,
    session: Option<PasswordSession>,
    #[cfg(feature = "oauth")]
    oauth: Option<crate::oauth::OAuthSession>,
    writes: Writes,
}

impl TangledBuilder {
    fn new() -> Self {
        Self {
            http: None,
            appview: DEFAULT_APPVIEW.to_owned(),
            resolver: None,
            sessions: None,
            session: None,
            #[cfg(feature = "oauth")]
            oauth: None,
            writes: Writes::default(),
        }
    }

    /// Sets the appview. The default is [`DEFAULT_APPVIEW`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `appview` is not a valid service URL. See
    /// [`base_url`] for the rules.
    pub fn appview(mut self, appview: impl AsRef<str>) -> Result<Self> {
        self.appview = base_url(appview.as_ref())?;
        Ok(self)
    }

    /// Sets the HTTP transport. The default is a new [`reqwest::Client`].
    pub fn transport(mut self, transport: impl Transport) -> Self {
        self.http = Some(Http::new(transport));
        self
    }

    /// Sets the resolver of handles and repository names. The default asks
    /// the appview, and keeps the results in a
    /// [`MemoryCache`](crate::resolve::MemoryCache).
    pub fn resolver(mut self, resolver: NameResolver) -> Self {
        self.resolver = Some(resolver);
        self
    }

    /// Sets the store of the sessions. The default is a
    /// [`MemoryStore`](crate::auth::MemoryStore). After a refresh, the client
    /// writes the new session to this store.
    pub fn session_store(mut self, store: impl SessionStore) -> Self {
        self.sessions = Some(Arc::new(store));
        self
    }

    /// Sets a store of the sessions that you share with other clients.
    pub fn shared_session_store(mut self, store: Arc<dyn SessionStore>) -> Self {
        self.sessions = Some(store);
        self
    }

    /// Uses a password session that you already have, for the calls that
    /// need an account. To log in, use [`Tangled::login`].
    pub fn session(mut self, session: PasswordSession) -> Self {
        self.session = Some(session);
        self
    }

    /// Uses an atproto OAuth session that you already have, for the calls
    /// that need an account. To log in, use [`Tangled::oauth`].
    #[cfg(feature = "oauth")]
    pub fn oauth(mut self, session: crate::oauth::OAuthSession) -> Self {
        self.oauth = Some(session);
        self
    }

    /// Sets how the client writes records to a knot. The default is
    /// [`WritePolicy::strict`].
    pub fn write_policy(mut self, policy: WritePolicy) -> Self {
        self.writes.policy = Some(policy);
        self
    }

    /// Sets a value that receives the [`Event`](crate::write::Event)s of each
    /// write.
    #[cfg(feature = "testing")]
    pub fn observe(mut self, observe: impl Observe + 'static) -> Self {
        self.writes.observe = Some(Arc::new(observe));
        self
    }

    /// Makes the client.
    pub fn build(self) -> Tangled {
        let http = self.http.unwrap_or_default();
        let resolver = self
            .resolver
            .unwrap_or_else(|| default_resolver(&http, &self.appview));
        let sessions = self
            .sessions
            .unwrap_or_else(|| Arc::new(MemoryStore::default()));
        let credentials = self.session.map(|session| {
            Credentials::Password(Box::new(PasswordAuth::new(session, Arc::clone(&sessions))))
        });
        #[cfg(feature = "oauth")]
        let credentials = self
            .oauth
            .map(|session| Credentials::OAuth(Box::new(crate::oauth::OAuthAccount::new(session))))
            .or(credentials);
        Tangled {
            http,
            appview: self.appview,
            resolver: Arc::new(resolver),
            sessions,
            credentials: credentials.map(Arc::new),
            writes: self.writes,
        }
    }
}

/// # Constructors and authentication
impl Tangled {
    /// Returns a new [`TangledBuilder`].
    pub fn builder() -> TangledBuilder {
        TangledBuilder::new()
    }

    pub(crate) fn with_password(&self, session: PasswordSession) -> Self {
        Self {
            credentials: Some(Arc::new(Credentials::Password(Box::new(
                PasswordAuth::new(session, Arc::clone(&self.sessions)),
            )))),
            ..self.clone()
        }
    }

    /// Reads the password session of `did` from the session store, and
    /// returns a copy of this client that uses it. Returns `None` if the store
    /// has no session for `did`.
    ///
    /// To restore an OAuth session, use
    /// [`OAuthFlow::restore`](crate::oauth::OAuthFlow::restore).
    ///
    /// # Errors
    ///
    /// - [`Error::Auth`] if the store fails.
    /// - [`Error::Decode`] if the stored session is not valid.
    pub async fn restore(&self, did: &jacquard_common::types::string::Did) -> Result<Option<Self>> {
        let key = crate::auth::session_key(did);
        let Some(text) = self
            .sessions
            .get(&key)
            .await
            .map_err(|error| crate::auth::store_error(&key, error))?
        else {
            return Ok(None);
        };
        let session: PasswordSession = serde_json::from_str(&text)
            .map_err(|error| Error::decode("session.store", error.to_string()))?;
        Ok(Some(self.with_password(session)))
    }

    /// Returns a copy of this client that keeps its sessions in `store`.
    ///
    /// Give the store before you log in or restore a session: the session
    /// uses the store of the client.
    pub fn with_session_store(&self, store: impl SessionStore) -> Self {
        Self {
            sessions: Arc::new(store),
            ..self.clone()
        }
    }

    /// Returns a copy of this client that uses another resolver.
    pub fn with_resolver(&self, resolver: NameResolver) -> Self {
        Self {
            resolver: Arc::new(resolver),
            ..self.clone()
        }
    }

    /// Returns the resolver of handles and repository names.
    pub fn resolver(&self) -> &NameResolver {
        &self.resolver
    }

    /// Returns the session store.
    pub fn session_store(&self) -> &Arc<dyn SessionStore> {
        &self.sessions
    }

    #[cfg(feature = "oauth")]
    pub(crate) fn with_oauth(&self, session: crate::oauth::OAuthSession) -> Self {
        Self {
            credentials: Some(Arc::new(Credentials::OAuth(Box::new(
                crate::oauth::OAuthAccount::new(session),
            )))),
            ..self.clone()
        }
    }

    /// Returns a copy of this client with a different write policy.
    pub fn with_write_policy(&self, policy: WritePolicy) -> Self {
        let mut next = self.clone();
        next.writes.policy = Some(policy);
        next
    }

    /// Returns a copy of this client with a value that receives the
    /// [`Event`](crate::write::Event)s of each write.
    #[cfg(feature = "testing")]
    pub fn with_observer(&self, observe: impl Observe + 'static) -> Self {
        let mut next = self.clone();
        next.writes.observe = Some(Arc::new(observe));
        next
    }

    /// Returns a copy of this client that sends all writes to this knot.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `knot` is not a valid host name or URL.
    pub fn with_knot(&self, knot: &str) -> Result<Self> {
        let mut next = self.clone();
        next.writes.knot = Some(crate::write::knot_base(knot)?);
        Ok(next)
    }

    /// Returns a copy of this client that sends all pipeline calls to this
    /// spindle, and not to the spindle that the repository names.
    ///
    /// Use it to test a spindle, or when the manifest of the repository names
    /// a spindle that you cannot reach. `spindle` is a host name or a URL. A
    /// host name gets `https://`.
    ///
    /// ```
    /// let tangled = tangled::Tangled::default().with_spindle("http://localhost:6555")?;
    /// # Ok::<(), tangled::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::Invalid`] if `spindle` is not a valid host name or URL.
    pub fn with_spindle(&self, spindle: &str) -> Result<Self> {
        let mut next = self.clone();
        next.writes.spindle = Some(crate::write::knot_base(spindle)?);
        Ok(next)
    }

    /// Returns a copy of this client with no account.
    pub fn without_auth(&self) -> Self {
        Self {
            credentials: None,
            ..self.clone()
        }
    }

    /// Returns the DID of the account, if the client has one.
    pub fn did(&self) -> Option<&jacquard_common::types::string::Did> {
        self.credentials.as_deref().map(Credentials::did)
    }

    /// Returns the session of the client, or `None` if the client has no
    /// account.
    ///
    /// For a password session, this is the session now, with the newest
    /// tokens. Keep this session, not the session that you gave to the
    /// client.
    pub fn session(&self) -> Option<Session> {
        match self.credentials.as_deref()? {
            Credentials::Password(auth) => Some(Session::Password(auth.session())),
            #[cfg(feature = "oauth")]
            Credentials::OAuth(account) => Some(Session::OAuth(account.session())),
        }
    }

    /// Returns `true` if the client refreshed its password session.
    pub fn refreshed(&self) -> bool {
        match self.credentials.as_deref() {
            Some(Credentials::Password(auth)) => auth.was_refreshed(),
            _ => false,
        }
    }

    /// Returns the appview URL, with no `/` at the end.
    pub fn appview(&self) -> &str {
        &self.appview
    }

    /// Returns the HTTP transport.
    pub fn http(&self) -> &Http {
        &self.http
    }

    pub(crate) fn credentials(&self) -> Result<&Credentials> {
        self.credentials.as_deref().ok_or(Error::Unauthenticated)
    }
}

/// # Handlers
impl Tangled {
    /// Creates a [`RepoHandler`](crate::repos::RepoHandler) for a repository.
    ///
    /// The handler does not send a request. Get the DID of a repository from
    /// [`resolve_repo`](Tangled::resolve_repo).
    ///
    /// ```no_run
    /// # async fn run() -> tangled::Result<()> {
    /// let tangled = tangled::instance();
    /// let core = tangled.resolve_repo("tangled.org", "core").await?;
    /// let repo = tangled.repo(core);
    /// # Ok(())
    /// # }
    /// ```
    pub fn repo(&self, repo: impl Into<RepoDid>) -> crate::repos::RepoHandler {
        crate::handler::Handler::new(self.clone(), crate::repos::Repo::new(repo.into()))
    }

    /// Creates a [`UserHandler`](crate::users::UserHandler) for an account.
    ///
    /// The handler does not send a request. Get the DID of a handle from
    /// [`resolve_user`](Tangled::resolve_user).
    pub fn user(&self, did: jacquard_common::types::string::Did) -> crate::users::UserHandler {
        crate::handler::Handler::new(self.clone(), crate::users::User::new(did))
    }

    /// Creates a [`CurrentAuthHandler`](crate::current::CurrentAuthHandler)
    /// for the account of this client.
    pub fn current(&self) -> crate::current::CurrentAuthHandler<'_> {
        crate::current::CurrentAuthHandler::new(self)
    }

    /// Creates a [`SearchHandler`](crate::search::SearchHandler).
    pub fn search(&self) -> crate::search::SearchHandler {
        crate::search::SearchHandler::new(self.clone())
    }
}

/// # Resolution
///
/// These methods use the [`NameResolver`] of the client, and its cache.
impl Tangled {
    /// Resolves a repository to its DID, by its owner and its name. The owner
    /// is a handle or a DID.
    ///
    /// ```no_run
    /// # async fn run() -> tangled::Result<()> {
    /// let core = tangled::instance().resolve_repo("tangled.org", "core").await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// - [`Error::Invalid`] if `owner` is not a handle or a DID, or `name` is
    ///   empty.
    /// - [`Error::NotFound`] if the owner or the repository does not exist.
    pub async fn resolve_repo(&self, owner: &str, name: &str) -> Result<RepoDid> {
        self.resolver.resolve_repo(owner, name).await
    }

    /// Resolves many repositories, each by its owner and its name. The
    /// results are in the same order as `repos`.
    ///
    /// ```no_run
    /// # async fn run() {
    /// let dids = tangled::instance()
    ///     .resolve_repos([("tangled.org", "core"), ("tangled.org", "docs")])
    ///     .await;
    /// # }
    /// ```
    pub async fn resolve_repos<I, O, N>(&self, repos: I) -> Vec<Result<RepoDid>>
    where
        I: IntoIterator<Item = (O, N)>,
        O: AsRef<str>,
        N: AsRef<str>,
    {
        self.resolver.resolve_repos(repos).await
    }

    /// Resolves a handle to a DID. A DID comes back with no request.
    ///
    /// ```no_run
    /// # async fn run() -> tangled::Result<()> {
    /// let alice = tangled::instance().resolve_user("alice.example.com").await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// - [`Error::Invalid`] if `user` starts with `did:` but is not a DID.
    /// - [`Error::NotFound`] if the handle does not exist.
    pub async fn resolve_user(&self, user: &str) -> Result<jacquard_common::types::string::Did> {
        self.resolver.resolve_user(user).await
    }

    /// Resolves many handles. The results are in the same order as `users`.
    pub async fn resolve_users<I>(
        &self,
        users: I,
    ) -> Vec<Result<jacquard_common::types::string::Did>>
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        self.resolver.resolve_users(users).await
    }
}

/// # HTTP methods
///
/// The typed API does not cover all of the Tangled API. Use these methods to
/// call the other XRPC methods with the same client.
impl Tangled {
    fn xrpc_url(&self, route: &str) -> String {
        let route = route.trim();
        if route.starts_with("http://") || route.starts_with("https://") {
            route.to_owned()
        } else if route.starts_with('/') {
            format!("{}{route}", self.appview)
        } else {
            format!("{}/xrpc/{route}", self.appview)
        }
    }

    /// Sends an XRPC query to the appview and reads the JSON response.
    ///
    /// `nsid` is the NSID of the method, for example
    /// `org.tangled.repo.getRepoByName`. It can also be a path that starts
    /// with `/`, or a full URL.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Xrpc`] if the server sends an error status, and
    /// [`Error::Decode`] if the SDK cannot read the response as `R`.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn run() -> tangled::Result<()> {
    /// let identity: serde_json::Value = tangled::instance()
    ///     .get(
    ///         "blue.microcosm.identity.resolveMiniDoc",
    ///         Some(&[("identifier", "tangled.org")]),
    ///     )
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn get<R, P>(&self, nsid: impl AsRef<str>, parameters: Option<&P>) -> Result<R>
    where
        R: serde::de::DeserializeOwned,
        P: serde::Serialize + ?Sized,
    {
        let nsid = nsid.as_ref();
        let url = with_query(&self.xrpc_url(nsid), parameters)?;
        let response = self._get(url).await?;
        read_json(nsid, response)
    }

    /// Sends an XRPC procedure to the appview and reads the JSON response.
    ///
    /// # Errors
    ///
    /// The same as [`get`](Tangled::get).
    pub async fn post<P, R>(&self, nsid: impl AsRef<str>, body: Option<&P>) -> Result<R>
    where
        P: serde::Serialize + ?Sized,
        R: serde::de::DeserializeOwned,
    {
        let nsid = nsid.as_ref();
        let response = self._post(self.xrpc_url(nsid), body).await?;
        read_json(nsid, response)
    }

    /// Sends a `GET` request with no other processing.
    ///
    /// The SDK does not check the status. `uri` is a full URL, or an NSID or a
    /// path on the appview.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transport`] if the request got no response.
    pub async fn _get(&self, uri: impl AsRef<str>) -> Result<http::Response<Vec<u8>>> {
        let url = self.xrpc_url(uri.as_ref());
        let request = http::Request::builder()
            .method(http::Method::GET)
            .uri(&url)
            .header(http::header::ACCEPT, "application/json")
            .body(Vec::new())
            .map_err(|error| Error::request("http", error.to_string()))?;
        self.send(request).await
    }

    /// Sends a `POST` request with a JSON body and no other processing.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transport`] if the request got no response.
    pub async fn _post<P>(
        &self,
        uri: impl AsRef<str>,
        body: Option<&P>,
    ) -> Result<http::Response<Vec<u8>>>
    where
        P: serde::Serialize + ?Sized,
    {
        let url = self.xrpc_url(uri.as_ref());
        let mut builder = http::Request::builder()
            .method(http::Method::POST)
            .uri(&url);
        let body = match body {
            Some(body) => {
                builder = builder.header(CONTENT_TYPE, "application/json");
                serde_json::to_vec(body)
                    .map_err(|error| Error::request("http", error.to_string()))?
            }
            None => Vec::new(),
        };
        let request = builder
            .body(body)
            .map_err(|error| Error::request("http", error.to_string()))?;
        self.send(request).await
    }

    /// Sends an HTTP request through the transport of the client.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Transport`] if the request got no response.
    pub async fn send(&self, request: http::Request<Vec<u8>>) -> Result<http::Response<Vec<u8>>> {
        self.http
            .send(request)
            .await
            .map_err(|error| Error::Transport {
                nsid: "http".into(),
                sent: error.sent,
                source: error.source,
            })
    }

    /// Sends a typed XRPC request to the appview, with no authentication.
    ///
    /// The request types of the Tangled lexicons are in
    /// [`lexicons`].
    ///
    /// ```no_run
    /// # async fn run(owner: tangled::Did) -> tangled::Result<()> {
    /// let output = tangled::instance()
    ///     .xrpc(&tangled::lexicons::org_tangled::repo::get_repo_by_name::GetRepoByName { owner, name: "core".into() })
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn xrpc<R>(&self, request: &R) -> Result<Output<R>>
    where
        R: jacquard_common::xrpc::XrpcRequest + serde::Serialize,
        Output<R>: serde::de::DeserializeOwned,
    {
        self.xrpc_at(
            &self.appview,
            request,
            &jacquard_common::xrpc::CallOptions::default(),
        )
        .await
    }

    /// Sends a typed XRPC request to the PDS of the account.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unauthenticated`] if the client has no account.
    pub async fn pds_xrpc<R>(&self, request: &R) -> Result<Output<R>>
    where
        R: jacquard_common::xrpc::XrpcRequest + serde::Serialize + Clone + Send + Sync,
        R::Response: Send + Sync,
        Output<R>: serde::de::DeserializeOwned,
    {
        self.credentials()?.call(self, request).await
    }

    /// Sends a typed XRPC request to `base` with a bearer token.
    pub async fn xrpc_authed<R>(&self, base: &str, request: &R, token: &str) -> Result<Output<R>>
    where
        R: jacquard_common::xrpc::XrpcRequest + serde::Serialize,
        Output<R>: serde::de::DeserializeOwned,
    {
        let options = jacquard_common::xrpc::CallOptions {
            auth: Some(jacquard_common::AuthorizationToken::Bearer(
                jacquard_common::SmolStr::new(token),
            )),
            ..jacquard_common::xrpc::CallOptions::default()
        };
        self.xrpc_at(base, request, &options).await
    }

    /// Sends a typed XRPC request to `base` with the options that you give.
    ///
    /// # Errors
    ///
    /// - [`Error::Transport`] if the request did not get a response.
    /// - [`Error::Xrpc`] if the server sent an error status. The error keeps
    ///   the `Retry-After` time, if the server sent one.
    /// - [`Error::Decode`] if the SDK cannot read the response.
    pub async fn xrpc_at<R>(
        &self,
        base: &str,
        request: &R,
        options: &jacquard_common::xrpc::CallOptions,
    ) -> Result<Output<R>>
    where
        R: jacquard_common::xrpc::XrpcRequest + serde::Serialize,
        Output<R>: serde::de::DeserializeOwned,
    {
        call(&self.http, base, request, options).await
    }
}

pub(crate) async fn call<R>(
    http: &Http,
    base: &str,
    request: &R,
    options: &jacquard_common::xrpc::CallOptions,
) -> Result<Output<R>>
where
    R: jacquard_common::xrpc::XrpcRequest + serde::Serialize,
    Output<R>: serde::de::DeserializeOwned,
{
    {
        let base_uri = jacquard_common::deps::fluent_uri::Uri::parse(base)
            .map_err(|_| Error::invalid("service url", base))?;
        let outgoing = build_http_request(&base_uri, request, options)
            .map_err(|error| Error::from_client(R::NSID, error))?;
        let response = http
            .send(outgoing)
            .await
            .map_err(|error| Error::Transport {
                nsid: R::NSID.into(),
                sent: error.sent,
                source: error.source,
            })?;
        let status = response.status();
        let wait = retry_after(response.headers());
        if !status.is_success() {
            return Err(Error::from_body(R::NSID, status, response.body()).with_retry_after(wait));
        }
        let parsed = process_response::<R::Response>(response)
            .map_err(|error| Error::from_client(R::NSID, error).with_retry_after(wait))?;
        parsed
            .into_output()
            .map_err(|error| Error::from_xrpc(R::NSID, status, error).with_retry_after(wait))
    }
}

/// # Pagination
impl Tangled {
    /// Gets the page after `page`, or `None` after the last page.
    ///
    /// ```no_run
    /// # async fn run() -> tangled::Result<()> {
    /// let tangled = tangled::instance();
    /// let core = tangled.resolve_repo("tangled.org", "core").await?;
    /// let first = tangled.repo(core).issues().list().send().await?;
    /// if let Some(second) = tangled.get_page(&first).await? {
    ///     println!("{} more issues", second.items.len());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn get_page<T>(&self, page: &Page<T>) -> Result<Option<Page<T>>> {
        page.next_page(self).await
    }
}

pub(crate) fn with_query<P: serde::Serialize + ?Sized>(
    base: &str,
    parameters: Option<&P>,
) -> Result<String> {
    let mut url = url::Url::parse(base).map_err(|_| Error::invalid("url", base))?;
    if let Some(parameters) = parameters {
        let value = serde_json::to_value(parameters)
            .map_err(|error| Error::request("http", error.to_string()))?;
        let mut pairs = url.query_pairs_mut();
        let mut push = |key: &str, value: &serde_json::Value| match value {
            serde_json::Value::Null => {}
            serde_json::Value::String(text) => {
                pairs.append_pair(key, text);
            }
            other => {
                pairs.append_pair(key, &other.to_string());
            }
        };
        match &value {
            serde_json::Value::Object(fields) => {
                for (key, value) in fields {
                    match value {
                        serde_json::Value::Array(items) => {
                            items.iter().for_each(|item| push(key, item))
                        }
                        other => push(key, other),
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    if let Some([key, value]) = item.as_array().map(Vec::as_slice)
                        && let Some(key) = key.as_str()
                    {
                        push(key, value);
                    }
                }
            }
            serde_json::Value::Null => {}
            _ => return Err(Error::invalid("query parameters", value.to_string())),
        }
    }
    Ok(url.to_string())
}

pub(crate) fn read_json<R: serde::de::DeserializeOwned>(
    nsid: &str,
    response: http::Response<Vec<u8>>,
) -> Result<R> {
    let status = response.status();
    let wait = retry_after(response.headers());
    if !status.is_success() {
        return Err(
            Error::from_body(nsid.to_owned(), status, response.body()).with_retry_after(wait)
        );
    }
    serde_json::from_slice(response.body()).map_err(|error| Error::Decode {
        nsid: nsid.to_owned().into(),
        message: error.to_string(),
    })
}

pub(crate) fn retry_after(headers: &http::HeaderMap) -> Option<Duration> {
    let value = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    match value.parse::<u64>() {
        Ok(seconds) => Some(Duration::from_secs(seconds)),
        Err(_) => httpdate::parse_http_date(value)
            .ok()?
            .duration_since(SystemTime::now())
            .ok()
            .or(Some(Duration::ZERO)),
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    fn after(value: &str) -> Option<Duration> {
        let mut headers = http::HeaderMap::new();
        headers.insert(RETRY_AFTER, http::HeaderValue::from_str(value).unwrap());
        retry_after(&headers)
    }

    #[test]
    fn retry_after_takes_seconds_and_dates() {
        assert_eq!(after("7"), Some(Duration::from_secs(7)));
        let later = SystemTime::now() + Duration::from_secs(120);
        let waited = after(&httpdate::fmt_http_date(later)).unwrap();
        assert!(waited > Duration::from_secs(100) && waited <= Duration::from_secs(120));
        assert_eq!(after("Sun, 06 Nov 1994 08:49:37 GMT"), Some(Duration::ZERO));
        assert_eq!(after("soon"), None);
    }

    #[test]
    fn base_urls_are_checked() {
        assert_eq!(
            base_url("https://api.tangled.org/").unwrap(),
            "https://api.tangled.org"
        );
        for bad in [
            "api.tangled.org",
            "ftp://x.test",
            "https://",
            "https://u:p@x.test",
            "https://x.test/?a=1",
        ] {
            assert!(base_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn query_parameters_accept_structs_and_pairs() {
        #[derive(serde::Serialize)]
        struct Params {
            repo: &'static str,
            label: Vec<&'static str>,
            limit: Option<u8>,
        }
        let url = with_query(
            "https://a.test/xrpc/x",
            Some(&Params {
                repo: "did:plc:a",
                label: vec!["bug", "ui"],
                limit: None,
            }),
        )
        .unwrap();
        assert_eq!(
            url,
            "https://a.test/xrpc/x?label=bug&label=ui&repo=did%3Aplc%3Aa"
        );
        let url = with_query("https://a.test/xrpc/x", Some(&[("identifier", "a.test")])).unwrap();
        assert_eq!(url, "https://a.test/xrpc/x?identifier=a.test");
    }
}
