use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::{HeaderMap, StatusCode};
use knot_acl::{KnotAcl, can_admin_knot};
use knot_capability::Capability;
use knot_cob::{ChangeId, CobHome, CobStore, parse_cob_ref};
use knot_git::{RefUpdate, Repo};
use knot_index::Resolved;
use knot_record::chain;
use knot_runtime::{Clock, HttpRequest, HttpTransport, Signer};
use knot_types::{ActorId, CobId, ObjectFormat, Oid, RefName, RepoDid, TypeName, UnixSeconds};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::XrpcState;
use crate::error::XrpcError;
use crate::forks::{self, Upstream};
use crate::{decode, run_blocking};

pub const TRIGGER_ROUTE: &str = "/xrpc/org.tangled.temp.server.handoverRepo";
pub const ACK_ROUTE: &str = "/xrpc/org.tangled.temp.server.ackHandover";
pub const CANCEL_ROUTE: &str = "/xrpc/org.tangled.temp.server.cancelHandover";
pub(crate) const SIDECAR: &str = "tangled.handover.json";
pub(crate) const SETTLED: &str = "tangled.handover.done";

const COBS_PREFIX: &str = "refs/cobs/";
const ACK_CONTEXT: &str = "org.tangled.temp.handover.ack.v1";
const BOOT_WIDTH: usize = 4;
const FOSTER_DOWN_AFTER: usize = 3;

#[derive(Default)]
pub struct HandoverSessions {
    running: std::sync::Mutex<BTreeMap<RepoDid, CancellationToken>>,
}

impl HandoverSessions {
    fn locked(&self) -> std::sync::MutexGuard<'_, BTreeMap<RepoDid, CancellationToken>> {
        self.running
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn acquire(self: &Arc<Self>, repo: &RepoDid) -> Option<HandoverLease> {
        let mut running = self.locked();
        (!running.contains_key(repo)).then(|| {
            let token = CancellationToken::new();
            running.insert(repo.clone(), token.clone());
            HandoverLease {
                sessions: Arc::clone(self),
                repo: repo.clone(),
                token,
            }
        })
    }

    fn stop(&self, repo: &RepoDid) -> Option<CancellationToken> {
        self.locked().get(repo).cloned()
    }
}

pub struct HandoverLease {
    sessions: Arc<HandoverSessions>,
    repo: RepoDid,
    token: CancellationToken,
}

impl Drop for HandoverLease {
    fn drop(&mut self) {
        self.sessions.locked().remove(&self.repo);
    }
}

fn mark_settled(repo_path: &Path) -> std::io::Result<()> {
    std::fs::write(repo_path.join(SETTLED), b"")
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FosterKnot(Url);

impl FosterKnot {
    pub fn new(raw: &str) -> Result<Self, String> {
        let url = Url::parse(raw).map_err(|_| format!("foster url {raw} isn't a url"))?;
        let trusted = matches!(url.scheme(), "https")
            || matches!(url.scheme(), "http") && host_is_loopback(&url);
        if !trusted {
            return Err(format!(
                "foster url {raw} must be https, or http on loopback. a foster knot is \
                 trusted over tls or not at all"
            ));
        }
        Ok(Self(url))
    }

    fn url(&self, path: &str) -> Url {
        let mut url = self.0.clone();
        url.path_segments_mut()
            .expect("an http url always has segments")
            .extend(path.split('/'));
        url
    }
}

fn host_is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct HandoverJob {
    repo: RepoDid,
    foster: FosterKnot,
    triggered_at: UnixSeconds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl HandoverJob {
    fn read(repo_path: &Path) -> Option<Result<Self, serde_json::Error>> {
        std::fs::read(repo_path.join(SIDECAR))
            .ok()
            .map(|bytes| serde_json::from_slice(&bytes))
    }

    fn write(&self, repo_path: &Path) -> std::io::Result<()> {
        let staged = tempfile::Builder::new()
            .prefix(&format!("{SIDECAR}.tmp."))
            .tempfile_in(repo_path)?;
        std::fs::write(staged.path(), serde_json::to_vec(self)?)?;
        std::fs::rename(staged.path(), repo_path.join(SIDECAR))
    }
}

#[derive(Deserialize)]
struct HandoverInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    #[serde(rename = "fosterUrl")]
    foster_url: String,
}

pub(crate) async fn trigger<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate(&headers, &method).await?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden(
            "only a knot admin may pull a repo back from its foster knot",
        ));
    }
    let input: HandoverInput = decode(&body)?;
    crate::reads::require_hosted(&state, input.repo_did.clone())?;
    let foster = FosterKnot::new(&input.foster_url).map_err(XrpcError::invalid_request)?;
    let lease = state
        .handover_sessions
        .acquire(&input.repo_did)
        .ok_or_else(|| {
            XrpcError::conflict("a handover for this repo is already running on this knot")
        })?;
    let repo_path = state
        .layout
        .repo_path(&input.repo_did)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    HandoverJob {
        repo: input.repo_did.clone(),
        foster: foster.clone(),
        triggered_at: state.now(),
        error: None,
    }
    .write(&repo_path)
    .map_err(|error| XrpcError::internal(format!("writing the handover job: {error}")))?;
    tokio::spawn(drive(Arc::clone(&state), input.repo_did.clone(), lease));
    Ok((
        StatusCode::OK,
        Json(serde_json::json!({
            "repoDid": input.repo_did,
            "state": "running",
        })),
    )
        .into_response())
}

#[derive(Deserialize)]
struct CancelInput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
}

pub(crate) async fn cancel<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    body: Bytes,
) -> Result<Response, XrpcError> {
    let actor = state.authenticate(&headers, &method).await?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if !can_admin_knot(&acl, &actor).is_allowed() {
        return Err(XrpcError::forbidden(
            "only a knot admin may abandon a handover job",
        ));
    }
    let input: CancelInput = decode(&body)?;
    if let Some(running) = state.handover_sessions.stop(&input.repo_did) {
        running.cancel();
    }
    let repo_path = state
        .layout
        .repo_path(&input.repo_did)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    let sidecar = repo_path.join(SIDECAR);
    if !sidecar.is_file() {
        return Err(XrpcError::not_found(format!(
            "{} has no handover job to abandon",
            input.repo_did
        )));
    }
    std::fs::remove_file(&sidecar)
        .map_err(|error| XrpcError::internal(format!("removing the handover job: {error}")))?;
    mark_settled(&repo_path).map_err(|error| {
        XrpcError::internal(format!("settling the abandoned handover: {error}"))
    })?;
    tracing::info!(
        repo = %input.repo_did,
        "the handover job is abandoned and won't be staged again. a live pull stops at its next step"
    );
    Ok((
        StatusCode::OK,
        Json(serde_json::json!({ "repoDid": input.repo_did })),
    )
        .into_response())
}

async fn drive<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    repo: RepoDid,
    lease: HandoverLease,
) -> Result<usize, XrpcError> {
    tokio::select! {
        () = lease.token.cancelled() => {
            tracing::info!(repo = %repo, "the handover was canceled. its job is abandoned");
            Ok(0)
        }
        outcome = finish(&state, &repo) => {
            match &outcome {
                Ok(records) => tracing::info!(repo = %repo, records = *records, "the handover finished. every fostered record of this repo is home"),
                Err(error) => tracing::error!(repo = %repo, %error, "the handover didn't complete. its job stays for a replay"),
            };
            outcome
        }
    }
}

pub(crate) async fn finish<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
) -> Result<usize, XrpcError> {
    let repo_path = state
        .layout
        .repo_path(repo)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    let job = match HandoverJob::read(&repo_path) {
        Some(Ok(job)) => job,
        Some(Err(error)) => {
            return Err(XrpcError::internal(format!(
                "the handover sidecar for {repo} wouldn't decode: {error}"
            )));
        }
        None => {
            return Err(XrpcError::not_found(format!(
                "{repo} has no handover pending"
            )));
        }
    };
    match handover(state, repo, &job.foster).await {
        Ok(records) => {
            std::fs::remove_file(repo_path.join(SIDECAR)).map_err(|error| {
                XrpcError::internal(format!("retiring the finished handover job: {error}"))
            })?;
            mark_settled(&repo_path).map_err(|error| {
                XrpcError::internal(format!("settling the finished handover: {error}"))
            })?;
            Ok(records)
        }
        Err(error) => {
            HandoverJob {
                error: Some(error.to_string()),
                ..job
            }
            .write(&repo_path)
            .map_err(|write_error| {
                XrpcError::internal(format!("recording the failed handover: {write_error}"))
            })?;
            Err(error)
        }
    }
}

async fn handover<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &RepoDid,
    foster: &FosterKnot,
) -> Result<usize, XrpcError> {
    let url = foster.url(repo.as_str());
    let (object_format, advertised) = match advertised_cobs(state, &url).await? {
        Shadow::Absent => {
            tracing::info!(
                repo = %repo,
                "the foster knot doesn't shadow this repo, so its foster era is settled"
            );
            return Ok(0);
        }
        Shadow::Hosted(object_format, advertised) => (object_format, advertised),
    };
    if advertised.is_empty() {
        return Err(XrpcError::bad_gateway(format!(
            "the foster knot hosts {repo} with no cobs to its name, so an empty shadow \
             can't hand anything back"
        )));
    }
    let key = foster_key(state, foster).await?;
    let upstream = Upstream::Remote(url);

    let layout = state.layout.clone();
    let target = repo.clone();
    let wanted = advertised.clone();
    let (local_format, local, missing) = run_blocking(move || {
        let git = layout.open(&target)?;
        let local: BTreeMap<String, Oid> = git
            .references()?
            .into_iter()
            .map(|record| (record.name.as_str().to_owned(), record.target))
            .collect();
        let missing: BTreeSet<Oid> = wanted
            .iter()
            .filter(|(type_name, object, tip)| local.get(&cob_ref(type_name, *object)) != Some(tip))
            .map(|(_, _, tip)| *tip)
            .collect();
        Ok::<_, XrpcError>((git.object_format(), local, missing))
    })
    .await?;
    if local_format != object_format {
        return Err(XrpcError::invalid_request(
            "the foster knot and this knot disagree on the repo's object format",
        ));
    }
    let wants: Vec<Oid> = missing.into_iter().collect();
    let haves: Vec<Oid> = local.values().copied().collect();
    if !wants.is_empty() {
        forks::pull_objects(state, &upstream, repo, wants, haves, object_format).await?;
    }
    let settled = Arc::clone(state);
    let target = repo.clone();
    let graphs = advertised.clone();
    let placed = local;
    let seeded = run_blocking(move || {
        let _guard = settled.cob_locks.repo(&target);
        let git = settled.layout.open(&target)?;
        let store = CobStore::new(&git);
        let home = CobHome::from(&target);
        for (type_name, object, tip) in &graphs {
            let history = crate::foster::history_of(type_name).ok_or_else(|| {
                XrpcError::bad_gateway(format!(
                    "the foster knot serves {} cobs whose history model this knot doesn't know",
                    type_name.as_str()
                ))
            })?;
            store.verify_type_from_tip(
                &home,
                type_name,
                *object,
                ChangeId::new(*tip),
                history,
                &key,
            )?;
        }
        apply_cob_refs(&git, &graphs, &placed)?;
        let signer = settled.secrets.signer(&settled.knot_did)?;
        crate::social::reconcile(&settled, &git, &target, &signer, settled.now())?;
        let seeded = crate::foster::seeded_versions(&store)?;
        confirm_local_leaves(&git, &seeded)?;
        Ok(seeded)
    })
    .await?;
    confirm_foster_serving(state, foster, repo, &seeded).await?;
    send_ack(state, foster, repo, seeded.len(), state.now()).await?;
    Ok(seeded.len())
}

fn cob_ref(type_name: &TypeName, object: CobId) -> String {
    format!("{COBS_PREFIX}{type_name}/{object}")
}

enum Shadow {
    Absent,
    Hosted(ObjectFormat, Vec<(TypeName, CobId, Oid)>),
}

async fn advertised_cobs(
    state: &XrpcState<impl HttpTransport, impl Clock>,
    url: &Url,
) -> Result<Shadow, XrpcError> {
    let refs = match knot_pack::remote_refs(state.git_http.as_ref(), url, &[COBS_PREFIX]).await {
        Ok(refs) => refs,
        Err(knot_pack::FetchError::Status(status)) if status.get() == 404 => {
            return Ok(Shadow::Absent);
        }
        Err(other) => return Err(forks::map_fetch(other)),
    };
    let parsed = refs
        .refs
        .iter()
        .filter(|record| record.name.as_str().starts_with(COBS_PREFIX))
        .map(|record| match parse_cob_ref(record.name.as_str()) {
            Some((type_name, object)) => Ok((type_name, object, record.target)),
            None => Err(XrpcError::bad_gateway(format!(
                "the foster knot serves a ref outside the cob ref rules: {}",
                record.name.as_str()
            ))),
        })
        .collect::<Result<Vec<_>, XrpcError>>()?;
    Ok(Shadow::Hosted(refs.object_format, parsed))
}

fn apply_cob_refs(
    git: &Repo,
    graphs: &[(TypeName, CobId, Oid)],
    placed: &BTreeMap<String, Oid>,
) -> Result<(), XrpcError> {
    let updates = graphs
        .iter()
        .filter_map(|(type_name, object, tip)| {
            let name = cob_ref(type_name, *object);
            let parsed = RefName::new(&name).expect("a served cob ref name parses");
            match placed.get(&name) {
                None => Some(Ok(RefUpdate::Create {
                    name: parsed,
                    new: *tip,
                })),
                Some(&old) if old == *tip => None,
                Some(&old) => Some(git.merge_base(old, *tip).map_err(XrpcError::from).and_then(
                    |base| {
                        (base == Some(old))
                            .then_some(RefUpdate::Update {
                                name: parsed,
                                old,
                                new: *tip,
                            })
                            .ok_or_else(|| {
                                XrpcError::bad_gateway(format!(
                                    "the foster knot serves {name} at {tip}, which isn't \
                                         ahead of the local {old}"
                                ))
                            })
                    },
                )),
            }
        })
        .collect::<Result<Vec<_>, XrpcError>>()?;
    if !updates.is_empty() {
        git.update_refs(&updates)?;
    }
    Ok(())
}

fn confirm_local_leaves(
    git: &Repo,
    seeded: &[crate::foster::SeededVersion],
) -> Result<(), XrpcError> {
    let leaves = futures::executor::block_on(chain::leaves(git))?;
    seeded.iter().try_for_each(|version| {
        (leaves.get(&version.address.mst_key()) == Some(&version.produces.cid()))
            .then_some(())
            .ok_or_else(|| {
                XrpcError::internal(format!(
                    "the rebuilt chain doesn't serve {} at {} the way the foster knot's \
                     last change recorded it",
                    version.address.mst_key().as_str(),
                    version.produces.cid()
                ))
            })
    })
}

async fn foster_key<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    foster: &FosterKnot,
) -> Result<ActorId, XrpcError> {
    let described = get_json(
        state.git_http.as_ref(),
        foster.url("xrpc/org.tangled.knot.describeKnot"),
    )
    .await?;
    let did = described["did"].as_str().ok_or_else(|| {
        XrpcError::bad_gateway("describeKnot on the foster knot leaves out its own did")
    })?;
    let fostering = described["capabilities"]
        .as_array()
        .is_some_and(|capabilities| {
            capabilities
                .iter()
                .any(|token| token.as_str() == Some(Capability::Foster.token()))
        });
    if !fostering {
        return Err(XrpcError::invalid_request(format!(
            "{did} doesn't take fostered repos"
        )));
    }
    let document = get_json(state.git_http.as_ref(), foster.url(".well-known/did.json")).await?;
    if document["id"].as_str() != Some(did) {
        return Err(XrpcError::bad_gateway(format!(
            "the did document served by {} belongs to a different knot than the one that \
             served describeKnot",
            foster.0.as_str()
        )));
    }
    let wanted = format!("{did}#{}", knot_atproto::ATPROTO_METHOD);
    let multibase = document["verificationMethod"]
        .as_array()
        .and_then(|methods| {
            methods
                .iter()
                .find(|method| method["id"].as_str() == Some(wanted.as_str()))
        })
        .and_then(|method| method["publicKeyMultibase"].as_str())
        .ok_or_else(|| {
            XrpcError::bad_gateway(
                "the foster knot's did document publishes no multikey under #atproto",
            )
        })?;
    ActorId::new(multibase)
        .map_err(|_| XrpcError::bad_gateway("the foster knot's multikey doesn't parse as a key"))
}

async fn confirm_foster_serving<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    foster: &FosterKnot,
    repo: &RepoDid,
    seeded: &[crate::foster::SeededVersion],
) -> Result<(), XrpcError> {
    for version in seeded {
        let mut url = foster.url("xrpc/com.atproto.repo.getRecord");
        url.query_pairs_mut()
            .append_pair("repo", repo.as_str())
            .append_pair("collection", version.address.collection().as_str())
            .append_pair("rkey", version.address.rkey().as_str());
        let served = get_json(state.git_http.as_ref(), url).await?;
        let cid = served["cid"].as_str().ok_or_else(|| {
            XrpcError::bad_gateway(format!(
                "the foster knot served getRecord for {} without a cid",
                version.address.at_uri(repo)
            ))
        })?;
        if cid != version.produces.cid().to_string() {
            return Err(XrpcError::internal(format!(
                "the foster knot serves {} at {cid} while its own graph recorded {}",
                version.address.at_uri(repo),
                version.produces.cid()
            )));
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct AckSigned<'a> {
    context: &'static str,
    #[serde(rename = "repoDid")]
    repo_did: &'a RepoDid,
    records: usize,
    #[serde(rename = "ackedAt")]
    acked_at: UnixSeconds,
}

#[derive(Serialize)]
struct AckBody<'a> {
    #[serde(flatten)]
    signed: AckSigned<'a>,
    signature: String,
}

async fn send_ack<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    foster: &FosterKnot,
    repo: &RepoDid,
    records: usize,
    now: UnixSeconds,
) -> Result<(), XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let signed = AckSigned {
        context: ACK_CONTEXT,
        repo_did: repo,
        records,
        acked_at: now,
    };
    let bytes = serde_ipld_dagcbor::to_vec(&signed)
        .map_err(|error| XrpcError::internal(error.to_string()))?;
    let ack = AckBody {
        signed,
        signature: URL_SAFE_NO_PAD.encode(signer.sign(&bytes).as_bytes()),
    };
    let body = serde_json::to_vec(&ack)
        .map_err(|error| XrpcError::internal(error.to_string()))?
        .into();
    let response = state
        .git_http
        .execute(HttpRequest::post(
            foster.url(ACK_ROUTE.trim_start_matches('/')),
            body,
        ))
        .await
        .map_err(|error| {
            XrpcError::bad_gateway(format!("the foster knot wouldn't take the ack: {error}"))
        })?;
    if response.status.is_success() {
        return Ok(());
    }
    Err(XrpcError::bad_gateway(format!(
        "the foster knot refused the ack with {}: {}",
        response.status.as_u16(),
        String::from_utf8_lossy(&response.body)
    )))
}

async fn get_json(http: &dyn HttpTransport, url: Url) -> Result<serde_json::Value, XrpcError> {
    let response = http.execute(HttpRequest::get(url)).await.map_err(|error| {
        XrpcError::bad_gateway(format!("the foster knot is unreachable: {error}"))
    })?;
    if !response.status.is_success() {
        return Err(XrpcError::bad_gateway(format!(
            "the foster knot returned {} where a document belonged",
            response.status.as_u16()
        )));
    }
    serde_json::from_slice(&response.body).map_err(|error| {
        XrpcError::bad_gateway(format!(
            "the foster knot returned bytes that aren't json: {error}"
        ))
    })
}

pub fn recover(state: &XrpcState<impl HttpTransport, impl Clock>) -> Vec<RepoDid> {
    crate::imports::child_dirs(state.layout.scratch_dir())
        .into_iter()
        .flat_map(|method| crate::imports::child_dirs(&method))
        .flat_map(|shard| crate::imports::child_dirs(&shard))
        .filter_map(|repo_path| match HandoverJob::read(&repo_path) {
            Some(Ok(job)) => matches!(state.index.owner_of(&job.repo), Resolved::Ready(Some(_)))
                .then_some(job.repo),
            Some(Err(error)) => {
                tracing::error!(path = %repo_path.display(), %error, "couldn't decode the handover sidecar; leaving it alone");
                None
            }
            None => None,
        })
        .collect()
}

fn stage_all(state: &XrpcState<impl HttpTransport, impl Clock>, foster: &FosterKnot) -> usize {
    state
        .index
        .native_repos()
        .into_iter()
        .filter_map(|repo| {
            let path = state.layout.repo_path(&repo).ok()?;
            (!(path.join(SIDECAR).exists() || path.join(SETTLED).exists())).then_some((repo, path))
        })
        .filter(|(repo, path)| {
            HandoverJob {
                repo: repo.clone(),
                foster: foster.clone(),
                triggered_at: state.now(),
                error: None,
            }
            .write(path)
            .map_err(
                |error| tracing::error!(repo = %repo, %error, "couldn't stage the handover job"),
            )
            .is_ok()
        })
        .count()
}

pub async fn run_boot<H: HttpTransport, C: Clock>(
    state: Arc<XrpcState<H, C>>,
    shutdown: CancellationToken,
    auto: Option<FosterKnot>,
) {
    if let Some(foster) = &auto {
        match foster_key(&state, foster).await {
            Ok(_) => {
                let staged = stage_all(&state, foster);
                if staged > 0 {
                    tracing::info!(
                        repos = staged,
                        "a configured foster knot means every hosted repo gets its shadowed records pulled home"
                    );
                }
            }
            Err(error) => tracing::error!(
                %error,
                "social.foster_url doesn't answer as a foster knot, so no handovers are staged this boot"
            ),
        }
    }
    let pending = recover(&state);
    if pending.is_empty() {
        return;
    }
    tracing::info!(
        repos = pending.len(),
        "handover jobs that a crash left half-finished will now replay"
    );
    let mut foster_down_streak = 0usize;
    for batch in pending.chunks(BOOT_WIDTH) {
        if shutdown.is_cancelled() {
            return;
        }
        let running = batch
            .iter()
            .filter_map(|repo| {
                let lease = state.handover_sessions.acquire(repo)?;
                Some(tokio::spawn(drive(Arc::clone(&state), repo.clone(), lease)))
            })
            .collect::<Vec<_>>();
        let mut foster_down = 0usize;
        let mut otherwise = false;
        for outcome in futures::future::join_all(running).await {
            match outcome {
                Ok(Err(error)) if error.status() == StatusCode::BAD_GATEWAY => foster_down += 1,
                Ok(_) => otherwise = true,
                Err(error) => {
                    otherwise = true;
                    tracing::error!(%error, "a handover replay task died");
                }
            }
        }
        foster_down_streak = if otherwise {
            0
        } else {
            foster_down_streak + foster_down
        };
        if foster_down_streak >= FOSTER_DOWN_AFTER {
            tracing::error!(
                streak = foster_down_streak,
                "the foster knot keeps answering with gateway errors, so the remaining handovers wait for the next boot"
            );
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foster_url_takes_https_or_loopback_http_with_a_host() {
        assert!(FosterKnot::new("https://foster.nel.pet").is_ok());
        assert!(FosterKnot::new("http://127.0.0.1:7433").is_ok());
        assert!(FosterKnot::new("http://localhost:9110").is_ok());
        assert!(FosterKnot::new("http://foster.nel.pet").is_err());
        assert!(FosterKnot::new("ftp://foster.nel.pet").is_err());
        assert!(FosterKnot::new("not a url").is_err());
        assert!(FosterKnot::new("https://").is_err());
    }

    #[test]
    fn a_repo_url_hangs_off_the_foster_base() {
        let foster = FosterKnot::new("https://foster.nel.pet/").unwrap();
        let repo = RepoDid::new("did:plc:feralpearl").unwrap();
        assert_eq!(
            foster.url(repo.as_str()).as_str(),
            "https://foster.nel.pet/did:plc:feralpearl"
        );
    }
}
