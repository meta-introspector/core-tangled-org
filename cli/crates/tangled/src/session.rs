use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use secrecy::ExposeSecret as _;

use crate::cli::Global;
use crate::context::Context;
use crate::secrets::Storage;
use crate::store::{dir, read_json, remove, state_dir, write_atomic};
use crate::ui::Ui;

const ACCOUNT: &str = "account.json";
const LEGACY_SESSION: &str = "session.json";
const CLI_METADATA: &str = "oauth-cli-client-metadata.json";
const WEB_METADATA: &str = "oauth-client-metadata.json";
const MANAGE_ACCOUNT_SCOPE: &str = "account:*?action=manage";
const RESTORE_REDIRECT: &str = "http://127.0.0.1/oauth/callback";
const LOOPBACK: &str = "loopback";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "method", rename_all = "lowercase")]
pub enum Method {
    Oauth {
        session_id: String,
        client_id: String,
        scope: String,
    },
    Password,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StoredAccount {
    pub did: String,
    pub handle: String,
    pub pds: String,
    pub storage: Storage,
    #[serde(flatten)]
    pub method: Method,
}

fn load_account() -> anyhow::Result<Option<StoredAccount>> {
    let path = state_dir()?.join(ACCOUNT);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|error| {
        anyhow!(
            "the saved login in {} is damaged ({error}); run `tangled auth login <handle>` to log in again",
            path.display()
        )
    })
}

fn save_account(account: &StoredAccount) -> anyhow::Result<()> {
    write_atomic(&state_dir()?, ACCOUNT, &serde_json::to_vec_pretty(account)?)
}

fn password_key(did: &str) -> String {
    format!("password:{did}")
}

fn oauth_key(did: &str, session_id: &str) -> String {
    format!("oauth:{did}:{session_id}")
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Tokens {
    access_jwt: String,
    refresh_jwt: String,
}

fn store_password_tokens(
    storage: Storage,
    session: &tangled::auth::PasswordSession,
) -> anyhow::Result<()> {
    let text = secrecy::SecretString::from(serde_json::to_string(session)?);
    storage.set(&password_key(&session.did), text.expose_secret())
}

pub struct CliStore(pub Storage);

impl tangled::auth::SessionStore for CliStore {
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> futures::future::BoxFuture<'a, Result<Option<String>, tangled::auth::StoreError>> {
        Box::pin(async move {
            Ok(self
                .0
                .get(key)
                .map_err(|error| format!("{error:#}"))?
                .map(|secret| secret.expose_secret().to_owned()))
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: String,
    ) -> futures::future::BoxFuture<'a, Result<(), tangled::auth::StoreError>> {
        Box::pin(async move {
            Ok(self
                .0
                .set(key, &value)
                .map_err(|error| format!("{error:#}"))?)
        })
    }

    fn delete<'a>(
        &'a self,
        key: &'a str,
    ) -> futures::future::BoxFuture<'a, Result<(), tangled::auth::StoreError>> {
        Box::pin(async move { Ok(self.0.delete(key).map_err(|error| format!("{error:#}"))?) })
    }
}

pub struct Opened {
    pub client: tangled::Tangled,
    pub account: StoredAccount,
}

impl Opened {
    pub fn did(&self) -> &str {
        &self.account.did
    }
}

pub fn client_id(global: &Global) -> String {
    match &global.oauth_client_id {
        Some(id) => id.clone(),
        None => format!(
            "{}/{CLI_METADATA}",
            global.settings.config.web.url.trim_end_matches('/')
        ),
    }
}

fn oauth_config(
    global: &Global,
    storage: Storage,
    client_id: &str,
    scope: &str,
    redirect: &str,
) -> tangled::oauth::OAuthConfig {
    let config = if client_id == LOOPBACK {
        tangled::oauth::OAuthConfig::loopback(scope).redirect_uri(redirect)
    } else {
        tangled::oauth::OAuthConfig::new(client_id, redirect, scope).client_name("Tangled CLI")
    };
    config
        .plc(global.plc_url.trim_end_matches('/'))
        .shared_store(Arc::new(CliStore(storage)))
}

#[derive(serde::Deserialize)]
struct Metadata {
    scope: String,
}

async fn scope_of(context: &Context, global: &Global, client_id: &str) -> anyhow::Result<String> {
    let url = if client_id == LOOPBACK {
        format!(
            "{}/{WEB_METADATA}",
            global.settings.config.web.url.trim_end_matches('/')
        )
    } else {
        client_id.to_owned()
    };
    let metadata: Metadata = context
        .http
        .inner()
        .get(&url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .with_context(|| format!("fetching the oauth client metadata from {url}"))?
        .json()
        .await
        .with_context(|| format!("reading the oauth client metadata from {url}"))?;
    Ok(metadata
        .scope
        .split_whitespace()
        .filter(|scope| *scope != MANAGE_ACCOUNT_SCOPE)
        .collect::<Vec<_>>()
        .join(" "))
}

pub struct OAuthLogin<'a> {
    pub handle: &'a str,
    pub insecure_storage: bool,
    pub open_browser: bool,
}

pub async fn login_oauth(
    context: &Context,
    global: &Global,
    login: OAuthLogin<'_>,
) -> anyhow::Result<StoredAccount> {
    let asked = context.client.resolve_user(login.handle).await?;
    let doc = context.client.resolver().lookup_user(&asked).await?;
    let client_id = client_id(global);
    let scope = scope_of(context, global, &client_id).await?;
    let storage = Storage::choose(login.insecure_storage, &context.ui)?;
    let flow = context.client.oauth(oauth_config(
        global,
        storage,
        &client_id,
        &scope,
        RESTORE_REDIRECT,
    ))?;
    let handle = doc.handle.clone();
    let open_browser = login.open_browser;
    let ui = &context.ui;
    let client = flow
        .loopback(doc.did.as_str())
        .timeout(LOGIN_TIMEOUT)
        .success_page(include_str!("login/done.html"))
        .failure_page(include_str!("login/failed.html"))
        .on_url(move |url| {
            let _ = writeln!(
                ui.stdout(),
                "open this link to log in as {handle}:\n\n  {url}\n"
            );
            if open_browser && open::that(url).is_err() {
                let _ = writeln!(
                    ui.warning(),
                    "could not open a browser; open the link yourself"
                );
            }
        })
        .send()
        .await
        .context("logging in with oauth")?;
    let did = client
        .did()
        .cloned()
        .ok_or_else(|| anyhow!("the oauth login gave no account"))?;
    if did != doc.did {
        bail!("logged in as {did}, but {} was asked for", doc.did);
    }
    let Some(tangled::auth::Session::OAuth(session)) = client.session() else {
        bail!("the oauth login gave no session");
    };
    let session_id = session.data.read().await.session_id.to_string();
    let account = StoredAccount {
        did: did.to_string(),
        handle: doc.handle,
        pds: client.current().pds().await?,
        storage,
        method: Method::Oauth {
            session_id,
            client_id,
            scope,
        },
    };
    replace_account(&account)?;
    Ok(account)
}

pub fn save_password_login(
    client: &tangled::Tangled,
    storage: Storage,
) -> anyhow::Result<StoredAccount> {
    let Some(tangled::auth::Session::Password(session)) = client.session() else {
        bail!("the login gave no password session");
    };
    record_password_login(&session, storage)
}

fn record_password_login(
    session: &tangled::auth::PasswordSession,
    storage: Storage,
) -> anyhow::Result<StoredAccount> {
    let account = StoredAccount {
        did: session.did.to_string(),
        handle: session.handle.clone(),
        pds: session.pds.clone(),
        storage,
        method: Method::Password,
    };
    replace_account(&account)?;
    Ok(account)
}

fn replace_account(account: &StoredAccount) -> anyhow::Result<()> {
    if let Ok(Some(previous)) = load_account()
        && !same_secret(&previous, account)
    {
        forget_secret(&previous)?;
    }
    save_account(account)
}

fn same_secret(one: &StoredAccount, other: &StoredAccount) -> bool {
    one.storage == other.storage && secret_key(one) == secret_key(other)
}

fn secret_key(account: &StoredAccount) -> String {
    match &account.method {
        Method::Oauth { session_id, .. } => oauth_key(&account.did, session_id),
        Method::Password => password_key(&account.did),
    }
}

fn forget_secret(account: &StoredAccount) -> anyhow::Result<()> {
    account.storage.delete(&secret_key(account))
}

fn migrate_legacy(ui: &Ui) -> anyhow::Result<()> {
    let path = dir()?.join(LEGACY_SESSION);
    if let Some(legacy) = read_json::<tangled::auth::PasswordSession>(&path)? {
        let storage = Storage::choose(false, ui)?;
        store_password_tokens(storage, &legacy)?;
        record_password_login(&legacy, storage)?;
        remove(&path)?;
    }
    Ok(())
}

pub async fn open(context: &Context, global: &Global) -> anyhow::Result<Opened> {
    migrate_legacy(&context.ui)?;
    let Some(account) = load_account()? else {
        bail!("not logged in; run `tangled auth login <handle>`");
    };
    let storage = Storage::forced().unwrap_or(account.storage);
    match &account.method {
        Method::Password => {
            let did = tangled::Did::new_owned(&account.did)
                .map_err(|_| anyhow!("`{}` is not a valid did", account.did))?;
            let Some(secret) = storage.get(&password_key(&account.did))? else {
                bail!("the saved session is gone; run `tangled auth login` again");
            };
            let saved =
                serde_json::from_str::<tangled::auth::PasswordSession>(secret.expose_secret());
            if saved.is_err() || global.pds_url.is_some() {
                let tokens: Tokens = serde_json::from_str(secret.expose_secret())
                    .context("the saved session is damaged; log in again")?;
                let pds = global
                    .pds_url
                    .clone()
                    .unwrap_or_else(|| account.pds.clone());
                let session = tangled::auth::PasswordSession {
                    did: did.clone(),
                    handle: account.handle.clone(),
                    pds: tangled::base_url(&pds)?,
                    access_jwt: secrecy::SecretString::from(tokens.access_jwt),
                    refresh_jwt: secrecy::SecretString::from(tokens.refresh_jwt),
                };
                store_password_tokens(storage, &session)?;
            }
            let client = context
                .client
                .with_session_store(CliStore(storage))
                .restore(&did)
                .await?
                .ok_or_else(|| {
                    anyhow!("the saved session is gone; run `tangled auth login` again")
                })?;
            Ok(Opened { client, account })
        }
        Method::Oauth {
            session_id,
            client_id,
            scope,
        } => {
            if global.pds_url.is_some() {
                writeln!(
                    context.ui.warning(),
                    "--pds-url is ignored for oauth sessions: dpop proofs are bound to the pds url"
                )?;
            }
            let did = tangled::Did::new_owned(&account.did)
                .map_err(|_| anyhow!("`{}` is not a valid did", account.did))?;
            let flow = context.client.oauth(oauth_config(
                global,
                storage,
                client_id,
                scope,
                RESTORE_REDIRECT,
            ))?;
            let client = flow.restore(&did, session_id).await.map_err(|error| {
                anyhow!("the oauth session could not be restored ({error}); run `tangled auth login` again")
            })?;
            Ok(Opened { client, account })
        }
    }
}

pub async fn logout(opened: Opened, ui: &Ui) -> anyhow::Result<()> {
    if let Err(error) = opened.client.logout().await {
        writeln!(ui.warning(), "the pds did not end the session: {error:#}")?;
    }
    forget_secret(&opened.account)?;
    remove(&state_dir()?.join(ACCOUNT))
}

pub fn account(ui: &Ui) -> anyhow::Result<Option<StoredAccount>> {
    migrate_legacy(ui)?;
    load_account()
}

pub fn stored(ui: &Ui) -> anyhow::Result<StoredAccount> {
    account(ui)?.ok_or_else(|| anyhow!("not logged in; run `tangled auth login <handle>`"))
}

pub fn forget_without_pds() -> anyhow::Result<bool> {
    let path = state_dir()?.join(ACCOUNT);
    match load_account() {
        Ok(None) => return Ok(false),
        Ok(Some(account)) => forget_secret(&account)?,
        Err(_) if path.exists() => {}
        Err(error) => return Err(error),
    }
    remove(&path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_file_round_trips_both_methods() {
        let oauth = StoredAccount {
            did: "did:plc:a".into(),
            handle: "a.test".into(),
            pds: "https://pds.test".into(),
            storage: Storage::Keyring,
            method: Method::Oauth {
                session_id: "s1".into(),
                client_id: "https://tangled.org/oauth-cli-client-metadata.json".into(),
                scope: "atproto".into(),
            },
        };
        let json = serde_json::to_value(&oauth).unwrap();
        assert_eq!(json["method"], "oauth");
        assert_eq!(json["storage"], "keyring");
        let back: StoredAccount = serde_json::from_value(json).unwrap();
        assert_eq!(secret_key(&back), "oauth:did:plc:a:s1");
        let password = StoredAccount {
            method: Method::Password,
            storage: Storage::File,
            ..oauth
        };
        let json = serde_json::to_string(&password).unwrap();
        assert!(!json.contains("jwt"));
        let back: StoredAccount = serde_json::from_str(&json).unwrap();
        assert_eq!(secret_key(&back), "password:did:plc:a");
    }
}
