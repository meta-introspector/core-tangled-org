use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::HeaderMap;
use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, RefName, ServiceDid, UnixSeconds, Visibility};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, OnceCell};
use url::Url;

use crate::error::XrpcError;
use crate::{Method, XrpcState, bearer, decode, map_verify_error, plc, run_blocking};

use super::{PostError, method, post};

pub(crate) const REGISTER_ROUTE: &str = "/xrpc/org.tangled.space.registerNotify";
const CONFIRM: &str = "org.tangled.space.confirmNotify";
const REGISTRATIONS_REF: &str = "refs/knot/notify-registrations";
const RETIRE_AFTER_SECS: i64 = 24 * 60 * 60;
const PER_INDEXER: usize = 16;

fn registrations_ref() -> RefName {
    RefName::new(REGISTRATIONS_REF).expect("the registrations ref name parses")
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(super) struct Recipient {
    pub(super) indexer: ServiceDid,
    pub(super) generation: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    generation: String,
    endpoint: Url,
    token_hash: [u8; 32],
    failing_since: Option<UnixSeconds>,
}

impl Entry {
    fn recipient(&self, indexer: &ServiceDid) -> Recipient {
        Recipient {
            indexer: indexer.clone(),
            generation: self.generation.clone(),
        }
    }
}

type Registry = BTreeMap<ServiceDid, Vec<Entry>>;
type Update = Option<(Registry, Vec<Recipient>)>;

#[derive(Default)]
pub(super) struct Registrations(OnceCell<Arc<Mutex<Registry>>>);

impl Registrations {
    async fn open<H: HttpTransport, C: Clock>(
        &self,
        state: &Arc<XrpcState<H, C>>,
    ) -> Result<&Arc<Mutex<Registry>>, XrpcError> {
        self.0
            .get_or_try_init(|| {
                let state = Arc::clone(state);
                async move {
                    let saved = run_blocking(move || {
                        let meta = state.repos.open_meta(&state.knot_did)?;
                        plc::load::<Registry>(&meta, &registrations_ref())
                    })
                    .await?;
                    Ok(Arc::new(Mutex::new(saved.unwrap_or_default())))
                }
            })
            .await
    }

    async fn update<H: HttpTransport, C: Clock>(
        &self,
        state: &Arc<XrpcState<H, C>>,
        edit: impl FnOnce(&Registry) -> Result<Update, XrpcError>,
    ) -> Result<bool, XrpcError> {
        let mut saved = Arc::clone(self.open(state).await?).lock_owned().await;
        let Some((next, retired)) = edit(&saved)? else {
            return Ok(false);
        };
        // move `saved` into `run_blocking` so dropping the future can't unlock mid-write
        let state = Arc::clone(state);
        run_blocking(move || {
            let meta = state.repos.open_meta(&state.knot_did)?;
            plc::store(&meta, &registrations_ref(), Some(&next))?;
            *saved = next;
            state.notify.retire(retired);
            Ok(true)
        })
        .await
    }

    pub(super) async fn recipients<H: HttpTransport, C: Clock>(
        &self,
        state: &Arc<XrpcState<H, C>>,
        indexers: &[ServiceDid],
    ) -> Result<(Vec<Recipient>, usize), XrpcError> {
        let saved = self.open(state).await?.lock().await;
        let mut recipients = Vec::new();
        let mut unregistered = 0;
        for did in indexers {
            match saved.get(did) {
                Some(entries) => {
                    recipients.extend(entries.iter().map(|entry| entry.recipient(did)))
                }
                None => unregistered += 1,
            }
        }
        Ok((recipients, unregistered))
    }

    pub(super) async fn endpoint<H: HttpTransport, C: Clock>(
        &self,
        state: &Arc<XrpcState<H, C>>,
        recipient: &Recipient,
    ) -> Result<Option<Url>, XrpcError> {
        let saved = self.open(state).await?.lock().await;
        Ok(entries(&saved, &recipient.indexer)
            .iter()
            .find(|entry| entry.generation == recipient.generation)
            .map(|entry| entry.endpoint.clone()))
    }

    pub(super) async fn heard<H: HttpTransport, C: Clock>(
        &self,
        state: &Arc<XrpcState<H, C>>,
        recipient: &Recipient,
        success: bool,
    ) -> Result<(), XrpcError> {
        self.update(state, |saved| {
            let Some((pos, entry)) = entries(saved, &recipient.indexer)
                .iter()
                .enumerate()
                .find(|(_, entry)| entry.generation == recipient.generation)
            else {
                return Ok(None);
            };
            let now = state.now();
            let expired = !success
                && entry
                    .failing_since
                    .is_some_and(|since| since.saturating_add_secs(RETIRE_AFTER_SECS) <= now);
            if !expired && success == entry.failing_since.is_none() {
                return Ok(None);
            }
            let mut next = saved.clone();
            let entries = next
                .get_mut(&recipient.indexer)
                .expect("found the registration above");
            let retired = if expired {
                entries.remove(pos);
                if entries.is_empty() {
                    next.remove(&recipient.indexer);
                }
                vec![recipient.clone()]
            } else {
                entries[pos].failing_since = (!success).then_some(now);
                Vec::new()
            };
            Ok(Some((next, retired)))
        })
        .await
        .map(|_| ())
    }

    pub(super) async fn snapshot<H: HttpTransport, C: Clock>(
        &self,
        state: &Arc<XrpcState<H, C>>,
    ) -> Result<BTreeMap<ServiceDid, Vec<Recipient>>, XrpcError> {
        let saved = self.open(state).await?.lock().await;
        Ok(saved
            .iter()
            .map(|(did, entries)| {
                (
                    did.clone(),
                    entries.iter().map(|entry| entry.recipient(did)).collect(),
                )
            })
            .collect())
    }

    pub(super) async fn prune<'a, H: HttpTransport, C: Clock>(
        &self,
        state: &Arc<XrpcState<H, C>>,
        registered: impl Iterator<Item = &'a ServiceDid>,
    ) -> Result<Vec<Recipient>, XrpcError> {
        let unlisted: Vec<_> = registered
            .filter(|did| listed(state, &AccountDid::from(*did)) == Resolved::Ready(false))
            .collect();
        if unlisted.is_empty() || !state.index.indexer_lists_ready() {
            return Ok(Vec::new());
        }
        let mut retired = Vec::new();
        self.update(state, |saved| {
            let removed: Vec<_> = unlisted
                .into_iter()
                .filter(|did| listed(state, &AccountDid::from(*did)) == Resolved::Ready(false))
                .collect();
            for did in &removed {
                retired.extend(entries(saved, did).iter().map(|entry| entry.recipient(did)));
            }
            if retired.is_empty() {
                return Ok(None);
            }
            let mut next = saved.clone();
            for did in removed {
                next.remove(did);
            }
            Ok(Some((next, retired.clone())))
        })
        .await?;
        Ok(retired)
    }
}

fn entries<'a>(saved: &'a Registry, did: &ServiceDid) -> &'a [Entry] {
    saved.get(did).map(Vec::as_slice).unwrap_or_default()
}

fn listed(state: &XrpcState<impl HttpTransport, impl Clock>, did: &AccountDid) -> Resolved<bool> {
    if state.indexers.get(did).is_some() {
        return Resolved::Ready(true);
    }
    let mut warming = false;
    for repo in state.index.repos_listing(did) {
        match state.index.visibility_of(&repo) {
            Resolved::Ready(Some(Visibility::Private)) => {
                match state.index.indexer_on(&repo, did) {
                    Resolved::Ready(Some(_)) => return Resolved::Ready(true),
                    Resolved::Ready(None) => (),
                    Resolved::Warming => warming = true,
                }
            }
            Resolved::Warming => warming = true,
            Resolved::Ready(_) => (),
        }
    }
    if warming {
        Resolved::Warming
    } else {
        Resolved::Ready(false)
    }
}

fn require_listed(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    did: &AccountDid,
    saved: &Registry,
) -> Result<(), XrpcError> {
    let known = state.indexers.get(did).is_some() || saved.contains_key(&ServiceDid::from(did));
    let admission = if known && !state.index.indexer_lists_ready() {
        Resolved::Warming
    } else {
        listed(state, did)
    };
    match admission {
        Resolved::Ready(true) => Ok(()),
        Resolved::Warming if known => Err(crate::reads::warming_for("indexer lists")),
        _ => {
            tracing::warn!(
                indexer = did.as_str(),
                "an unlisted indexer tried to register for notices"
            );
            Err(XrpcError::forbidden(
                "only listed indexers can register for notices",
            ))
        }
    }
}

fn full() -> XrpcError {
    XrpcError::conflict(format!(
        "this indexer already has {PER_INDEXER} responding notify endpoints"
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterInput {
    endpoint: String,
    token: String,
}

#[derive(Deserialize)]
struct Confirmed {
    challenge: String,
}

pub(crate) async fn register<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    route: Method,
    body: Bytes,
) -> Result<Json<Value>, XrpcError> {
    let proof = state
        .atproto
        .verify_service_jwt(&bearer(&headers)?, route.nsid())
        .await
        .map_err(map_verify_error)?;
    let registrations = &state.notify.registrations;
    {
        let saved = registrations.open(&state).await?.lock().await;
        require_listed(&state, proof.did(), &saved)?;
    }
    let RegisterInput { endpoint, token } = decode(&body)?;
    if endpoint.len() > 2048 || token.len() > 128 {
        return Err(XrpcError::invalid_request(
            "the notify endpoint or token is too long",
        ));
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(&token)
        .ok()
        .filter(|bytes| bytes.len() >= 16)
        .ok_or_else(|| {
            XrpcError::invalid_request(
                "the notify token must be at least 16 bytes in unpadded base64url",
            )
        })?;
    let token_hash: [u8; 32] = Sha256::digest(bytes).into();
    let endpoint = knot_atproto::notify_endpoint(&endpoint)
        .map_err(|error| XrpcError::invalid_request(error.to_string()))?;
    let did = ServiceDid::from(proof.did());
    let before = {
        let saved = registrations.open(&state).await?.lock().await;
        let live = entries(&saved, &did);
        match live.iter().find(|entry| entry.endpoint == endpoint) {
            Some(entry) if entry.token_hash == token_hash => {
                return Ok(Json(json!({"created": false})));
            }
            Some(entry) => Some(entry.generation.clone()),
            None if live.len() >= PER_INDEXER
                && live.iter().all(|entry| entry.failing_since.is_none()) =>
            {
                return Err(full());
            }
            None => None,
        }
    };

    let mut random = [0; 32];
    state.entropy.fill(&mut random);
    let challenge = URL_SAFE_NO_PAD.encode(random);
    let confirm = serde_json::to_vec(&json!({"token": token, "challenge": challenge}))
        .expect("confirmation contains only JSON strings")
        .into();
    let refused = || XrpcError::invalid_request("the endpoint didn't confirm the notify token");
    let answer = post(
        &state,
        &did,
        &endpoint,
        &method(CONFIRM),
        confirm,
        super::DELIVERY_TIMEOUT,
    )
    .await
    .map_err(|error| match error {
        PostError::Signer(error) => XrpcError::internal(error),
        _ => refused(),
    })?;
    if !serde_json::from_slice::<Confirmed>(&answer)
        .is_ok_and(|answer| answer.challenge == challenge)
    {
        return Err(refused());
    }

    let created = registrations
        .update(&state, |saved| {
            require_listed(&state, proof.did(), saved)?;
            let live = entries(saved, &did);
            let current = live.iter().find(|entry| entry.endpoint == endpoint);
            if current.is_some_and(|entry| entry.token_hash == token_hash) {
                return Ok(None);
            }
            if current.map(|entry| &entry.generation) != before.as_ref() {
                return Err(XrpcError::conflict(
                    "the notify endpoint changed during confirmation, try again",
                ));
            }
            let mut next = saved.clone();
            let entries = next.entry(did.clone()).or_default();
            let mut retired = Vec::new();
            entries.retain(|entry| {
                let remove = entry.endpoint == endpoint;
                if remove {
                    retired.push(entry.recipient(&did));
                }
                !remove
            });
            if entries.len() >= PER_INDEXER {
                let Some((pos, _)) = entries
                    .iter()
                    .enumerate()
                    .filter_map(|(pos, entry)| entry.failing_since.map(|since| (pos, since)))
                    .min_by_key(|(_, since)| *since)
                else {
                    return Err(full());
                };
                retired.push(entries.remove(pos).recipient(&did));
            }
            entries.push(Entry {
                generation: challenge,
                endpoint,
                token_hash,
                failing_since: None,
            });
            Ok(Some((next, retired)))
        })
        .await?;
    Ok(Json(json!({"created": created})))
}
