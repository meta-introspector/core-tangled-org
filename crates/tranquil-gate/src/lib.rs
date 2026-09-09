pub mod config;
mod gate;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use bobbin_runtime::{ReqwestHttp, UnixMicros};
use gate::Gate;
use jacquard_axum::service_auth::{ServiceAuthConfig, ServiceAuthError};
use jacquard_common::{deps::fluent_uri::Uri, service_auth::ServiceAuthClaims, types::string::Did};
use jacquard_identity::{JacquardResolver, resolver::PlcSource};
use k256::ecdsa::SigningKey;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tangled_axum::atproto::{AtprotoService, ClaimsPolicy, ExtractAnyServiceAuth, Verified};
use tokio::sync::Mutex;

const OWNER: &str = "atproto repo:* blob:*/* rpc:* identity:* account:*?action=manage transition:generic transition:chat.bsky transition:email";
type Directory = JacquardResolver<ReqwestHttp>;

struct RuntimeConfig {
    did: String,
    tranquil_url: String,
    signing_key: SigningKey,
}

#[derive(Clone)]
pub struct App {
    config: Arc<RuntimeConfig>,
    http: reqwest::Client,
    auth: ServiceAuthConfig<Arc<Directory>>,
    gate: Arc<Gate>,
    // One instance per PDS. Hold through the entire upstream creation, including
    // when the caller disconnects, so parallel requests cannot bypass the quota.
    creation: Arc<Mutex<()>>,
}

impl App {
    /// Validate configuration and prepare shared clients, auth policy, and quota lock.
    pub fn new(config: &config::Config) -> anyhow::Result<Self> {
        config.validate()?;
        let mut http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none());
        if let Some(path) = &config.extra_ca_file {
            http =
                http.add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(path)?)?);
        }
        let http = http.build()?;
        let plc = format!("{}/", config.plc_url.trim_end_matches('/'));
        let directory = Arc::new(
            JacquardResolver::new(ReqwestHttp::new(http.clone()), Default::default())
                .with_plc_source(PlcSource::PlcDirectory {
                    base: Uri::parse(plc.as_str())?.to_owned(),
                }),
        );
        let signing_key = config.signing_key()?;
        let gate = Gate::builder(
            http.clone(),
            config.did.clone(),
            signing_key.clone(),
            config.deliberi_url.trim_end_matches('/'),
            config.deliberi_did.clone(),
        )
        .require_verified_email(config.require_verified_email)
        .max_delegate_accounts(config.max_delegate_accounts)
        .build();
        Ok(Self {
            config: Arc::new(RuntimeConfig {
                did: config.did.clone(),
                tranquil_url: config.tranquil_url.trim_end_matches('/').into(),
                signing_key,
            }),
            http,
            auth: ServiceAuthConfig::new(Did::new_owned(config.tranquil_did.clone())?, directory),
            gate: Arc::new(gate),
            creation: Arc::new(Mutex::new(())),
        })
    }
}

impl AtprotoService for App {
    type Resolver = Directory;
    fn resolver(&self) -> &Directory {
        self.auth.resolver()
    }
    async fn verify_claims(
        &self,
        claims: &ServiceAuthClaims,
    ) -> Result<Verified, ServiceAuthError> {
        if claims.lxm.as_ref().map(|v| v.as_str()) != Some("farm.tranquil.delegation.createAccount")
        {
            return Err(ServiceAuthError::MethodBindingRequired);
        }
        ClaimsPolicy::from(&self.auth)
            .require_lxm(true)
            .check(claims, UnixMicros::new(now() * 1_000_000))
            .await
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_secs()
}

pub(crate) struct Error(StatusCode, &'static str);
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}
pub(crate) fn upstream(e: impl std::fmt::Display) -> Error {
    tracing::warn!(error = %e, "upstream request failed");
    Error(StatusCode::BAD_GATEWAY, "UpstreamUnavailable")
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        if let Some(status) = error.status()
            && status.is_client_error()
        {
            return Self(status, "UpstreamRejected");
        }
        upstream(error)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CreateInput {
    handle: String,
    list_service_auth: String,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    did: String,
    handle: String,
    #[serde(default)]
    controller_did: String,
}

impl App {
    async fn create(&self, actor: &str, token: &str, input: CreateInput) -> Result<Account, Error> {
        let _guard = self.creation.lock().await;
        let cfg = &self.config;

        self.gate
            .check(actor, &input.list_service_auth, &cfg.tranquil_url)
            .await?;

        let mut account: Account = self
            .http
            .post(format!(
                "{}/xrpc/_delegation.createDelegatedAccount",
                cfg.tranquil_url
            ))
            .bearer_auth(token)
            .json(&json!({"handle": input.handle, "controllerScopes": OWNER}))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        account.controller_did = actor.to_owned();
        tracing::info!(controller = actor, did = %account.did, "created delegated account");
        Ok(account)
    }
}

async fn create(
    State(app): State<App>,
    ExtractAnyServiceAuth(claims, token): ExtractAnyServiceAuth,
    Json(input): Json<CreateInput>,
) -> Result<Json<Account>, Error> {
    if input.handle.is_empty() || input.handle.len() > 253 || input.handle.trim() != input.handle {
        return Err(Error(StatusCode::BAD_REQUEST, "InvalidHandle"));
    }
    // list_service_auth is forwarded to Tranquil unchanged; Tranquil verifies
    // its signature, audience, method, and expiry.
    tokio::spawn(async move { app.create(claims.iss.as_str(), &token, input).await })
        .await
        .map_err(upstream)?
        .map(Json)
}

async fn did_document(State(app): State<App>) -> Json<Value> {
    let did = &app.config.did;
    let mut key = vec![0xe7, 0x01]; // secp256k1-pub multicodec
    key.extend_from_slice(
        app.config
            .signing_key
            .verifying_key()
            .to_encoded_point(true)
            .as_bytes(),
    );
    Json(json!({
        "@context": ["https://www.w3.org/ns/did/v1"],
        "id": did,
        "verificationMethod": [
            {
                "id": format!("{did}#atproto"),
                "type": "Multikey",
                "controller": did,
                "publicKeyMultibase": format!("z{}", bs58::encode(key).into_string())
            }
        ]
    }))
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

pub fn router(app: App) -> Router {
    Router::new()
        .route("/xrpc/_health", get(health))
        .route("/.well-known/did.json", get(did_document))
        .route("/xrpc/sh.tangled.delegation.createAccount", post(create))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(app)
}

#[cfg(test)]
mod tests;
