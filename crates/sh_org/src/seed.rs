//! Phase 3: writes `migrated` to the liar PDS (`seedMockAccounts`, many accounts per call)
//! and repo accounts to the foster knot (`seedRepo`, one repo at a time). Both upsert, so
//! re-sending after a crash before `mark_seeded` is harmless.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use jacquard_common::types::string::{Did, Nsid, Rkey};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tracing::{error, info, warn};

use crate::config::{self, Target};
use crate::store::{Migrated, Store};

/// tranquil's `MAX_MOCK_ACCOUNTS`
const ACCOUNTS: usize = 50;
const REPOS: usize = 8;
/// tranquil's `MAX_BATCH_WRITES`
const BATCH: usize = 200;
const IDLE: Duration = Duration::from_millis(500);
const DISCOVER_INTERVAL: Duration = Duration::from_secs(5);
const TIMEOUT: Duration = Duration::from_secs(30);
/// artifacts run to tens of megabytes
const BLOB_TIMEOUT: Duration = Duration::from_secs(600);

/// basic auth as `admin` with the PDS's `mock_admin_token` or the knot's legacy admin secret
struct Session {
    http: reqwest::blocking::Client,
    base: String,
    token: String,
    /// the upload route, up to the value of its did parameter
    upload: &'static str,
    /// told to serve finished accounts from `base`
    hydrant: Option<String>,
}

#[derive(Deserialize, Default)]
struct Answer {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    results: Vec<AccountResult>,
}

#[derive(Deserialize)]
struct AccountResult {
    did: String,
    #[serde(default)]
    handle: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    writes: Vec<WriteResult>,
}

#[derive(Deserialize)]
struct WriteResult {
    #[serde(default)]
    cid: Option<String>,
}

impl Session {
    fn post<T: DeserializeOwned>(&self, nsid: &str, body: &impl Serialize) -> anyhow::Result<T> {
        let response = self
            .http
            .post(format!("{}/xrpc/{nsid}", self.base))
            .basic_auth("admin", Some(&self.token))
            .json(body)
            .send()?;
        let status = response.status();
        if !status.is_success() {
            let answer: Answer = response.json().unwrap_or_default();
            anyhow::bail!("{nsid}: {status} {}", describe(&answer));
        }
        Ok(response.json()?)
    }
}

impl Session {
    /// The cid the host gave it.
    fn upload_blob(&self, did: &Did, mime_type: &str, bytes: Vec<u8>) -> anyhow::Result<String> {
        #[derive(Deserialize)]
        struct Uploaded {
            blob: jacquard_common::types::blob::Blob,
        }
        let response = self
            .http
            .post(format!("{}/xrpc/{}{did}", self.base, self.upload))
            .basic_auth("admin", Some(&self.token))
            .header(reqwest::header::CONTENT_TYPE, mime_type)
            .timeout(BLOB_TIMEOUT)
            .body(bytes)
            .send()?;
        let status = response.status();
        if !status.is_success() {
            let answer: Answer = response.json().unwrap_or_default();
            anyhow::bail!("uploadBlob: {status} {}", describe(&answer));
        }
        Ok(response.json::<Uploaded>()?.blob.cid().as_str().to_owned())
    }

    fn upsert_liar(&self, did: &Did) -> anyhow::Result<()> {
        let Some(hydrant) = &self.hydrant else {
            return Ok(());
        };
        let response = self
            .http
            .post(format!("{hydrant}/xrpc/org.tangled.foster.markLiarAccount"))
            .json(&serde_json::json!({ "dids": [did], "pds": self.base }))
            .send()?;
        let status = response.status();
        if !status.is_success() {
            let answer: Answer = response.json().unwrap_or_default();
            anyhow::bail!("markLiarAccount: {status} {}", describe(&answer));
        }
        Ok(())
    }
}

fn describe(answer: &Answer) -> String {
    match (&answer.error, &answer.message) {
        (Some(error), Some(message)) => format!("{error}: {message}"),
        (Some(error), None) => error.clone(),
        (None, Some(message)) => message.clone(),
        (None, None) => String::new(),
    }
}

/// Each side only when its token is set.
pub fn spawn(db: &Path, config: Option<&config::Seed>) -> anyhow::Result<()> {
    let Some(config) = config else {
        info!("SH_ORG_NO_SEED is set, nothing will be seeded");
        return Ok(());
    };
    let hydrant = config.hydrant_admin_url.as_deref();
    let pds = config
        .pds
        .as_ref()
        .map(|target| session(target, "com.atproto.repo.uploadBlob?did=", hydrant))
        .transpose()?;
    let knot = config
        .knot
        .as_ref()
        .map(|target| session(target, "org.tangled.temp.server.uploadBlob?repoDid=", hydrant))
        .transpose()?;
    if pds.is_none() && knot.is_none() {
        warn!("neither SH_ORG_PDS_ADMIN_TOKEN nor SH_ORG_KNOT_ADMIN_TOKEN, nothing will be seeded");
        return Ok(());
    }

    let mut discoverer = Store::open(db)?;
    std::thread::spawn(move || {
        loop {
            if let Err(error) = discoverer.discover() {
                warn!(%error, "looking for accounts to seed failed");
            }
            std::thread::sleep(DISCOVER_INTERVAL);
        }
    });
    if let Some(session) = pds {
        info!(base = %session.base, "seeding the mock PDS");
        for _ in 0..config.pds_workers {
            let (store, session) = (Store::open(db)?, session.clone());
            std::thread::spawn(move || worker(store, session));
        }
    }
    if let Some(session) = knot {
        info!(base = %session.base, "seeding the foster knot");
        for _ in 0..config.knot_workers {
            let (store, session) = (Store::open(db)?, session.clone());
            std::thread::spawn(move || knot_worker(store, session));
        }
    }
    Ok(())
}

fn session(
    target: &Target,
    upload: &'static str,
    hydrant: Option<&str>,
) -> anyhow::Result<Arc<Session>> {
    Ok(Arc::new(Session {
        http: reqwest::blocking::Client::builder()
            .timeout(TIMEOUT)
            .build()?,
        base: target.url.clone(),
        token: target.token.clone(),
        upload,
        hydrant: hydrant.map(str::to_owned),
    }))
}

fn worker(mut store: Store, session: Arc<Session>) {
    loop {
        let mut dids = match store.claim_accounts("user", ACCOUNTS) {
            Ok(claimed) if !claimed.is_empty() => claimed,
            Ok(_) => {
                std::thread::sleep(IDLE);
                continue;
            }
            Err(error) => {
                error!(%error, "claiming accounts failed, giving up");
                std::process::exit(1);
            }
        };

        while !dids.is_empty() {
            if let Err(error) = seed(&mut store, &session, &mut dids) {
                // the same accounts would come straight back and spin the loop
                error!(%error, "recording a verdict failed, giving up");
                std::process::exit(1);
            }
        }
    }
}

/// One call: the next `BATCH` records of every account in `dids`. Accounts left in `dids` go
/// round again. Fails only on the store.
fn seed(store: &mut Store, session: &Session, dids: &mut Vec<Did>) -> anyhow::Result<()> {
    let mut batches = Vec::with_capacity(dids.len());
    for did in dids.drain(..) {
        let batch = store.unseeded(&did, BATCH)?;
        if batch.is_empty() {
            finish(store, session, &did)?;
        } else if let Some((_, row)) = batch
            .iter()
            .find(|(_, row)| row.org_uri.collection().is_none() || row.org_uri.rkey().is_none())
        {
            // here rather than in the call, so it fails this account and not all of them
            let note = format!("{} names no record", row.org_uri);
            warn!(%did, %note, "seeding failed");
            store.defer_account(&did, &note)?;
        } else {
            batches.push((did, batch));
        }
    }
    if batches.is_empty() {
        return Ok(());
    }

    let results = match seed_accounts(session, &batches) {
        Ok(results) => results,
        Err(error) => {
            warn!(accounts = batches.len(), %error, "seeding failed");
            for (did, _) in &batches {
                store.defer_account(did, &error.to_string())?;
            }
            return Ok(());
        }
    };

    let (mut ids, mut finished) = (Vec::new(), Vec::new());
    for ((did, batch), result) in batches.into_iter().zip(results) {
        if let Some(error) = result.error {
            warn!(%did, %error, "seeding failed");
            store.defer_account(&did, &error)?;
            continue;
        }
        if let Some(handle) = result.handle {
            info!(%did, %handle, "account created");
        }
        check_cids(&batch, &result.writes);
        // a full batch may not be all of it
        if batch.len() == BATCH {
            dids.push(did);
        } else {
            finished.push(did);
        }
        ids.extend(batch.into_iter().map(|(id, _)| id));
    }

    // before `finish_account`, or `discover()` could see a done account with work left
    store.mark_seeded(&ids)?;
    for did in &finished {
        finish(store, session, did)?;
    }
    info!(records = ids.len(), finished = finished.len(), "batch seeded");
    Ok(())
}

/// Blobs, then hydrant, then `done`; after the records, so the account exists. Fails only on
/// the store.
fn finish(store: &Store, session: &Session, did: &Did) -> anyhow::Result<()> {
    while let Some((cid, mime_type, bytes, source)) = store.unseeded_blob(did)? {
        let bytes = match (bytes, source) {
            (Some(bytes), _) => Ok(bytes),
            (None, Some(source)) => fetch_blob(&session.http, &source, &cid),
            (None, None) => Err(anyhow::anyhow!("{cid}: no bytes and no source")),
        };
        match bytes.and_then(|bytes| session.upload_blob(did, &mime_type, bytes)) {
            Ok(uploaded) if uploaded != cid => {
                warn!(%did, ours = %cid, theirs = %uploaded, "blob cid mismatch: records pointing at it will not resolve");
            }
            Ok(_) => {}
            Err(error) => {
                warn!(%did, %cid, %error, "blob upload failed");
                return store.defer_account(did, &error.to_string());
            }
        }
        store.mark_blob_seeded(did, &cid)?;
    }
    if let Err(error) = session.upsert_liar(did) {
        warn!(%did, %error, "hydrant upsert failed");
        return store.defer_account(did, &error.to_string());
    }
    store.finish_account(did)
}

fn fetch_blob(http: &reqwest::blocking::Client, source: &str, cid: &str) -> anyhow::Result<Vec<u8>> {
    use sha2::Digest;
    let doc: serde_json::Value = match source.strip_prefix("did:web:") {
        Some(host) => http.get(format!("https://{host}/.well-known/did.json")),
        None => http.get(format!("https://plc.directory/{source}")),
    }
    .send()?
    .error_for_status()?
    .json()?;
    let pds = doc["service"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|service| service["id"].as_str().is_some_and(|id| id.ends_with("#atproto_pds")))
        .and_then(|service| service["serviceEndpoint"].as_str())
        .ok_or_else(|| anyhow::anyhow!("{source} has no pds"))?;
    let bytes = http
        .get(format!(
            "{}/xrpc/com.atproto.sync.getBlob?did={source}&cid={cid}",
            pds.trim_end_matches('/')
        ))
        .timeout(BLOB_TIMEOUT)
        .send()?
        .error_for_status()?
        .bytes()?;
    anyhow::ensure!(
        cid::Cid::try_from(cid)?.hash().digest() == sha2::Sha256::digest(&bytes).as_slice(),
        "{cid}: fetched bytes do not match"
    );
    Ok(bytes.to_vec())
}

#[derive(Serialize)]
struct SeedMockAccounts<'a> {
    accounts: Vec<MockAccount<'a>>,
}

#[derive(Serialize)]
struct MockAccount<'a> {
    did: &'a str,
    writes: Vec<Upsert<'a>>,
}

#[derive(Serialize)]
struct Upsert<'a> {
    #[serde(rename = "$type")]
    kind: &'static str,
    collection: Nsid<&'a str>,
    rkey: Rkey<&'a str>,
    value: &'a RawValue,
}

fn seed_accounts(
    session: &Session,
    batches: &[(Did, Vec<(i64, Migrated)>)],
) -> anyhow::Result<Vec<AccountResult>> {
    let mut accounts = Vec::with_capacity(batches.len());
    for (did, batch) in batches {
        let mut writes = Vec::with_capacity(batch.len());
        for (_, row) in batch {
            let (Some(collection), Some(rkey)) = (row.org_uri.collection(), row.org_uri.rkey())
            else {
                unreachable!("`seed` keeps rows that name no record out");
            };
            writes.push(Upsert {
                kind: "com.atproto.admin.unspecced.seedMockAccounts#upsert",
                collection,
                rkey,
                value: serde_json::from_str(&row.org_record)?,
            });
        }
        accounts.push(MockAccount {
            did: did.as_str(),
            writes,
        });
    }

    let answer: Answer = session.post(
        "com.atproto.admin.unspecced.seedMockAccounts",
        &SeedMockAccounts { accounts },
    )?;
    let lined_up = answer.results.len() == batches.len()
        && answer
            .results
            .iter()
            .zip(batches)
            .all(|(result, (did, _))| result.did == did.as_str());
    if !lined_up {
        anyhow::bail!("results do not line up with the accounts sent");
    }
    Ok(answer.results)
}

/// A mismatch means every strongRef phase 2 embedded to this record points at nothing.
fn check_cids(batch: &[(i64, Migrated)], results: &[WriteResult]) {
    for ((_, row), result) in batch.iter().zip(results) {
        if let Some(cid) = &result.cid
            && cid != row.org_cid.as_str()
        {
            warn!(
                uri = %row.org_uri,
                ours = %row.org_cid,
                theirs = %cid,
                "cid mismatch: references to this record will not resolve"
            );
        }
    }
}

fn knot_worker(mut store: Store, session: Arc<Session>) {
    loop {
        let dids = match store.claim_accounts("repo", REPOS) {
            Ok(claimed) if !claimed.is_empty() => claimed,
            Ok(_) => {
                std::thread::sleep(IDLE);
                continue;
            }
            Err(error) => {
                error!(%error, "claiming accounts failed, giving up");
                std::process::exit(1);
            }
        };
        for did in dids {
            if let Err(error) = foster(&mut store, &session, &did) {
                error!(%error, "recording a verdict failed, giving up");
                std::process::exit(1);
            }
        }
    }
}

#[derive(Deserialize)]
struct ManifestHead {
    declaration: Declaration,
    #[serde(rename = "createdAt")]
    created_at: String,
}

#[derive(Deserialize)]
struct Declaration {
    owner: String,
}

#[derive(Serialize)]
struct SeedRepo<'a> {
    #[serde(rename = "repoDid")]
    repo_did: &'a str,
    manifest: &'a RawValue,
    records: Vec<SeedRecord<'a>>,
}

#[derive(Serialize)]
struct SeedRecord<'a> {
    collection: Nsid<&'a str>,
    rkey: Rkey<&'a str>,
    author: &'a str,
    #[serde(rename = "createdAt")]
    created_at: i64,
    record: &'a RawValue,
}

#[derive(Deserialize)]
struct OwnCreatedAt {
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct Fostered {
    results: Vec<RecordOutcome>,
}

#[derive(Deserialize)]
struct RecordOutcome {
    #[serde(default)]
    error: Option<String>,
}

/// `BATCH` records a call, the manifest on each. Fails only on the store.
fn foster(store: &mut Store, session: &Session, did: &Did) -> anyhow::Result<()> {
    let Some(manifest) = store.manifest(did)? else {
        warn!(%did, "no manifest to foster it with");
        return store.defer_account(did, "no manifest");
    };
    let parsed = serde_json::from_str::<Box<RawValue>>(&manifest).and_then(|raw| {
        let head = serde_json::from_str::<ManifestHead>(raw.get())?;
        Ok((raw, head))
    });
    let (manifest, head) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            warn!(%did, %error, "unreadable manifest");
            return store.defer_account(did, &format!("unreadable manifest: {error}"));
        }
    };

    loop {
        let batch = store.unseeded_authored(did, BATCH)?;
        if batch.is_empty() {
            break;
        }
        let mut ids = Vec::with_capacity(batch.len());
        let mut sent = Vec::with_capacity(batch.len());
        let mut records = Vec::with_capacity(batch.len());
        for (id, row, author, created_at) in &batch {
            let (Some(collection), Some(rkey)) = (row.org_uri.collection(), row.org_uri.rkey())
            else {
                let note = format!("{} names no record", row.org_uri);
                warn!(%did, %note, "seeding failed");
                return store.defer_account(did, &note);
            };
            if matches!(
                collection.as_str(),
                "org.tangled.repo.manifest" | "org.tangled.graph.collaborator"
            ) {
                ids.push(*id);
                continue;
            }
            // a copied definition keeps the original's createdAt, not its repo row's
            let own = match collection.as_str() {
                "org.tangled.label.definition" => {
                    serde_json::from_str::<OwnCreatedAt>(&row.org_record)?.created_at
                }
                _ => None,
            };
            let created_at = own
                .as_deref()
                .or(created_at.as_deref())
                .unwrap_or(&head.created_at);
            let created_at = match chrono::DateTime::parse_from_rfc3339(created_at) {
                Ok(stamp) => stamp.timestamp(),
                Err(error) => {
                    let note = format!("{}: createdAt {created_at:?}: {error}", row.org_uri);
                    warn!(%did, %note, "seeding failed");
                    return store.defer_account(did, &note);
                }
            };
            sent.push(*id);
            records.push(SeedRecord {
                collection,
                rkey,
                author: author.as_deref().unwrap_or(&head.declaration.owner),
                created_at,
                record: serde_json::from_str(&row.org_record)?,
            });
        }

        let count = records.len();
        let answer = match session.post::<Fostered>(
            "org.tangled.temp.server.seedRepo",
            &SeedRepo {
                repo_did: did.as_str(),
                manifest: &manifest,
                records,
            },
        ) {
            Ok(answer) if answer.results.len() == count => answer,
            Ok(_) => {
                let note = "results do not line up with the records sent";
                warn!(%did, note, "seeding failed");
                return store.defer_account(did, note);
            }
            Err(error) => {
                warn!(%did, %error, "seeding failed");
                return store.defer_account(did, &error.to_string());
            }
        };

        let mut failed = None;
        for (id, outcome) in sent.into_iter().zip(answer.results) {
            match outcome.error {
                None => ids.push(id),
                Some(error) => {
                    failed.get_or_insert(error);
                }
            }
        }
        store.mark_seeded(&ids)?;
        if let Some(error) = failed {
            warn!(%did, %error, "seeding failed");
            return store.defer_account(did, &error);
        }
        info!(%did, records = count, "repo seeded");
        if batch.len() < BATCH {
            break;
        }
    }
    finish(store, session, did)
}
