
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use worker::*;

use crate::claim::{self, ClaimError, SitesStore};
use crate::kvmap;
use crate::serviceauth::{self, XrpcError};
use crate::sites;


fn render_error(e: XrpcError) -> Result<Response> {
    if e.name == "Internal" {
        console_warn!("xrpc {} error: {}", e.status, e.message);
        return Response::from_json(&json!({ "error": "Internal", "message": "Internal error" }))
            .map(|r| r.with_status(500));
    }
    Response::from_json(&json!({ "error": e.name, "message": e.message }))
        .map(|r| r.with_status(e.status))
}

fn ok_json(value: serde_json::Value) -> Result<Response, XrpcError> {
    Response::from_json(&value).map_err(|e| XrpcError::internal(format!("failed to encode response: {}", e)))
}

fn internal(msg: String) -> XrpcError {
    XrpcError::internal(msg)
}

fn claim_error_to_xrpc(err: ClaimError) -> XrpcError {
    match err {
        ClaimError::DomainTaken => XrpcError::new(
            "DomainTaken",
            "That domain is already claimed by another user.",
            409,
        ),
        ClaimError::DomainCooldown => XrpcError::new(
            "DomainCooldown",
            "That domain was recently released and is in a 30-day cooldown period.",
            409,
        ),
        ClaimError::AlreadyClaimed => XrpcError::new(
            "AlreadyClaimed",
            "You already have an active domain claim; release it before claiming a new one.",
            409,
        ),
        ClaimError::InvalidSubdomain => XrpcError::new(
            "InvalidSubdomain",
            "Invalid subdomain. Use a lowercase letter/digit label (1-63 chars, no leading or trailing hyphen) under a supported TLD.",
            400,
        ),
        ClaimError::DomainPermanent => XrpcError::new(
            "DomainPermanent",
            "Your tngl.sh domain is tied to your handle and cannot be released.",
            409,
        ),
        ClaimError::Store(msg) => internal(format!("database error: {}", msg)),
    }
}

fn store(env: &Env) -> Result<SitesStore, XrpcError> {
    let db = env
        .d1("SITES_DB")
        .map_err(|_| XrpcError::internal("SITES_DB is not configured"))?;
    Ok(SitesStore::d1(db))
}

fn allowed_tlds(env: &Env) -> Result<Vec<String>, XrpcError> {
    let raw = env
        .var("SITES_ALLOWED_TLDS")
        .map_err(|_| XrpcError::internal("SITES_ALLOWED_TLDS is not configured"))?
        .to_string();
    Ok(raw.split(',').map(|s| s.to_string()).collect())
}

fn tlds_ref(allowed: &[String]) -> Vec<&str> {
    allowed.iter().map(|s| s.as_str()).collect()
}

fn query_param(url: &Url, name: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

fn require_non_empty(field: &str, value: &str) -> Result<String, XrpcError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(XrpcError::new(
            "InvalidRequest",
            format!("'{}' must not be empty", field),
            400,
        ));
    }
    Ok(trimmed.to_string())
}

async fn verify_sd(req: &Request, env: &Env, nsid: &str) -> Result<String, XrpcError> {
    let did = serviceauth::verify(req, env, nsid).await?;
    let sd = env
        .var("SITES_SD_DID")
        .map_err(|_| XrpcError::internal("SITES_SD_DID is not configured"))?
        .to_string();
    if did != sd {
        return Err(XrpcError::auth("issuer is not the sites deploy service"));
    }
    Ok(did)
}


#[derive(Deserialize)]
struct ClaimDomainBody {
    domain: String,
}

#[derive(Deserialize)]
struct ReleaseDomainBody {
    domain: String,
}

#[derive(Deserialize)]
struct UpdateSiteConfigBody {
    #[serde(rename = "repoDid")]
    repo_did: String,
    name: String,
    rkey: String,
    knot: String,
    branch: String,
    dir: String,
    #[serde(default, rename = "isIndex")]
    is_index: bool,
}

#[derive(Deserialize)]
struct RepoDidBody {
    #[serde(rename = "repoDid")]
    repo_did: String,
}

#[derive(Deserialize)]
struct RecordDeployBody {
    #[serde(rename = "repoDid")]
    repo_did: String,
    branch: String,
    dir: String,
    #[serde(rename = "commitSha")]
    commit_sha: String,
    status: String,
    trigger: String,
    #[serde(default)]
    error: String,
}


async fn handle_claim_domain(mut req: Request, env: &Env) -> Result<Response, XrpcError> {
    let did = serviceauth::verify(&req, env, "org.tangled.temp.site.claimDomain").await?;
    let body: ClaimDomainBody = req
        .json()
        .await
        .map_err(|_| XrpcError::new("InvalidRequest", "request body must be JSON", 400))?;
    let domain = body.domain.trim().to_string();

    let allowed = allowed_tlds(env)?;
    let store = store(env)?;
    claim::claim(&store, Utc::now(), &did, &domain, &tlds_ref(&allowed))
        .await
        .map_err(claim_error_to_xrpc)?;

    ok_json(json!({ "domain": domain }))
}

async fn handle_get_domain_claim(req: Request, env: &Env) -> Result<Response, XrpcError> {
    let did = serviceauth::verify(&req, env, "org.tangled.temp.site.getDomainClaim").await?;
    let store = store(env)?;
    match store
        .active_domain_for_did(&did)
        .await
        .map_err(|e| internal(e))?
    {
        Some(domain) => ok_json(json!({ "domain": domain })),
        None => ok_json(json!({})),
    }
}

async fn handle_release_domain(mut req: Request, env: &Env) -> Result<Response, XrpcError> {
    let did = serviceauth::verify(&req, env, "org.tangled.temp.site.releaseDomain").await?;
    let body: ReleaseDomainBody = req
        .json()
        .await
        .map_err(|_| XrpcError::new("InvalidRequest", "request body must be JSON", 400))?;
    let domain = body.domain.trim().to_string();

    let store = store(env)?;

                let active = match store.active_domain_for_did(&did).await {
        Ok(Some(d)) => d,
        Ok(None) => {
            return Err(XrpcError::new(
                "DomainNotFound",
                "No active claim on this domain for this account.",
                404,
            ))
        }
        Err(e) => return Err(internal(e)),
    };
    if active != domain {
        return Err(XrpcError::new(
            "DomainNotFound",
            "No active claim on this domain for this account.",
            404,
        ));
    }

    if claim::is_permanent_domain(&domain) {
        return Err(claim_error_to_xrpc(ClaimError::DomainPermanent));
    }

    match claim::release(&store, Utc::now(), &did, &domain).await {
        Err(e) => return Err(claim_error_to_xrpc(e)),
        Ok(false) => {
            return Err(XrpcError::new(
                "DomainNotFound",
                "No active claim on this domain for this account.",
                404,
            ))
        }
        Ok(true) => {}
    }

    let kv = env
        .kv("SITES")
        .map_err(|_| XrpcError::internal("SITES KV is not configured"))?;
    kv.put(&domain, "")
        .map_err(|e| internal(e.to_string()))?
        .execute()
        .await
        .map_err(|e| XrpcError::internal(format!("failed to invalidate serving mapping: {}", e)))?;

    let rows = match store.delete_repos_for_owner(&did).await {
        Ok(rows) => rows,
        Err(e) => {
            console_warn!("releaseDomain: removing site rows failed: {}", e);
            Vec::new()
        }
    };
    if let Ok(bucket) = env.bucket("SITES_BUCKET") {
        for row in &rows {
            if let Err(e) =
                kvmap::delete_r2_prefix(&bucket, &format!("{}/{}/", row.owner_did, row.rkey)).await
            {
                console_warn!("releaseDomain: R2 cleanup for {} failed: {}", row.repo_did, e);
            }
        }
    }

    ok_json(json!({}))
}

async fn handle_get_domain_claim_for_did(
    req: Request,
    env: &Env,
) -> Result<Response, XrpcError> {
    let _did = verify_sd(&req, env, "org.tangled.temp.site.getDomainClaimForDid").await?;
    let url = req.url().map_err(|e| internal(e.to_string()))?;
    let Some(target) = query_param(&url, "did") else {
        return Err(XrpcError::new(
            "InvalidRequest",
            "missing 'did' query parameter",
            400,
        ));
    };
    let store = store(env)?;
    match store
        .active_domain_for_did(&target)
        .await
        .map_err(|e| internal(e))?
    {
        Some(domain) => ok_json(json!({ "domain": domain })),
        None => ok_json(json!({})),
    }
}

async fn handle_update_site_config(
    mut req: Request,
    env: &Env,
    ctx: &Context,
) -> Result<Response, XrpcError> {
    let did = serviceauth::verify(&req, env, "org.tangled.temp.repo.updateSiteConfig").await?;
    let body: UpdateSiteConfigBody = req
        .json()
        .await
        .map_err(|_| XrpcError::new("InvalidRequest", "request body must be JSON", 400))?;

    let branch = require_non_empty("branch", &body.branch)?;
    let rkey = require_non_empty("rkey", &body.rkey)?;
    let name = require_non_empty("name", &body.name)?;
    let knot = require_non_empty("knot", &body.knot)?;

    let store = store(env)?;
    let Some(domain) = store
        .active_domain_for_did(&did)
        .await
        .map_err(|e| internal(e))?
    else {
        return Err(XrpcError::new(
            "NoDomainClaim",
            "This account has no active domain claim.",
            403,
        ));
    };
    let Some(dir) = sites::normalize_dir(&body.dir) else {
        return Err(XrpcError::new("InvalidDirectory", "Invalid directory path.", 400));
    };

    store
        .update_site_config(
            &body.repo_did,
            &did,
            &name,
            &rkey,
            &knot,
            &branch,
            &dir,
            body.is_index,
        )
        .await
        .map_err(|e| {
            if e == sites::ERR_NOT_OWNER {
                XrpcError::new(
                    "NotOwner",
                    "This repository's site config belongs to another account.",
                    403,
                )
            } else {
                internal(e)
            }
        })?;

            let kv = env
        .kv("SITES")
        .map_err(|_| XrpcError::internal("SITES KV is not configured"))?;
    let mut rebuild_err = None;
    for _ in 0..2 {
        match kvmap::rebuild_for_domain(&kv, &store, &domain).await {
            Ok(()) => {
                rebuild_err = None;
                break;
            }
            Err(e) => rebuild_err = Some(e),
        }
    }
    if let Some(e) = rebuild_err {
        return Err(internal(format!(
            "config saved but the serving mapping update failed: {}",
            e
        )));
    }

    let _ = trigger_deploy(env, ctx, body.repo_did, None);

    ok_json(json!({}))
}

/// queued = the fetch reached the deploy service; the deploy runs detached (ctx.wait_until)
enum DeployTrigger {
    Queued,
    Disabled,
}

/// an omitted trigger is sitesd's config-change deploy
fn trigger_deploy(
    env: &Env,
    ctx: &Context,
    repo_did: String,
    trigger: Option<&'static str>,
) -> DeployTrigger {
    let Some(aud) = env
        .var("SITES_SD_URL")
        .ok()
        .map(|v| v.to_string())
        .filter(|v| !v.is_empty())
    else {
        console_warn!("deploy triggers are disabled: SITES_SD_URL is not set");
        return DeployTrigger::Disabled;
    };
    let url = format!("{}/deploy", aud.trim_end_matches('/'));
    ctx.wait_until(async move {
        let mut payload = json!({ "repoDid": repo_did });
        if let Some(trigger) = trigger {
            payload["trigger"] = json!(trigger);
        }
        let payload = payload.to_string();
        let mut headers = Headers::new();
        if headers.set("content-type", "application/json").is_err() {
            return;
        }
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(wasm_bindgen::JsValue::from_str(&payload)));
        let Ok(request) = Request::new_with_init(&url, &init) else {
            return;
        };
        match Fetch::Request(request).send().await {
            Ok(res) if res.status_code() >= 300 => {
                console_warn!("deploy trigger rejected: HTTP {}", res.status_code());
            }
            Ok(_) => {}
            Err(e) => {
                console_warn!("deploy trigger failed: {}", e);
            }
        }
    });
    DeployTrigger::Queued
}

async fn handle_deploy_site(mut req: Request, env: &Env, ctx: &Context) -> Result<Response, XrpcError> {
    let did = serviceauth::verify(&req, env, "org.tangled.temp.repo.deploySite").await?;
    let body: RepoDidBody = req
        .json()
        .await
        .map_err(|_| XrpcError::new("InvalidRequest", "request body must be JSON", 400))?;

    let store = store(env)?;
    match store.deploy_context(&body.repo_did).await.map_err(internal)? {
        Some(dc) if dc.owner_did == did => {}
        Some(_) => {
            return Err(XrpcError::new(
                "NotOwner",
                "only the site's owner can redeploy it",
                403,
            ))
        }
        None => {
            return Err(XrpcError::new(
                "SiteNotFound",
                "no site configuration for this repository",
                404,
            ))
        }
    }

    match trigger_deploy(env, ctx, body.repo_did, Some("manual")) {
        DeployTrigger::Queued => ok_json(json!({})),
        DeployTrigger::Disabled => Err(XrpcError::new(
            "WorkerUnavailable",
            "site deploys are disabled on this deployment",
            503,
        )),
    }
}

async fn handle_get_site_config(req: Request, env: &Env) -> Result<Response, XrpcError> {
    let did = serviceauth::verify(&req, env, "org.tangled.temp.repo.getSiteConfig").await?;
    let url = req.url().map_err(|e| internal(e.to_string()))?;
    let Some(repo_did) = query_param(&url, "repoDid") else {
        return Err(XrpcError::new(
            "InvalidRequest",
            "missing 'repoDid' query parameter",
            400,
        ));
    };
    let store = store(env)?;
        if let Some(row) = store.get_repo(&repo_did).await.map_err(|e| internal(e))? {
        if row.owner_did != did {
            return Err(XrpcError::new(
                "NotOwner",
                "Only the repository owner can read this site's config.",
                403,
            ));
        }
    }
    match store
        .get_site_config(&repo_did)
        .await
        .map_err(|e| internal(e))?
    {
        Some(config) => ok_json(json!({
            "config": {
                "branch": config.branch,
                "dir": config.dir,
                "isIndex": config.is_index,
            }
        })),
        None => ok_json(json!({})),
    }
}

/// fixed window, matching the lexicon maxLength, so truncation is detectable
const DEPLOY_HISTORY_LIMIT: i32 = 20;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeployHistoryEntry {
    status: String,
    trigger: String,
    branch: String,
    dir: String,
    commit_sha: String,
    error: String,
    created_at: String,
}

async fn handle_get_deploy_history(req: Request, env: &Env) -> Result<Response, XrpcError> {
    let did = serviceauth::verify(&req, env, "org.tangled.temp.repo.getDeployHistory").await?;
    let url = req.url().map_err(|e| internal(e.to_string()))?;
    let Some(repo_did) = query_param(&url, "repoDid") else {
        return Err(XrpcError::new(
            "InvalidRequest",
            "missing 'repoDid' query parameter",
            400,
        ));
    };

    let store = store(env)?;
    match store.deploy_context(&repo_did).await.map_err(internal)? {
        Some(dc) if dc.owner_did == did => {}
        Some(_) => {
            return Err(XrpcError::new(
                "NotOwner",
                "Only the repository owner can read this site's deploy history.",
                403,
            ))
        }
        None => {
            return Err(XrpcError::new(
                "SiteNotFound",
                "no site configuration for this repository",
                404,
            ))
        }
    }

    let deploys = store
        .deploy_history_for_repo(&repo_did, DEPLOY_HISTORY_LIMIT)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|row| DeployHistoryEntry {
            status: row.status,
            trigger: row.trigger,
            branch: row.branch,
            dir: row.dir,
            commit_sha: row.commit_sha,
            error: row.error,
            created_at: row.created_at,
        })
        .collect::<Vec<_>>();

    ok_json(json!({ "deploys": deploys }))
}

async fn handle_disable_site(mut req: Request, env: &Env) -> Result<Response, XrpcError> {
    let did = serviceauth::verify(&req, env, "org.tangled.temp.repo.disableSite").await?;
    let body: RepoDidBody = req
        .json()
        .await
        .map_err(|_| XrpcError::new("InvalidRequest", "request body must be JSON", 400))?;

    let store = store(env)?;
            let Some(row) = store
        .get_repo(&body.repo_did)
        .await
        .map_err(|e| internal(e))?
    else {
        return Err(XrpcError::new(
            "SiteNotFound",
            "This repository has no site configuration.",
            404,
        ));
    };
    if row.owner_did != did {
        return Err(XrpcError::new(
            "NotOwner",
            "Only the repository owner can disable this site.",
            403,
        ));
    }
    if store
        .get_site_config(&body.repo_did)
        .await
        .map_err(|e| internal(e))?
        .is_none()
    {
        return Err(XrpcError::new(
            "SiteNotFound",
            "This repository has no site configuration.",
            404,
        ));
    }

    let bucket = env
        .bucket("SITES_BUCKET")
        .map_err(|_| XrpcError::internal("SITES_BUCKET is not configured"))?;
    kvmap::delete_r2_prefix(&bucket, &format!("{}/{}/", row.owner_did, row.rkey))
        .await
        .map_err(|e| internal(e))?;

    store
        .delete_repo_and_config(&body.repo_did)
        .await
        .map_err(|e| internal(e))?;

    let kv = env
        .kv("SITES")
        .map_err(|_| XrpcError::internal("SITES KV is not configured"))?;
    if let Some(domain) = store
        .active_domain_for_did(&row.owner_did)
        .await
        .map_err(|e| internal(e))?
    {
        kvmap::rebuild_for_domain(&kv, &store, &domain)
            .await
            .map_err(|e| internal(e))?;
    }

    ok_json(json!({}))
}

async fn handle_get_deploy_context(req: Request, env: &Env) -> Result<Response, XrpcError> {
    let _did = verify_sd(&req, env, "org.tangled.temp.repo.getDeployContext").await?;
    let url = req.url().map_err(|e| internal(e.to_string()))?;
    let Some(repo_did) = query_param(&url, "repoDid") else {
        return Err(XrpcError::new(
            "InvalidRequest",
            "missing 'repoDid' query parameter",
            400,
        ));
    };
    let store = store(env)?;
    match store
        .deploy_context(&repo_did)
        .await
        .map_err(|e| internal(e))?
    {
        Some(dc) => ok_json(json!({
            "ownerDid": dc.owner_did,
            "domain": dc.domain,
            "name": dc.name,
            "rkey": dc.rkey,
            "knot": dc.knot,
            "branch": dc.branch,
            "dir": dc.dir,
            "isIndex": dc.is_index,
        })),
        None => ok_json(json!({})),
    }
}

async fn handle_record_deploy(mut req: Request, env: &Env) -> Result<Response, XrpcError> {
    let _did = verify_sd(&req, env, "org.tangled.temp.repo.recordDeploy").await?;
    let body: RecordDeployBody = req
        .json()
        .await
        .map_err(|_| XrpcError::new("InvalidRequest", "request body must be JSON", 400))?;

    if body.status != "success" && body.status != "failure" {
        return Err(XrpcError::new(
            "InvalidRequest",
            "status must be 'success' or 'failure'",
            400,
        ));
    }
    if !matches!(body.trigger.as_str(), "config_change" | "push" | "manual") {
        return Err(XrpcError::new(
            "InvalidRequest",
            "trigger must be 'config_change', 'push' or 'manual'",
            400,
        ));
    }

    let store = store(env)?;
    store
        .insert_deploy(
            &body.repo_did,
            &body.branch,
            &body.dir,
            &body.commit_sha,
            &body.status,
            &body.trigger,
            &body.error,
        )
        .await
        .map_err(|e| internal(e))?;

    ok_json(json!({}))
}


pub async fn route(req: Request, env: Env, ctx: Context) -> Result<Response> {
    let url = req.url()?;
    let path = url.path().to_string();
    let nsid = path.trim_start_matches("/xrpc/").to_string();
    if nsid.is_empty() || nsid.contains('/') {
        return render_error(XrpcError::new("MethodNotFound", "unknown xrpc method", 404));
    }

        let is_query = matches!(
        nsid.as_str(),
        "org.tangled.temp.site.getDomainClaim"
            | "org.tangled.temp.site.getDomainClaimForDid"
            | "org.tangled.temp.repo.getSiteConfig"
            | "org.tangled.temp.repo.getDeployContext"
            | "org.tangled.temp.repo.getDeployHistory"
    );
    let want = if is_query {
        Method::Get
    } else {
        Method::Post
    };
    if req.method() != want {
        return render_error(XrpcError::new(
            "MethodNotAllowed",
            "wrong HTTP method for this lexicon method",
            405,
        ));
    }

    let result = match nsid.as_str() {
        "org.tangled.temp.site.claimDomain" => handle_claim_domain(req, &env).await,
        "org.tangled.temp.site.getDomainClaim" => handle_get_domain_claim(req, &env).await,
        "org.tangled.temp.site.releaseDomain" => handle_release_domain(req, &env).await,
        "org.tangled.temp.site.getDomainClaimForDid" => {
            handle_get_domain_claim_for_did(req, &env).await
        }
        "org.tangled.temp.repo.updateSiteConfig" => handle_update_site_config(req, &env, &ctx).await,
        "org.tangled.temp.repo.getSiteConfig" => handle_get_site_config(req, &env).await,
        "org.tangled.temp.repo.getDeployHistory" => handle_get_deploy_history(req, &env).await,
        "org.tangled.temp.repo.deploySite" => handle_deploy_site(req, &env, &ctx).await,
        "org.tangled.temp.repo.disableSite" => handle_disable_site(req, &env).await,
        "org.tangled.temp.repo.getDeployContext" => handle_get_deploy_context(req, &env).await,
        "org.tangled.temp.repo.recordDeploy" => handle_record_deploy(req, &env).await,
        other => Err(XrpcError::new(
            "MethodNotFound",
            format!("unknown xrpc method {}", other),
            404,
        )),
    };

    match result {
        Ok(resp) => Ok(resp),
        Err(e) => render_error(e),
    }
}