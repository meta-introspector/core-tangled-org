use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use knot_acl::ReadGrant;
use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, Datetime, DidService, Nsid, RepoDid};
use serde_json::{Map, Value};
use service_jwt::link::{self, Canonical, Download, Link};

use crate::XrpcState;
use crate::authorize_push;
use crate::decode;
use crate::error::XrpcError;
use crate::links::LINKABLE;
use crate::out::datetime_of;
use crate::reads::{require_hosted, warming, warming_for};
use knot_atproto::{JwtNonce, RepoTokenExpiry};

pub(crate) const MINT_TOKEN_ROUTE: &str = "/xrpc/org.tangled.repo.mintToken";

const MINT_DENIED: &str = "A repo token grants the same authority as a push, and \
     you aren't on the roster; please ask the repo owner to add you as a collaborator, \
     or a knot admin to act for you.";

const WRONG_SPINDLE: &str = "This token only goes to the spindle this repo names.";
const WRONG_INDEXER: &str = "This token only goes to an indexer this repo allows.";

const SPINDLE_REPO_READS: &[&str] = &[
    "org.tangled.ci.getPipeline",
    "org.tangled.ci.getWorkflowDefinition",
    "org.tangled.ci.listWorkflowDefinitions",
    "org.tangled.ci.queryPipelines",
    "org.tangled.ci.subscribePipelineLogs",
];

const SPINDLE_REPO_PUSH_METHODS: &[&str] = &[
    "org.tangled.ci.approvePipeline",
    "org.tangled.ci.cancelPipeline",
    "org.tangled.ci.retryPipeline",
    "org.tangled.event.notifyEvent",
    "org.tangled.secret.addSecret",
    "org.tangled.secret.listSecrets",
    "org.tangled.secret.removeSecret",
    "org.tangled.webhook.createWebhook",
    "org.tangled.webhook.deleteWebhook",
    "org.tangled.webhook.listWebhookDeliveries",
    "org.tangled.webhook.listWebhooks",
    "org.tangled.webhook.retryWebhookDelivery",
    "org.tangled.webhook.updateWebhook",
];

#[derive(serde::Deserialize)]
struct MintTokenInput {
    repo: RepoDid,
    aud: DidService,
    lxm: Nsid,
    exp: i64,
}

#[derive(serde::Serialize)]
struct MintTokenOutput {
    token: knot_atproto::ServiceJwt,
}

async fn pusher<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
) -> Result<(AccountDid, ReadGrant), XrpcError> {
    let authed = state
        .authenticate_write_for_repo(headers, method, &repo)
        .await?;
    let (actor, viewer) = crate::actor_and_viewer(authed);
    let hosted = require_hosted(state, repo, &viewer)?;
    authorize_push(state, &actor, &hosted, MINT_DENIED).await?;
    Ok((actor, hosted))
}

async fn reader<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    headers: &HeaderMap,
    method: &crate::Method,
    repo: RepoDid,
    lxm: &Nsid,
) -> Result<(AccountDid, ReadGrant), XrpcError> {
    let (actor, viewer) = state
        .authenticate_reader_for_repo(headers, method, &repo, lxm)
        .await?;
    let hosted = require_hosted(state, repo, &viewer)?;
    Ok((actor, hosted))
}

fn authorize_audience(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    repo: &RepoDid,
    audience: &DidService,
    method: &Nsid,
) -> Result<(), XrpcError> {
    if SPINDLE_REPO_READS.contains(&method.as_str())
        || SPINDLE_REPO_PUSH_METHODS.contains(&method.as_str())
    {
        return match state.index.spindle_of(repo) {
            Resolved::Ready(Some(named)) if named.as_str() == audience.as_str() => Ok(()),
            Resolved::Ready(_) => Err(XrpcError::forbidden(WRONG_SPINDLE)),
            Resolved::Warming => Err(warming()),
        };
    }

    let indexer =
        AccountDid::new(audience.as_str()).map_err(|_| XrpcError::forbidden(WRONG_INDEXER))?;
    match state.index.indexer_on(repo, &indexer) {
        Resolved::Ready(Some(_)) => Ok(()),
        Resolved::Ready(None) => Err(XrpcError::forbidden(WRONG_INDEXER)),
        Resolved::Warming => Err(warming_for("indexer lists")),
    }
}

pub(crate) async fn mint_token<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let MintTokenInput {
        repo,
        aud,
        lxm,
        exp,
    } = decode(&body)?;
    let spindle_read = SPINDLE_REPO_READS.contains(&lxm.as_str());
    let (actor, hosted) = if spindle_read {
        reader(&state, &headers, &method, repo, &lxm).await?
    } else {
        pusher(&state, &headers, &method, repo).await?
    };
    let repo = hosted.repo();
    authorize_audience(&state, repo, &aud, &lxm)?;

    let now = state.now();
    let expires_at = RepoTokenExpiry::mint(exp, now)
        .map_err(|rejected| XrpcError::invalid_request(rejected.to_string()))?;

    let mut entropy = [0u8; 16];
    state.entropy.fill(&mut entropy);
    let nonce = JwtNonce::from_entropy(entropy);

    let signer = state.secrets.signer(&state.knot_did)?;
    let token = knot_atproto::mint_repo_token(
        &signer,
        knot_atproto::RepoTokenRequest {
            repo,
            audience: &aud,
            method: &lxm,
            nonce: &nonce,
            controller: &actor,
            now,
            expires_at,
        },
    );

    tracing::info!(
        route = MINT_TOKEN_ROUTE,
        repo = repo.as_str(),
        actor = actor.as_str(),
        jti = nonce.as_str(),
        aud = aud.as_str(),
        lxm = lxm.as_str(),
        "minted a repo token"
    );

    Ok(Json(MintTokenOutput { token }).into_response())
}

pub(crate) const MINT_LINK_ROUTE: &str = "/xrpc/org.tangled.repo.mintLink";

const MAX_LINK_QUERY_BYTES: usize = 4096;
const MAX_LINK_PAIRS: usize = 32;

#[derive(serde::Deserialize)]
struct MintLinkInput {
    repo: RepoDid,
    method: Nsid,
    params: Map<String, Value>,
    download: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MintLinkOutput {
    url: String,
    expires_at: Datetime,
}

fn link_pairs(params: Map<String, Value>) -> Result<Vec<(String, String)>, XrpcError> {
    let scalar = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) if !number.is_f64() => Some(number.to_string()),
        _ => None,
    };
    let mut pairs = Vec::new();
    for (name, value) in params {
        if name.is_empty() || name == service_jwt::names::LINK_PARAM {
            return Err(XrpcError::invalid_request(format!(
                "A link param can't be named {name:?}."
            )));
        }
        let values = match value {
            Value::Array(items) => items,
            single => vec![single],
        };
        for value in &values {
            let text = scalar(value).ok_or_else(|| {
                XrpcError::invalid_request(format!(
                    "Param {name} has to be a string, an integer, a boolean, or a list of those."
                ))
            })?;
            pairs.push((name.clone(), text));
        }
    }
    Ok(pairs)
}

// runs ahead of repo lookup because every repo must return the same 400
fn link_query(params: Map<String, Value>) -> Result<Canonical, XrpcError> {
    let query = Canonical::from_pairs(link_pairs(params)?);
    if query.pairs() > MAX_LINK_PAIRS || query.query().len() > MAX_LINK_QUERY_BYTES {
        return Err(XrpcError::invalid_request(format!(
            "A link takes at most {MAX_LINK_PAIRS} params and {MAX_LINK_QUERY_BYTES} bytes of query."
        )));
    }
    Ok(query)
}

pub(crate) async fn mint_link<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let MintLinkInput {
        repo,
        method: read,
        params,
        download,
    } = decode(&body)?;
    let git = read.as_str() == link::GIT_METHOD;
    if git && (!params.is_empty() || download.is_some()) {
        return Err(XrpcError::invalid_request(
            "a git read link takes no params or download name",
        ));
    }
    if !git && !LINKABLE.contains(&read.as_str()) {
        return Err(XrpcError::invalid_request(format!(
            "{read} isn't a method a link can open."
        )));
    }
    let query = link_query(params)?;
    let download = download
        .as_deref()
        .map(Download::new)
        .transpose()
        .map_err(|rejected| XrpcError::invalid_request(rejected.to_string()))?;

    let authed = state
        .authenticate_write_for_repo(&headers, &method, &repo)
        .await?;
    let (actor, viewer) = crate::actor_and_viewer(authed);
    let hosted = require_hosted(&state, repo, &viewer)?;

    let now = state.now();
    let signer = state.secrets.signer(&state.knot_did)?;
    let token = knot_atproto::mint_link(
        &signer,
        &Link {
            knot: state.knot_did.as_str(),
            member: actor.as_str(),
            repo: hosted.repo().as_str(),
            method: read.as_str(),
            query: &query,
            download,
            now: now.get() as u64,
        },
    );
    if git {
        let mut url =
            url::Url::parse(state.knot_service_url.as_str()).expect("knot service url is valid");
        url.set_path(hosted.repo().as_str());
        url.set_username("x-access-token")
            .expect("knot service url has a host");
        url.set_password(Some(&token))
            .expect("knot service url has a host");
        let url = url.to_string();
        let expires_at = datetime_of(now.saturating_add_secs(link::GIT_LIFETIME_SECS as i64));
        return Ok((
            [(http::header::CACHE_CONTROL, "no-store")],
            Json(MintLinkOutput { url, expires_at }),
        )
            .into_response());
    }
    let joined = match query.query().is_empty() {
        true => String::new(),
        false => format!("{}&", query.query()),
    };
    let url = format!(
        "{}/xrpc/{read}?{joined}token={token}",
        state.knot_service_url.as_str()
    );

    tracing::info!(
        route = MINT_LINK_ROUTE,
        repo = hosted.repo().as_str(),
        actor = actor.as_str(),
        method = read.as_str(),
        "minted a link"
    );

    Ok(Json(MintLinkOutput {
        url,
        expires_at: datetime_of(now.saturating_add_secs(link::LIFETIME_SECS as i64)),
    })
    .into_response())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_link_reads_params_the_way_a_handler_does() {
        let params = json!({ "limit": 5, "all": true, "tag": ["b", "a"], "ref": "main" });
        let read = link_pairs(params.as_object().unwrap().clone()).unwrap();
        let values = |wanted: &str| -> Vec<&str> {
            read.iter()
                .filter(|(name, _)| name == wanted)
                .map(|(_, value)| value.as_str())
                .collect()
        };
        assert_eq!(values("limit"), ["5"]);
        assert_eq!(values("all"), ["true"]);
        assert_eq!(values("ref"), ["main"]);
        assert_eq!(values("tag"), ["b", "a"]);
    }
}
