//! Write records to a knot and attest them.
//!
//! Issues, pull requests and comments live on the knot of the repository. A
//! write to a knot has two steps:
//!
//! 1. The SDK writes the record to the knot. It uses a service auth token from
//!    the PDS of the account.
//! 2. The SDK writes an attestation to the PDS of the account. The attestation
//!    says that the account wrote the record.
//!
//! If step 2 fails, the [`WritePolicy`] tells the SDK what to do:
//!
//! | [`OnExhausted`] | What the SDK does |
//! | --- | --- |
//! | [`Rollback`](OnExhausted::Rollback) | Removes the record, or puts back the old record. Returns [`Error::RolledBack`]. |
//! | [`Keep`](OnExhausted::Keep) | Keeps the record. Returns [`Attestation::Unattested`]. |
//! | [`Defer`](OnExhausted::Defer) | Keeps the record. Returns [`Attestation::Deferred`]. You attest it later with [`Writer::attest`]. |
//!
//! [`WritePolicy::strict`] is the default. It tries each step one time and rolls
//! back on failure.
//!
//! The handlers use this module for you. For example,
//! [`IssueHandler::create`](crate::issues::IssueHandler#method.create) writes an
//! issue with the policy of the client. Set the policy on the client, or on
//! one request with `policy()`:
//!
//! ```no_run
//! # async fn run(session: tangled::auth::PasswordSession) -> tangled::Result<()> {
//!
//! let tangled = tangled::Tangled::builder()
//!     .session(session)
//!     .write_policy(tangled::write::WritePolicy::retrying(4))
//!     .build();
//!
//! let core = tangled.resolve_repo("tangled.org", "core").await?;
//! let written = tangled
//!     .repo(core)
//!     .issues()
//!     .create()
//!     .title("It does not work")
//!     .policy(tangled::write::WritePolicy::strict())
//!     .send()
//!     .await?;
//! if let tangled::write::Attestation::Attested { uri } = &written.attestation {
//!     println!("{} is attested by {uri}", written.uri);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! To write a record that the handlers do not have, use a [`Writer`]:
//!
//! ```no_run
//! # async fn run(tangled: tangled::Tangled, repo: tangled::models::Repo) -> tangled::Result<()> {
//! let writer = tangled.writer(repo.knot()?)?;
//! let written = writer
//!     .create(&repo.did, "org.example.record", serde_json::json!({ "$type": "org.example.record" }))
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! The SDK does not send a create again if the knot possibly wrote the record. It
//! returns [`Error::MaybeWritten`].

pub mod policy;

use std::hash::{BuildHasher, Hasher, RandomState};
#[cfg(feature = "testing")]
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(feature = "testing")]
use std::time::Duration;

use jacquard_common::IntoStatic as _;
/// The patch of a `org.tangled.review.submitPatch` request, as the lexicon
/// generates it.
pub use lexicons::org_tangled::review::submit_patch::Patch as SubmitPatchInput;
use serde_json::json;

use policy::retry_with;
pub use policy::{
    Backoff, ConstantBuilder, ExponentialBuilder, OnExhausted, Retry, RetryOn, WritePolicy,
};

use crate::auth::Credentials;
use crate::client::{Tangled, base_url};
use crate::error::{Error, Result};
use crate::xrpc::{
    CREATE_RECORD, CreateRecord, DELETE_RECORD, DeleteRecord, GetRecord, MergeCommit, PUT_RECORD,
    PutRecord, RecordWritten,
};

const MERGE_COMMIT: &str = <MergeCommit as jacquard_common::xrpc::XrpcRequest>::NSID;
pub(crate) const RECEIVE_PACK: &str = "org.tangled.git.receivePack";
const SUBMIT_PATCH: &str = <lexicons::org_tangled::review::submit_patch::SubmitPatch as jacquard_common::xrpc::XrpcRequest>::NSID;

/// The NSID of the attestation collection.
pub const ATTESTATION_COLLECTION: &str = <lexicons::org_tangled::graph::attestation::Attestation as jacquard_common::types::collection::Collection>::NSID;
const EDITOR_FIELD: &str = "x-tngl-editor";

/// A step of a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The write to the knot.
    Knot,
    /// The write of the attestation to the PDS.
    Attest,
    /// The rollback of the write to the knot.
    Undo,
    /// The merge of a pull request.
    Merge,
}

impl Step {
    /// Returns a short name for the step, for a log or a progress message.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Knot => "knot write",
            Self::Attest => "attestation",
            Self::Undo => "rollback",
            Self::Merge => "merge",
        }
    }
}

/// A thing that happened during a write.
///
/// To receive these, give an [`Observe`] value to [`Writer::observed`].
#[cfg(feature = "testing")]
#[derive(Debug)]
pub enum Event<'a> {
    /// The SDK started an attempt.
    Attempt {
        /// The step.
        step: Step,
        /// The number of the attempt. The first attempt is 1.
        attempt: usize,
    },
    /// An attempt failed.
    Failed {
        /// The step.
        step: Step,
        /// The number of the attempt. The first attempt is 1.
        attempt: usize,
        /// The error.
        error: &'a Error,
    },
    /// The SDK waits, then starts a new attempt.
    Retrying {
        /// The step.
        step: Step,
        /// The time that the SDK waits.
        delay: Duration,
    },
    /// An attempt was successful.
    Done {
        /// The step.
        step: Step,
        /// The number of the attempt. The first attempt is 1.
        attempt: usize,
    },
}

/// Receives the [`Event`]s of a write.
///
/// `()` ignores all events. A closure that takes an [`Event`] also works:
///
/// ```no_run
///
/// let tangled = tangled::Tangled::builder()
///     .observe(|event: tangled::write::Event<'_>| eprintln!("{event:?}"))
///     .build();
/// ```
#[cfg(feature = "testing")]
pub trait Observe: Send + Sync {
    /// Receives one event.
    fn event(&self, event: Event<'_>);
}

#[cfg(feature = "testing")]
impl Observe for () {
    fn event(&self, _: Event<'_>) {}
}

#[cfg(feature = "testing")]
impl<F: Fn(Event<'_>) + Send + Sync> Observe for F {
    fn event(&self, event: Event<'_>) {
        self(event);
    }
}

/// The record that an attestation is about.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Subject {
    /// The AT URI of the record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The CID of the record.
    pub cid: jacquard_common::types::cid::Cid,
}

/// An attestation that the SDK did not write yet.
///
/// You get this from [`Attestation::Deferred`]. You can serialize it, keep it,
/// and write it later with [`Writer::attest`]. The record key does not change, so
/// you can try again with no risk of a second attestation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingAttestation {
    /// The record key of the attestation.
    pub rkey: String,
    /// The record that the attestation is about.
    pub subject: Subject,
    /// The Git object ID of the change that made the record on the knot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<String>,
    /// The time of the attestation.
    pub created_at: String,
}

impl PendingAttestation {
    /// Makes a pending attestation for a record that the knot wrote.
    pub fn of(written: &RecordWritten) -> Self {
        Self {
            rkey: attestation_key(),
            subject: Subject {
                uri: written.uri.clone(),
                cid: written.cid.clone(),
            },
            change: written.change.clone(),
            created_at: jacquard_common::types::datetime::Datetime::now().to_string(),
        }
    }

    /// Returns the attestation record, as JSON.
    pub fn record(&self) -> serde_json::Value {
        let mut record = json!({
            "$type": ATTESTATION_COLLECTION,
            "subject": { "uri": self.subject.uri, "cid": self.subject.cid },
            "createdAt": self.created_at,
        });
        if let Some(change) = &self.change {
            record["change"] = json!(change);
        }
        record
    }
}

/// The result of the attestation step.
#[derive(Debug)]
pub enum Attestation {
    /// The SDK wrote the attestation.
    Attested {
        /// The AT URI of the attestation.
        uri: jacquard_common::types::string::AtUri,
    },
    /// The attestation failed and the policy is [`OnExhausted::Keep`].
    Unattested {
        /// The error from the attestation.
        cause: Error,
    },
    /// The attestation failed and the policy is [`OnExhausted::Defer`].
    Deferred(PendingAttestation),
}

/// The result of a write to a knot.
#[derive(Debug)]
pub struct Written {
    /// The AT URI of the record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The CID of the record.
    pub cid: jacquard_common::types::cid::Cid,
    /// The Git object ID of the change that made the record.
    pub change: Option<String>,
    /// The result of the attestation.
    pub attestation: Attestation,
}

impl Written {
    /// Returns the record key of the record.
    pub fn rkey(&self) -> String {
        crate::util::rkey_of(&self.uri).unwrap_or_default()
    }
}

/// A record as the knot has it now.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Current {
    /// The AT URI of the record.
    pub uri: jacquard_common::types::string::AtUri,
    /// The CID of the record.
    pub cid: jacquard_common::types::cid::Cid,
    /// The record, as JSON.
    pub value: serde_json::Value,
}

fn get_request(uri: &jacquard_common::types::string::AtUri) -> Result<GetRecord> {
    let (Some(collection), Some(rkey)) = (uri.collection(), uri.rkey()) else {
        return Err(Error::invalid("record at-uri", uri.as_str()));
    };
    Ok(GetRecord {
        repo: crate::util::did_of(uri)?,
        collection: collection.into_static(),
        rkey: jacquard_common::types::recordkey::RecordKey(rkey.into_static()),
    })
}

fn put_request(from: &Current, record: &serde_json::Value) -> Result<PutRecord> {
    let GetRecord {
        repo,
        collection,
        rkey,
    } = get_request(&from.uri)?;
    Ok(PutRecord {
        repo,
        collection,
        rkey,
        record: record.clone(),
        swap_record: Some(from.cid.to_string()),
    })
}

fn delete_request(
    uri: &jacquard_common::types::string::AtUri,
    cid: &jacquard_common::types::cid::Cid,
) -> Result<DeleteRecord> {
    let GetRecord {
        repo,
        collection,
        rkey,
    } = get_request(uri)?;
    Ok(DeleteRecord {
        repo,
        collection,
        rkey,
        swap_record: Some(cid.to_string()),
    })
}

fn without_editor(mut value: serde_json::Value) -> serde_json::Value {
    if let Some(object) = value.as_object_mut() {
        object.remove(EDITOR_FIELD);
    }
    value
}

pub(crate) fn knot_base(knot: &str) -> Result<String> {
    let knot = knot.trim();
    if knot.contains("://") {
        base_url(knot)
    } else {
        base_url(&format!("https://{knot}"))
    }
}

fn maybe_written(error: Error, lxm: &str) -> Error {
    if error.nsid() == Some(lxm) && error.is_transient() && !error.never_reached_server() {
        Error::MaybeWritten {
            cause: Box::new(error),
        }
    } else {
        error
    }
}

fn clock_id() -> u32 {
    (RandomState::new().build_hasher().finish() % 1024) as u32
}

fn attestation_key() -> String {
    match jacquard_common::types::integer::LimitedU32::<1023>::try_from(clock_id()) {
        Ok(clock) => jacquard_common::types::tid::Tid::now(clock),
        Err(_) => jacquard_common::types::tid::Tid::now_0(),
    }
    .to_string()
}

fn is_invalid_swap(error: &Error) -> bool {
    error.code() == Some("InvalidSwap")
}

fn is_conflict(error: &Error) -> bool {
    error.status() == Some(http::StatusCode::CONFLICT)
}

enum Undo {
    Erase,
    Restore(serde_json::Value),
}

/// Writes records to the knot of a repository.
///
/// The handlers use a writer for you. Get one yourself with
/// [`Tangled::writer`] to write a record that the handlers do not have.
pub struct Writer<'a> {
    client: &'a Tangled,
    credentials: &'a Credentials,
    knot: String,
    policy: WritePolicy,
    #[cfg(feature = "testing")]
    observe: Option<Arc<dyn Observe>>,
}

/// # Writes
impl Tangled {
    /// Makes a [`Writer`] for a knot, with the account and the policy of
    /// this client.
    ///
    /// `knot` is the host name of the knot, for example from
    /// [`Repo::knot`](crate::models::Repo::knot). It can also be a URL. If the
    /// client has a knot from [`Tangled::with_knot`](crate::Tangled::with_knot),
    /// the writer uses that knot.
    ///
    /// # Errors
    ///
    /// - [`Error::Unauthenticated`] if the client has no account.
    /// - [`Error::Invalid`] if `knot` is not a valid host name or URL.
    pub fn writer(&self, knot: &str) -> Result<Writer<'_>> {
        let knot = match &self.writes.knot {
            Some(knot) => knot.clone(),
            None => knot_base(knot)?,
        };
        Ok(Writer {
            client: self,
            credentials: self.credentials()?,
            knot,
            policy: self.writes.policy.unwrap_or_default(),
            #[cfg(feature = "testing")]
            observe: self.writes.observe.clone(),
        })
    }
}

impl Writer<'_> {
    /// Returns the writer with a different policy.
    pub fn policy(mut self, policy: WritePolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Returns the writer with an [`Observe`] value that receives the events.
    #[cfg(feature = "testing")]
    pub fn observed(mut self, observe: impl Observe + 'static) -> Self {
        self.observe = Some(Arc::new(observe));
        self
    }

    #[cfg(feature = "testing")]
    fn event(&self, event: Event<'_>) {
        if let Some(observe) = &self.observe {
            observe.event(event);
        }
    }

    /// Returns the URL of the knot.
    pub fn knot(&self) -> &str {
        &self.knot
    }

    #[cfg_attr(not(feature = "testing"), allow(unused_variables))]
    async fn step<T, F, Fut, S>(&self, step: Step, retry: &Retry, safe: S, mut op: F) -> Result<T>
    where
        F: FnMut(usize) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
        S: Fn(&Error) -> bool,
    {
        let attempt = AtomicUsize::new(0);
        retry_with(
            retry,
            safe,
            |_delay| {
                #[cfg(feature = "testing")]
                self.event(Event::Retrying {
                    step,
                    delay: _delay,
                });
            },
            || {
                let now = attempt.fetch_add(1, Ordering::Relaxed) + 1;
                #[cfg(feature = "testing")]
                self.event(Event::Attempt { step, attempt: now });
                let fut = op(now);
                async move {
                    let result = fut.await;
                    #[cfg(feature = "testing")]
                    match &result {
                        Ok(_) => self.event(Event::Done { step, attempt: now }),
                        Err(error) => self.event(Event::Failed {
                            step,
                            attempt: now,
                            error,
                        }),
                    }
                    result
                }
            },
        )
        .await
    }

    /// Reads a record from the knot.
    ///
    /// # Errors
    ///
    /// - [`Error::Invalid`] if `uri` is not the AT URI of a record.
    /// - [`Error::NotFound`] if the record does not exist.
    pub async fn read(&self, uri: &jacquard_common::types::string::AtUri) -> Result<Current> {
        let view = self
            .client
            .xrpc_at(&self.knot, &get_request(uri)?, &Default::default())
            .await
            .map_err(|error| {
                if error.is_not_found() {
                    Error::NotFound {
                        item: uri.to_string(),
                    }
                } else {
                    error
                }
            })?;
        let cid = view
            .cid
            .ok_or_else(|| Error::invalid("record without a cid", uri.as_str()))?;
        Ok(Current {
            uri: view.uri,
            cid,
            value: without_editor(view.value),
        })
    }

    /// Makes a record on the knot, then attests it.
    ///
    /// # Errors
    ///
    /// - [`Error::MaybeWritten`] if the knot possibly wrote the record before the
    ///   failure.
    /// - [`Error::RolledBack`] if the attestation failed and the SDK removed the
    ///   record.
    /// - [`Error::RollbackFailed`] if the attestation failed and the SDK cannot
    ///   remove the record.
    pub async fn create(
        &self,
        repo: &jacquard_common::types::string::Did,
        collection: &str,
        record: serde_json::Value,
    ) -> Result<Written> {
        self.create_record(repo, collection, None, record).await
    }

    /// Makes a record with the record key `rkey` on the knot, then attests
    /// it.
    ///
    /// # Errors
    ///
    /// The same as [`create`](Writer::create).
    pub async fn create_at(
        &self,
        repo: &jacquard_common::types::string::Did,
        collection: &str,
        rkey: &str,
        record: serde_json::Value,
    ) -> Result<Written> {
        self.create_record(repo, collection, Some(rkey), record)
            .await
    }

    async fn create_record(
        &self,
        repo: &jacquard_common::types::string::Did,
        collection: &str,
        rkey: Option<&str>,
        record: serde_json::Value,
    ) -> Result<Written> {
        let collection = jacquard_common::types::string::Nsid::new_owned(collection)
            .map_err(|_| Error::invalid("collection", collection))?;
        let rkey = rkey
            .map(|rkey| {
                jacquard_common::types::recordkey::RecordKey::any_owned(rkey)
                    .map_err(|_| Error::invalid("record key", rkey))
            })
            .transpose()?;
        self.make(CREATE_RECORD, repo, |token| {
            let request = CreateRecord {
                repo: repo.clone(),
                collection: collection.clone(),
                rkey: rkey.clone(),
                record: record.clone(),
            };
            async move { self.client.xrpc_authed(&self.knot, &request, &token).await }
        })
        .await
    }

    async fn make<F, Fut>(
        &self,
        lxm: &'static str,
        repo: &jacquard_common::types::string::Did,
        send: F,
    ) -> Result<Written>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<RecordWritten>>,
    {
        let saved = self
            .step(
                Step::Knot,
                &self.policy.knot,
                |error| error.nsid() != Some(lxm) || error.never_reached_server(),
                |_| async {
                    let token = self
                        .credentials
                        .service_token(self.client, repo.as_str(), lxm)
                        .await?;
                    send(token).await
                },
            )
            .await
            .map_err(|error| maybe_written(error, lxm))?;
        self.settle(saved, Undo::Erase).await
    }

    /// Changes a record on the knot, then attests it.
    ///
    /// The SDK reads the record and gives its value to `mutate`. Then it writes the
    /// value that `mutate` returns. If `expect` is a CID, the edit fails when the
    /// record has a different CID.
    ///
    /// # Errors
    ///
    /// - [`Error::Stale`] if the record changed.
    /// - [`Error::RolledBack`] if the attestation failed and the SDK put back the old
    ///   record.
    /// - [`Error::RollbackFailed`] if the attestation failed and the SDK cannot put
    ///   back the old record.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # async fn run(writer: tangled::write::Writer<'_>, uri: &tangled::AtUri) -> tangled::Result<()> {
    /// writer
    ///     .edit(uri, None, |mut record| {
    ///         record["state"] = "closed".into();
    ///         record
    ///     })
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn edit<F>(
        &self,
        uri: &jacquard_common::types::string::AtUri,
        expect: Option<&jacquard_common::types::cid::Cid>,
        mutate: F,
    ) -> Result<Written>
    where
        F: FnOnce(serde_json::Value) -> serde_json::Value,
    {
        let current = self.read(uri).await?;
        if expect.is_some_and(|cid| *cid != current.cid) {
            return Err(Error::Stale {
                uri: uri.to_string(),
            });
        }
        let next = mutate(current.value.clone());
        self.edit_from(current, &next).await
    }

    pub(crate) async fn edit_from(
        &self,
        current: Current,
        next: &serde_json::Value,
    ) -> Result<Written> {
        let saved = self.put(&current, next).await?;
        self.settle(saved, Undo::Restore(current.value)).await
    }

    pub(crate) async fn merge_commit(
        &self,
        knot: &jacquard_common::types::string::Did,
        request: &MergeCommit,
    ) -> Result<()> {
        self.step(
            Step::Merge,
            &self.policy.knot,
            |error| error.nsid() != Some(MERGE_COMMIT) || error.never_reached_server(),
            |_| async {
                let token = self
                    .credentials
                    .service_token(self.client, knot.as_str(), RECEIVE_PACK)
                    .await?;
                self.client
                    .xrpc_authed(self.client.appview(), request, &token)
                    .await
                    .map(drop)
            },
        )
        .await
        .map_err(|error| maybe_written(error, MERGE_COMMIT))
    }

    async fn put(&self, from: &Current, record: &serde_json::Value) -> Result<RecordWritten> {
        let request = put_request(from, record)?;
        self.step(
            Step::Knot,
            &self.policy.knot,
            |_| true,
            |attempt| self.put_once(&request, &from.uri, attempt),
        )
        .await
        .map_err(|error| {
            if is_invalid_swap(&error) {
                Error::Stale {
                    uri: from.uri.to_string(),
                }
            } else {
                error
            }
        })
    }

    async fn put_once(
        &self,
        request: &PutRecord,
        uri: &jacquard_common::types::string::AtUri,
        attempt: usize,
    ) -> Result<RecordWritten> {
        let token = self
            .credentials
            .service_token(self.client, request.repo.as_str(), PUT_RECORD)
            .await?;
        let written = self.client.xrpc_authed(&self.knot, request, &token).await;
        match written {
            Err(error) if attempt > 1 && is_conflict(&error) => {
                self.landed(uri, &request.record).await?.ok_or(error)
            }
            other => other,
        }
    }

    async fn landed(
        &self,
        uri: &jacquard_common::types::string::AtUri,
        record: &serde_json::Value,
    ) -> Result<Option<RecordWritten>> {
        let now = self.read(uri).await?;
        Ok(
            (now.value == without_editor(record.clone())).then_some(RecordWritten {
                uri: now.uri,
                cid: now.cid,
                change: None,
            }),
        )
    }

    /// Removes a record from the knot.
    ///
    /// The delete fails if the record does not have the CID `cid`. The SDK does not
    /// attest a delete.
    pub async fn erase(
        &self,
        uri: &jacquard_common::types::string::AtUri,
        cid: &jacquard_common::types::cid::Cid,
    ) -> Result<()> {
        let request = delete_request(uri, cid)?;
        self.step(
            Step::Knot,
            &self.policy.knot,
            |_| true,
            |attempt| self.delete(&request, attempt),
        )
        .await
    }

    async fn delete(&self, request: &DeleteRecord, attempt: usize) -> Result<()> {
        let token = self
            .credentials
            .service_token(self.client, request.repo.as_str(), DELETE_RECORD)
            .await?;
        let deleted = self.client.xrpc_authed(&self.knot, request, &token).await;
        match deleted {
            Ok(_) => Ok(()),
            Err(error) if attempt > 1 && error.is_not_found() => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Sends `org.tangled.review.submitPatch` to the knot, then attests the
    /// new patch record.
    ///
    /// The knot fetches the head commit from the source repository, and makes
    /// the patch record. This is the only way to make a patch record.
    ///
    /// # Errors
    ///
    /// The same as [`create`](Writer::create).
    pub async fn submit_patch(
        &self,
        repo: &jacquard_common::types::string::Did,
        patch: SubmitPatchInput,
    ) -> Result<Written> {
        let request = lexicons::org_tangled::review::submit_patch::SubmitPatch {
            repo: repo.clone(),
            patch,
            extra_data: None,
        };
        self.make(SUBMIT_PATCH, repo, |token| {
            let request = &request;
            async move {
                let output = self.client.xrpc_authed(&self.knot, request, &token).await?;
                let change = output
                    .extra_data
                    .as_ref()
                    .and_then(|extra| extra.get("x-tngl-change"))
                    .and_then(|value| serde_json::to_value(value).ok())
                    .and_then(|value| value.as_str().map(str::to_owned));
                Ok(RecordWritten {
                    uri: output.uri,
                    cid: output.cid,
                    change,
                })
            }
        })
        .await
    }

    /// Writes an attestation to the PDS of the account.
    ///
    /// Use this for an [`Attestation::Deferred`]. Returns the AT URI of the
    /// attestation.
    pub async fn attest(
        &self,
        pending: &PendingAttestation,
    ) -> Result<jacquard_common::types::string::AtUri> {
        self.step(
            Step::Attest,
            &self.policy.attest,
            |_| true,
            |_| self.put_attestation(pending),
        )
        .await
    }

    async fn put_attestation(
        &self,
        pending: &PendingAttestation,
    ) -> Result<jacquard_common::types::string::AtUri> {
        self.credentials
            .call(
                self.client,
                &PutRecord {
                    repo: self.credentials.did().clone(),
                    collection: jacquard_common::types::string::Nsid::new_static(
                        ATTESTATION_COLLECTION,
                    )
                    .map_err(|_| Error::invalid("collection", ATTESTATION_COLLECTION))?,
                    rkey: jacquard_common::types::recordkey::RecordKey::any_owned(&pending.rkey)
                        .map_err(|_| Error::invalid("record key", pending.rkey.as_str()))?,
                    record: pending.record(),
                    swap_record: None,
                },
            )
            .await
            .map(|written| written.uri)
    }

    async fn settle(&self, saved: RecordWritten, undo: Undo) -> Result<Written> {
        let pending = PendingAttestation::of(&saved);
        let cause = match self.attest(&pending).await {
            Ok(uri) => {
                return Ok(Written {
                    uri: saved.uri,
                    cid: saved.cid,
                    change: saved.change,
                    attestation: Attestation::Attested { uri },
                });
            }
            Err(cause) => cause,
        };
        let attestation = match self.policy.on_exhausted {
            OnExhausted::Keep => Attestation::Unattested { cause },
            OnExhausted::Defer => Attestation::Deferred(pending),
            OnExhausted::Rollback => return Err(self.roll_back(saved, undo, cause).await),
        };
        Ok(Written {
            uri: saved.uri,
            cid: saved.cid,
            change: saved.change,
            attestation,
        })
    }

    async fn roll_back(&self, saved: RecordWritten, undo: Undo, cause: Error) -> Error {
        let undone = match undo {
            Undo::Erase => match delete_request(&saved.uri, &saved.cid) {
                Ok(request) => {
                    self.step(
                        Step::Undo,
                        &self.policy.undo,
                        |_| true,
                        |attempt| self.delete(&request, attempt),
                    )
                    .await
                }
                Err(error) => Err(error),
            },
            Undo::Restore(previous) => {
                let from = Current {
                    uri: saved.uri.clone(),
                    cid: saved.cid.clone(),
                    value: previous,
                };
                match put_request(&from, &from.value) {
                    Ok(request) => {
                        self.step(
                            Step::Undo,
                            &self.policy.undo,
                            |_| true,
                            |attempt| self.restore(&request, &from.uri, attempt),
                        )
                        .await
                    }
                    Err(error) => Err(error),
                }
            }
        };
        match undone {
            Ok(()) => Error::RolledBack {
                uri: saved.uri.to_string(),
                cause: Box::new(cause),
            },
            Err(undo) => unrolled(saved, cause, undo),
        }
    }

    async fn restore(
        &self,
        request: &PutRecord,
        uri: &jacquard_common::types::string::AtUri,
        attempt: usize,
    ) -> Result<()> {
        self.put_once(request, uri, attempt).await.map(drop)
    }
}

fn unrolled(saved: RecordWritten, cause: Error, undo: Error) -> Error {
    Error::RollbackFailed {
        uri: saved.uri.to_string(),
        cid: saved.cid.to_string(),
        cause: Box::new(cause),
        undo: Box::new(undo),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_requests_come_from_valid_at_uris() {
        let parse = |raw: &str| {
            jacquard_common::types::string::AtUri::new_owned(raw)
                .map_err(|_| ())
                .and_then(|uri| get_request(&uri).map_err(|_| ()))
        };
        let request = parse("at://did:plc:abc/org.tangled.track.ticket/12").unwrap();
        assert_eq!(
            (
                request.repo.as_str(),
                request.collection.as_str(),
                request.rkey.as_ref()
            ),
            ("did:plc:abc", "org.tangled.track.ticket", "12")
        );
        for bad in [
            "at://did:plc:abc",
            "at://did:plc:abc/org.tangled.track.ticket",
            "at://alice.test/org.tangled.track.ticket/12",
            "https://did:plc:abc/x/y",
            "at://did:plc:abc/not a nsid/1",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn knot_hosts_become_https_urls() {
        assert_eq!(
            knot_base("knot.example.com").unwrap(),
            "https://knot.example.com"
        );
        assert_eq!(
            knot_base("http://127.0.0.1:9/").unwrap(),
            "http://127.0.0.1:9"
        );
        assert!(knot_base("knot example").is_err());
    }
}
