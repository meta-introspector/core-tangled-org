use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::Clock;
use jacquard_common::types::did::Did;
use lexicons::sh_tangled::identity::resolve_committers::ResolveCommittersOutput;
use serde_json::json;
use tracing::warn;

use crate::signer::ServiceSigner;

const RESOLVE_COMMITTERS: &str = "sh.tangled.identity.resolveCommitters";
const TIMEOUT: Duration = Duration::from_secs(1);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_COMMITTERS: usize = 251;
const MAX_COMMITTER_LEN: usize = 320;
const CACHE_CAPACITY: u64 = 4_096;
const CACHE_FRESHNESS: Duration = Duration::from_secs(30);

pub struct Deliberi {
    pub url: String,
    pub did: Did,
}

/// falls back to only the actor's did when deliberi is unset or fails
pub(crate) struct Committers {
    deliberi: Option<(Deliberi, Arc<ServiceSigner>)>,
    cache: moka::future::Cache<Did, Arc<[String]>>,
}

impl Committers {
    pub(crate) fn new(deliberi: Option<(Deliberi, Arc<ServiceSigner>)>) -> Self {
        Self {
            deliberi,
            cache: moka::future::Cache::builder()
                .max_capacity(CACHE_CAPACITY)
                .time_to_live(CACHE_FRESHNESS)
                .build(),
        }
    }

    pub(crate) async fn resolve(
        &self,
        http: &reqwest::Client,
        clock: &dyn Clock,
        actor: &Did,
    ) -> Arc<[String]> {
        let Some((deliberi, signer)) = &self.deliberi else {
            return Arc::from([actor.as_str().to_owned()]);
        };
        let now_secs = clock.now_unix_micros().raw() / 1_000_000;
        let fetch = fetch(http, deliberi, signer, actor, now_secs);
        match self.cache.try_get_with(actor.clone(), fetch).await {
            Ok(committers) => committers,
            Err(e) => {
                warn!(%actor, error = %e, "resolving verified committer emails failed");
                Arc::from([actor.as_str().to_owned()])
            }
        }
    }
}

async fn fetch(
    http: &reqwest::Client,
    deliberi: &Deliberi,
    signer: &ServiceSigner,
    actor: &Did,
    now_secs: u64,
) -> Result<Arc<[String]>, String> {
    let mut response = http
        .post(format!(
            "{}/xrpc/{RESOLVE_COMMITTERS}",
            deliberi.url.trim_end_matches('/')
        ))
        .bearer_auth(signer.token(deliberi.did.as_str(), RESOLVE_COMMITTERS, now_secs))
        .json(&json!({ "actor": actor.as_str() }))
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("deliberi returned {}", response.status()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err("deliberi response is too large".to_owned());
        }
        body.extend_from_slice(&chunk);
    }
    let output: ResolveCommittersOutput =
        serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    Ok(committers(actor, &output.committers).into())
}

/// lowercased because the activity index stores emails lowercased
fn committers(actor: &Did, resolved: &[impl AsRef<str>]) -> Vec<String> {
    let mut out = vec![actor.as_str().to_owned()];
    for value in resolved {
        let value = value.as_ref().trim().to_lowercase();
        if value.is_empty() || value.len() > MAX_COMMITTER_LEN || value.contains('\0') {
            continue;
        }
        let usable = match Did::new(value.as_str()) {
            Ok(did) => did.as_str() == actor.as_str(),
            Err(_) => value.contains('@'),
        };
        if usable && !out.contains(&value) {
            out.push(value);
            if out.len() == MAX_COMMITTERS {
                break;
            }
        }
    }
    out
}
