// repo lifecycle, mirroring knot-xrpc's repos.rs and branches.rs. a repo is an
// artifacts repo; its did is minted on plc with the knot's key, like knot2 does.

use knot_runtime::{OsEntropy, Signer};
use knot_types::{ActorId, BranchName, OwnerDid, RepoDid, RepoName, RepoRkey};
use knot_wire::WireError;
use serde::{Deserialize, Serialize};

use crate::error::KnotError;
use crate::knot::Knot;
use crate::plc;
use crate::respond::{Reply, empty_json, json_reply};
use crate::state::Hosted;

pub const CREATE_NSID: &str = "sh.tangled.repo.create";
pub const DELETE_NSID: &str = "sh.tangled.repo.delete";
pub const SET_DEFAULT_BRANCH_NSID: &str = "sh.tangled.repo.setDefaultBranch";

#[derive(Deserialize)]
struct CreateInput {
    rkey: RepoRkey,
    name: RepoName,
    #[serde(rename = "defaultBranch")]
    default_branch: Option<BranchName>,
    #[serde(default)]
    source: Option<serde_json::Value>,
    #[serde(rename = "repoDid")]
    repo_did: Option<RepoDid>,
}

#[derive(Serialize)]
struct CreateOutput {
    #[serde(rename = "repoDid")]
    repo_did: RepoDid,
    key: ActorId,
}

#[derive(Deserialize)]
struct DeleteInput {
    repo: RepoDid,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
struct SetDefaultBranchInput {
    repo: RepoDid,
    #[serde(rename = "defaultBranch")]
    default_branch: BranchName,
}

fn decode<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, KnotError> {
    serde_json::from_slice(body).map_err(|error| {
        KnotError::Wire(WireError::invalid_request(format!(
            "Invalid request body: {error}"
        )))
    })
}

fn is_admin(knot: &Knot, actor: &str) -> bool {
    knot.config.admins.iter().any(|admin| admin == actor)
}

// artifacts repo names allow letters, digits, '.', '_' and '-'
fn artifacts_name(did: &RepoDid) -> String {
    did.as_str()
        .trim_start_matches("did:")
        .chars()
        .map(|c| match c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            true => c,
            false => '-',
        })
        .collect()
}

fn json<T: Serialize>(value: &T) -> Result<Reply, KnotError> {
    serde_json::to_vec(value)
        .map(json_reply)
        .map_err(|error| KnotError::internal(error.to_string()))
}

pub async fn create(knot: &Knot, authorization: Option<&str>, body: &[u8]) -> Result<Reply, KnotError> {
    let actor = crate::auth::authenticate(knot, authorization, CREATE_NSID).await?;
    if !(is_admin(knot, actor.as_str()) || knot.config.open_admission) {
        return Err(KnotError::Wire(WireError::forbidden(
            "only knot admin or member may create repositories",
        )));
    }
    let input: CreateInput = decode(body)?;
    if knot
        .hosted_by_owner(actor.as_str(), input.rkey.as_str())
        .await?
        .is_some()
    {
        return Err(KnotError::Wire(WireError::conflict(
            "repository with that record key already exists for this owner",
        )));
    }
    if input.source.as_ref().is_some_and(|source| !source.is_null() && source != "") {
        return Err(KnotError::Wire(WireError::invalid_request(
            "forks and imports aren't available on this knot yet",
        )));
    }
    if input.repo_did.is_some() {
        return Err(KnotError::Wire(WireError::invalid_request(
            "reserve this repoDid for your own account via sh.tangled.repo.reserveKey before creating it",
        )));
    }

    let owner = OwnerDid::new(actor.as_str()).map_err(|error| KnotError::internal(error.to_string()))?;
    let signer = plc::signer(knot)?;
    let service_url = plc::service_url(knot)?;
    let nonce = knot_atproto::MintNonce::mint(&OsEntropy, &owner, &input.rkey);
    let prepared = knot_atproto::prepare_repo_did(&signer, &service_url, &nonce)
        .map_err(|error| KnotError::internal(error.to_string()))?;
    let repo_did = prepared.did.clone();

    let default_branch = input
        .default_branch
        .as_ref()
        .map(|branch| branch.as_str().to_string())
        .unwrap_or_else(|| "main".to_string());
    let artifacts = artifacts_name(&repo_did);
    let created = knot
        .artifacts()?
        .create(&artifacts, &default_branch, input.name.as_str())
        .await
        .map_err(|error| match error {
            KnotError::Wire(error) if error.status == http::StatusCode::CONFLICT => {
                KnotError::Wire(WireError::conflict("repository already exists on disk"))
            }
            other => other,
        })?;

    if let Err(error) = plc::submit(knot, &prepared).await {
        let _ = knot.artifacts()?.delete(&created.name).await;
        return Err(error);
    }

    knot.register(&Hosted {
        did: repo_did.as_str().to_string(),
        owner: owner.as_str().to_string(),
        rkey: input.rkey.as_str().to_string(),
        name: input.name.as_str().to_string(),
        artifacts: created.name,
        remote: created.remote,
        created_at: crate::clock::now_seconds(),
        // artifacts points HEAD at whichever branch lands first in an empty
        // repo; the knot keeps the branch the repo was created with
        default_branch: Some(default_branch.clone()),
    })
    .await?;

    json(&CreateOutput {
        repo_did,
        key: ActorId::from_secp256k1(signer.public_key().as_bytes()),
    })
}

async fn record_present(knot: &Knot, owner: &str, rkey: &str) -> Result<bool, KnotError> {
    let account = knot_types::AccountDid::new(owner.to_string())
        .map_err(|error| KnotError::internal(error.to_string()))?;
    let identity = knot_atproto::fetch_identity(
        &crate::transport::WorkerHttp,
        &crate::auth::plc_directory(knot)?,
        &account,
    )
    .await
    .map_err(|error| KnotError::upstream(error.to_string()))?;
    let mut url = identity.pds.url().clone();
    url.set_path(&format!(
        "{}/xrpc/com.atproto.repo.getRecord",
        url.path().trim_end_matches('/')
    ));
    url.query_pairs_mut()
        .append_pair("repo", owner)
        .append_pair("collection", "sh.tangled.repo")
        .append_pair("rkey", rkey);
    let response = knot_runtime::HttpTransport::execute(
        &crate::transport::WorkerHttp,
        knot_runtime::HttpRequest::get(url),
    )
    .await
    .map_err(|error| KnotError::upstream(error.to_string()))?;
    Ok(response.status.is_success())
}

pub async fn delete(knot: &Knot, authorization: Option<&str>, body: &[u8]) -> Result<Reply, KnotError> {
    let actor = crate::auth::authenticate(knot, authorization, DELETE_NSID).await?;
    let input: DeleteInput = decode(body)?;
    let Some(hosted) = knot.hosted(&input.repo).await? else {
        return Ok(empty_json());
    };
    let admin = is_admin(knot, actor.as_str());
    if !(admin || hosted.owner == actor.as_str()) {
        return Err(KnotError::Wire(WireError::forbidden(
            "only repository owner or a knot admin may delete it",
        )));
    }
    if input.force && !admin {
        return Err(KnotError::Wire(WireError::forbidden(
            "only knot admin may force a delete past the PDS record check",
        )));
    }
    if !input.force && record_present(knot, &hosted.owner, &hosted.rkey).await.unwrap_or(false) {
        return Err(KnotError::Wire(WireError::conflict(
            "sh.tangled.repo record still exists on the owner's PDS. Remove it there first or force the delete.",
        )));
    }
    knot.artifacts()?.delete(&hosted.artifacts).await?;
    knot.deregister(&input.repo).await?;
    crate::source::forget(&hosted.did);
    Ok(empty_json())
}

pub async fn set_default_branch(
    knot: &Knot,
    authorization: Option<&str>,
    body: &[u8],
) -> Result<Reply, KnotError> {
    let actor = crate::auth::authenticate(knot, authorization, SET_DEFAULT_BRANCH_NSID).await?;
    let input: SetDefaultBranchInput = decode(body)?;
    let hosted = knot
        .hosted(&input.repo)
        .await?
        .ok_or_else(|| KnotError::from(knot_wire::reads::repo_not_found()))?;
    if hosted.owner != actor.as_str() {
        return Err(KnotError::Wire(WireError::forbidden(
            "only repository owner or a collaborator may change its branches",
        )));
    }
    let snapshot = knot.snapshot_of(&hosted).await?;
    let branches: Vec<_> = snapshot
        .refs
        .iter()
        .filter(|(name, _)| knot_gitcore::is_branch(name))
        .collect();
    let wanted = input.default_branch.head_ref();
    if !branches.is_empty() && !branches.iter().any(|(name, _)| *name == wanted) {
        return Err(KnotError::Wire(WireError::not_found("no such branch to set as default")));
    }
    knot.set_default_branch(&input.repo, input.default_branch.as_str())
        .await?;
    crate::source::forget(&hosted.did);
    let update = knot_events::GitRefUpdate::new(input.repo.clone(), OwnerDid::new(hosted.owner.clone()).ok(), actor);
    let payload = serde_json::to_value(&update).map_err(|error| KnotError::internal(error.to_string()))?;
    knot.append_event(<knot_events::GitRefUpdate as knot_events::Publish>::NSID, payload, None)
        .await?;
    Ok(empty_json())
}
