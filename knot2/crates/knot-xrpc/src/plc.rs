use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use knot_atproto::AtprotoError;
use knot_atproto::RepoTarget;
use knot_git::Repo;
use knot_runtime::{Clock, HttpTransport};
use knot_types::RefName;
use knot_types::RepoDid;
use knot_types::UnixMicros;

use crate::XrpcState;
use crate::error::XrpcError;

const PENDING_REF: &str = "refs/atproto/plc/pending";
const DELETED_REF: &str = "refs/atproto/deleted";

fn pending_ref() -> RefName {
    RefName::new(PENDING_REF).expect("the pending queue's ref name parses")
}

fn deleted_ref() -> RefName {
    RefName::new(DELETED_REF).expect("the tombstone list's ref name parses")
}

pub const STATUS_DELETED: &str = "deleted";
const PLC_TOMBSTONE_TYPE: &str = "plc_tombstone";
const SWEEP_INTERVAL: Duration = Duration::from_secs(5);
const SUBMIT_GAP: Duration = Duration::from_millis(250);
const BACKOFF_BASE_MICROS: u64 = 30_000_000;
const BACKOFF_CAP_MICROS: u64 = 60 * 60 * 1_000_000;
pub(crate) const MAX_ATTEMPTS: u32 = 12;

#[derive(Debug, Serialize, Deserialize)]
pub struct PendingGenesis {
    pub did: RepoDid,
    pub operation: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DeletedAccount {
    did: String,
    deleted_at_micros: u64,
}

pub(crate) fn load<T: for<'de> Deserialize<'de>>(
    repo: &Repo,
    name: &RefName,
) -> Result<Option<T>, XrpcError> {
    let Some(oid) = repo.find_ref(name).map_err(XrpcError::from)? else {
        return Ok(None);
    };
    let object = repo
        .git()
        .find_object(oid.object_id())
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    serde_json::from_slice(&object.detach().data)
        .map(Some)
        .map_err(|error| XrpcError::internal(error.to_string()))
}

pub(crate) fn store<T: Serialize>(
    repo: &Repo,
    name: &RefName,
    value: Option<&T>,
) -> Result<(), XrpcError> {
    let new = value
        .map(|value| {
            serde_json::to_vec(value)
                .map_err(|error| XrpcError::internal(error.to_string()))
                .and_then(|bytes| {
                    repo.git()
                        .write_blob(&bytes)
                        .map(|blob| knot_types::Oid::from(blob.detach()))
                        .map_err(|error| XrpcError::internal(error.to_string()))
                })
        })
        .transpose()?;
    let update = match (new, repo.find_ref(name).map_err(XrpcError::from)?) {
        (Some(new), Some(old)) => knot_git::RefUpdate::Update {
            name: name.clone(),
            old,
            new,
        },
        (Some(new), None) => knot_git::RefUpdate::Create {
            name: name.clone(),
            new,
        },
        (None, None) => return Ok(()),
        (None, Some(old)) => knot_git::RefUpdate::Delete {
            name: name.clone(),
            old,
        },
    };
    repo.update_ref(&update).map_err(XrpcError::from)
}

fn edit_list<T, F>(repo: &Repo, name: &RefName, edit: F) -> Result<(), XrpcError>
where
    T: for<'de> Deserialize<'de> + Serialize + Default,
    F: FnOnce(&mut T) -> bool,
{
    let mut entries = load::<T>(repo, name)?.unwrap_or_default();
    if edit(&mut entries) {
        store(repo, name, Some(&entries))
    } else {
        Ok(())
    }
}

pub fn pending_entries(meta: &Repo) -> Result<Vec<PendingGenesis>, XrpcError> {
    Ok(load(meta, &pending_ref())?.unwrap_or_default())
}

pub fn enqueue_pending_genesis(meta: &Repo, entry: PendingGenesis) -> Result<(), XrpcError> {
    edit_list(
        meta,
        &pending_ref(),
        move |entries: &mut Vec<PendingGenesis>| {
            entries.retain(|existing| existing.did != entry.did);
            entries.push(entry);
            true
        },
    )
}

pub fn drop_pending_genesis(meta: &Repo, did: &RepoDid) -> Result<bool, XrpcError> {
    edit_list(meta, &pending_ref(), |entries: &mut Vec<PendingGenesis>| {
        let before = entries.len();
        entries.retain(|entry| entry.did != *did);
        entries.len() != before
    })
    .map(|()| true)
}

pub fn record_deletion(
    meta: &Repo,
    did: &RepoDid,
    deleted_at: UnixMicros,
) -> Result<(), XrpcError> {
    edit_list(
        meta,
        &deleted_ref(),
        |accounts: &mut Vec<DeletedAccount>| {
            accounts.retain(|account| account.did != did.as_str());
            accounts.push(DeletedAccount {
                did: did.as_str().to_owned(),
                deleted_at_micros: deleted_at.get(),
            });
            true
        },
    )
}

pub fn deleted_dids(meta: &Repo) -> Result<BTreeSet<RepoDid>, XrpcError> {
    load::<Vec<DeletedAccount>>(meta, &deleted_ref())?
        .unwrap_or_default()
        .into_iter()
        .map(|account| RepoDid::new(account.did))
        .collect::<Result<_, _>>()
        .map_err(|_| XrpcError::internal("Deletion tombstone has a did that won't parse"))
}

pub fn deleted_accounts(meta: &Repo) -> Result<Vec<(RepoDid, UnixMicros)>, XrpcError> {
    load::<Vec<DeletedAccount>>(meta, &deleted_ref())?
        .unwrap_or_default()
        .into_iter()
        .map(|account| {
            RepoDid::new(account.did).map(|did| (did, UnixMicros::new(account.deleted_at_micros)))
        })
        .collect::<Result<_, _>>()
        .map_err(|_| XrpcError::internal("Deletion tombstone has a did that won't parse"))
}

pub(crate) async fn with_meta<T, Q>(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    query: Q,
) -> Result<T, XrpcError>
where
    T: Send + 'static,
    Q: FnOnce(&Repo) -> Result<T, XrpcError> + Send + 'static,
{
    let cob_locks = Arc::clone(&state.cob_locks);
    let (repos, knot) = (state.repos.clone(), state.knot_did.clone());
    crate::run_blocking(move || {
        let _guard = cob_locks.meta();
        query(&repos.open_meta(&knot)?)
    })
    .await
}

async fn clear_pending(state: &XrpcState<impl HttpTransport, impl Clock>, did: &RepoDid) {
    let wanted = did.clone();
    let _ = with_meta(state, move |meta| drop_pending_genesis(meta, &wanted)).await;
}

pub(crate) async fn is_deleted(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    did: &RepoDid,
) -> Result<bool, XrpcError> {
    let wanted = did.clone();
    with_meta(state, move |meta| {
        deleted_dids(meta).map(|set| set.contains(&wanted))
    })
    .await
}

#[derive(Clone, Copy)]
pub(crate) struct Waiter {
    attempts: u32,
    due_at_micros: UnixMicros,
}

#[derive(Default)]
pub(crate) struct SweepMemory {
    pub(crate) settled: HashSet<RepoDid>,
    pub(crate) waiting: HashMap<RepoDid, Waiter>,
}

impl SweepMemory {
    fn is_due(&self, did: &RepoDid, now_micros: UnixMicros) -> bool {
        self.waiting
            .get(did)
            .is_none_or(|waiter| now_micros >= waiter.due_at_micros)
    }

    #[cfg(test)]
    pub(crate) fn is_given_up(&self, did: &str) -> bool {
        self.waiting.iter().any(|(key, waiter)| {
            key.as_str() == did && waiter.due_at_micros == UnixMicros::new(u64::MAX)
        })
    }

    fn schedule(&mut self, did: &RepoDid, now_micros: UnixMicros) -> u32 {
        let waiter = self.waiting.entry(did.clone()).or_insert(Waiter {
            attempts: 0,
            due_at_micros: UnixMicros::new(0),
        });
        waiter.attempts = waiter.attempts.saturating_add(1);
        waiter.due_at_micros = UnixMicros::new(
            now_micros.get().saturating_add(
                BACKOFF_BASE_MICROS
                    .saturating_mul(1u64 << waiter.attempts.saturating_sub(1).min(7))
                    .min(BACKOFF_CAP_MICROS),
            ),
        );
        let attempts = waiter.attempts;
        if attempts >= MAX_ATTEMPTS {
            tracing::error!(
                repo = %did,
                "plc reconciler gave up on this repository, after {MAX_ATTEMPTS} failed attempts"
            );
            self.give_up_on(did);
        }
        attempts
    }
    fn give_up_on(&mut self, did: &RepoDid) {
        self.waiting.insert(
            did.clone(),
            Waiter {
                attempts: MAX_ATTEMPTS + 1,
                due_at_micros: UnixMicros::new(u64::MAX),
            },
        );
    }

    fn settle(&mut self, did: &RepoDid) {
        self.settled.insert(did.clone());
        self.waiting.remove(did);
    }

    fn clear(&mut self, did: &RepoDid) {
        self.waiting.remove(did);
    }
}

enum Outcome {
    Settled,
    Submitted,
    Retriable(String),
    GivenUp(String),
}

pub async fn run_sweeper(
    state: Arc<XrpcState<impl HttpTransport, impl Clock>>,
    shutdown: tokio_util::sync::CancellationToken,
    sweep_width: usize,
) {
    let mut tick = tokio::time::interval(SWEEP_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let _first = tick.tick().await;
    let mut memory = SweepMemory::default();
    loop {
        tokio::select! {
            () = shutdown.cancelled() => return,
            _ = tick.tick() => sweep_tick(&state, &mut memory, sweep_width).await,
        }
    }
}

pub(crate) async fn sweep_tick(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    memory: &mut SweepMemory,
    sweep_width: usize,
) {
    let now_micros = state.atproto.now();
    let hosted = match state.index.hosted_repos() {
        Ok(hosted) => hosted,
        Err(error) => {
            tracing::error!(%error, "the plc sweep skips this tick");
            return;
        }
    };
    let candidates: Vec<RepoDid> = hosted
        .into_iter()
        .filter(RepoDid::is_plc)
        .filter(|did| !memory.settled.contains(did))
        .filter(|did| memory.is_due(did, now_micros))
        .collect();
    if candidates.is_empty() {
        return;
    }
    let knot_public = match state.secrets.public_key(&state.knot_did) {
        Ok(public) => public,
        Err(error) => {
            tracing::error!(
                %error,
                "the knot signer is unavailable, so this sweep ends before the first submission"
            );
            return;
        }
    };
    let target = RepoTarget::new(&knot_public, &state.knot_service_url);
    let target = &target;
    use futures::StreamExt as _;
    let mut reconciles = futures::stream::iter(candidates)
        .map(|did| async move {
            let outcome = reconcile(state, target, &did).await;
            (did, outcome)
        })
        .buffered(sweep_width);
    while let Some((did, outcome)) = reconciles.next().await {
        match outcome {
            Outcome::Settled => {
                memory.settle(&did);
                tracing::info!(repo = %did, "plc document matches the desired account shape");
            }
            Outcome::Submitted => {
                memory.clear(&did);
                tracing::info!(
                    repo = %did,
                    "plc operation accepted; verification lands on the next pass"
                );
            }
            Outcome::Retriable(message) => {
                if memory.schedule(&did, now_micros) <= 2 {
                    tracing::warn!(repo = %did, %message, "plc submission will retry");
                }
            }
            Outcome::GivenUp(message) => {
                memory.give_up_on(&did);
                tracing::error!(repo = %did, %message, "plc reconciler gave up on this repository");
            }
        }
        tokio::time::sleep(SUBMIT_GAP).await;
    }
}

async fn reconcile(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    target: &RepoTarget,
    did: &RepoDid,
) -> Outcome {
    let last_op = match state.atproto.last_plc_operation(did).await {
        Ok(Some(op)) => op,
        Ok(None) => return submit_genesis(state, did).await,
        Err(error) => return Outcome::Retriable(error.to_string()),
    };
    if last_op.get("type").and_then(Value::as_str) == Some(PLC_TOMBSTONE_TYPE) {
        return Outcome::GivenUp(format!(
            "{did} was tombstoned in the directory; its history is closed"
        ));
    }
    match target.satisfied_by(&last_op) {
        Ok(true) => {
            clear_pending(state, did).await;
            Outcome::Settled
        }
        Ok(false) => {
            let signer = match signer_for(state, target.knot_did_key(), &last_op, did) {
                Ok(signer) => signer,
                Err(outcome) => return outcome,
            };
            match knot_atproto::update_operation(&signer, &last_op, target) {
                Ok(update) => post(state, did, &update).await,
                Err(error) => Outcome::GivenUp(error.to_string()),
            }
        }
        Err(error) => Outcome::GivenUp(error.to_string()),
    }
}

async fn submit_genesis(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    did: &RepoDid,
) -> Outcome {
    let wanted = did.clone();
    match with_meta(state, move |meta| {
        Ok(pending_entries(meta)?
            .into_iter()
            .find(|entry| entry.did == wanted))
    })
    .await
    {
        Err(error) => Outcome::Retriable(format!("couldn't read the pending queue: {error}")),
        Ok(None) => {
            Outcome::GivenUp("directory has no operations and genesis isn't queued".to_owned())
        }
        Ok(Some(entry)) => post(state, did, &entry.operation).await,
    }
}

async fn post(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    did: &RepoDid,
    operation: &Value,
) -> Outcome {
    match state.atproto.submit_plc_operation(did, operation).await {
        Ok(()) => Outcome::Submitted,
        Err(AtprotoError::PlcSubmit { status, .. }) if !status.is_transient() => {
            Outcome::GivenUp(format!(
                "the directory rejected this operation with HTTP {status}; \
                 resubmitting identical bytes can't converge"
            ))
        }
        Err(error) => Outcome::Retriable(error.to_string()),
    }
}

fn signer_for(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    knot_did_key: &str,
    last_op: &Value,
    did: &RepoDid,
) -> Result<knot_runtime::K256Signer, Outcome> {
    let rotation_names_knot = last_op
        .get("rotationKeys")
        .and_then(Value::as_array)
        .is_some_and(|keys| keys.iter().any(|key| key.as_str() == Some(knot_did_key)));
    if rotation_names_knot {
        return state
            .secrets
            .signer(&state.knot_did)
            .map_err(|_| Outcome::GivenUp("Sealed knot signer is missing".to_owned()));
    }
    knot_types::KnotId::new(did.as_str())
        .ok()
        .and_then(|id| {
            state
                .secrets
                .signer(knot_secrets::SealedKeyId::from(&id))
                .ok()
        })
        .ok_or_else(|| {
            Outcome::GivenUp(format!(
                "{did} rotates on its migration per-repo key and none is sealed; \
                 point [atproto].repo_signing_keys at the migration archive"
            ))
        })
}

#[derive(serde::Deserialize)]
struct ArchivedKey {
    repo_did: String,
    key_type: String,
    secret_key_hex: String,
}

pub fn ingest_legacy_keys(
    secrets: &knot_secrets::SealedStore,
    archive: &Path,
) -> Result<usize, XrpcError> {
    let bytes = std::fs::read(archive)
        .map_err(|error| XrpcError::internal(format!("reading {}: {error}", archive.display())))?;
    let entries: Vec<ArchivedKey> =
        serde_json::from_slice(&bytes).map_err(|error| XrpcError::internal(error.to_string()))?;
    let provided = entries
        .into_iter()
        .filter_map(|entry| match archived_scalar(&entry) {
            Ok(pair) => Some(pair),
            Err(reason) => {
                tracing::warn!(
                    repo_did = %entry.repo_did,
                    %reason,
                    "skipped a row in the migration key archive"
                );
                None
            }
        });
    secrets
        .ingest(provided)
        .map_err(|error| XrpcError::internal(error.to_string()))
}

fn archived_scalar(
    entry: &ArchivedKey,
) -> Result<(knot_secrets::SealedKeyId, [u8; 32]), &'static str> {
    if entry.key_type != "k256" {
        return Err("unsupported key type");
    }
    let scalar = knot_types::decode_hex(&entry.secret_key_hex).ok_or("the secret key isn't hex")?;
    let scalar: [u8; 32] = scalar
        .try_into()
        .map_err(|_| "the secret key isn't a 32-byte scalar")?;
    let id = knot_types::KnotId::new(&entry.repo_did)
        .map_err(|_| "the repo DID isn't a knot identity")?;
    Ok((knot_secrets::SealedKeyId::from(&id), scalar))
}

#[cfg(test)]
mod backoff_tests {
    use super::*;

    #[test]
    fn backoff_doubles_to_3600_seconds_and_the_sweep_gives_up_on_the_twelfth_failure() {
        let mut memory = SweepMemory::default();
        let did = RepoDid::new("did:plc:nelpet").unwrap();
        for want_seconds in [30u64, 60, 120, 240, 480, 960, 1920, 3600, 3600, 3600, 3600] {
            memory.schedule(&did, UnixMicros::new(0));
            assert_eq!(
                memory.waiting[&did].due_at_micros.get() / 1_000_000,
                want_seconds
            );
        }
        memory.schedule(&did, UnixMicros::new(0));
        assert!(
            memory.is_given_up(did.as_str()),
            "Sweep gives up on repository at twelfth failure"
        );
    }

    #[test]
    fn the_sweep_gives_up_on_a_repository_after_five_hours_of_failing_at_every_due_time() {
        let mut memory = SweepMemory::default();
        let did = RepoDid::new("did:plc:nelpet").unwrap();
        let due_at_last_retry = (1..MAX_ATTEMPTS).fold(UnixMicros::new(0), |now, _| {
            memory.schedule(&did, now);
            memory.waiting[&did].due_at_micros
        });
        assert_eq!(
            (
                memory.is_given_up(did.as_str()),
                due_at_last_retry.get() / 1_000_000
            ),
            (false, 18_210),
            "the eleven delays sum to five hours, so the test asserts the arithmetic instead of sleeping"
        );
        memory.schedule(&did, due_at_last_retry);
        assert!(
            memory.is_given_up(did.as_str()),
            "Twelfth failure is where sweep gives up on repo"
        );
    }
}
