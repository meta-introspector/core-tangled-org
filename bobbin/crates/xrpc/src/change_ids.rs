use bobbin_knot_proxy::MirrorProxy;
use futures::StreamExt;
use http::HeaderMap;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use lexicons::org_tangled::temp::git::list_commits::ListCommitsOutput;
use quick_cache::sync::Cache;

const LIST_COMMITS_NSID: &str = "org.tangled.temp.git.listCommits";
const CHANGE_ID_HEADER: &str = "change-id";
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const DEFAULT_CAPACITY: usize = 8_192;

pub(crate) struct ChangeIdCache(Cache<DefaultStr, Option<DefaultStr>>);

impl Default for ChangeIdCache {
    fn default() -> Self {
        Self(Cache::new(DEFAULT_CAPACITY))
    }
}

impl ChangeIdCache {
    pub(crate) async fn get(
        &self,
        mirror: Option<&MirrorProxy>,
        repo: &Did<DefaultStr>,
        commit: &str,
    ) -> Option<DefaultStr> {
        if let Some(cached) = self.0.get(commit) {
            return cached;
        }
        let change = match fetch_change_id(mirror?, repo, commit).await {
            Ok(change) => change,
            Err(error) => {
                tracing::warn!(%repo, commit, %error, "looking up a commit change-id failed");
                return None;
            }
        };
        self.0.insert(DefaultStr::from(commit), change.clone());
        change
    }
}

async fn fetch_change_id(
    mirror: &MirrorProxy,
    repo: &Did<DefaultStr>,
    commit: &str,
) -> Result<Option<DefaultStr>, String> {
    let nsid = Nsid::new_static(LIST_COMMITS_NSID).expect("list commits NSID is valid");
    let response = mirror
        .forward_raw(
            &nsid,
            &[("repos", repo), ("ranges", commit), ("limit", "1")],
            HeaderMap::new(),
        )
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        let status = response.status();
        response.discard().await;
        return Err(format!("mirror returned {status}"));
    }

    let mut body = response.into_body_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|error| error.to_string())?;
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err("mirror list commits response is too large".to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    let output: ListCommitsOutput =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let found = output
        .commits
        .first()
        .ok_or_else(|| "mirror returned no commit".to_owned())?;
    Ok(found
        .extra_headers
        .iter()
        .find(|header| header.key == CHANGE_ID_HEADER)
        .map(|header| header.value.clone()))
}
