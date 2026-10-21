use std::sync::Arc;

use bobbin_knot_proxy::{MirrorProxy, ProxyResponse};
use futures::StreamExt as _;
use gix_hash::ObjectId;
use http::HeaderMap;
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::source::{Fetched, LanguageSource, SourceFuture};

const LIST_LANGUAGES: &str = "sh.tangled.git.temp.listLanguages";
const MAX_LANGUAGES_BYTES: usize = 256 * 1024;

#[derive(Deserialize)]
pub(crate) struct Language {
    pub(crate) name: SmolStr,
    pub(crate) size: i64,
}

#[derive(Deserialize)]
struct ListLanguages {
    languages: Vec<Language>,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: SmolStr,
}

pub struct MirrorSource {
    mirror: Arc<MirrorProxy>,
}

impl MirrorSource {
    pub fn new(mirror: Arc<MirrorProxy>) -> Self {
        Self { mirror }
    }

    async fn fetch_languages(&self, repo: &Did, commit: ObjectId) -> Fetched {
        let nsid = Nsid::new_static(LIST_LANGUAGES).expect("listLanguages NSID is valid");
        let commit = commit.to_string();
        let query = [
            ("repo", repo.as_str()),
            ("ref", commit.as_str()),
            ("indexedOnly", "true"),
        ];
        let response = match self
            .mirror
            .forward_raw(&nsid, &query, HeaderMap::new())
            .await
        {
            Ok(response) => response,
            Err(error) => return Fetched::Failed(error.to_string()),
        };
        let status = response.status();
        if status.is_client_error() {
            return match read_json::<ErrorBody>(response, MAX_LANGUAGES_BYTES).await {
                Ok(body) => Fetched::NotReady(body.error),
                Err(error) => Fetched::Failed(format!("mirror returned {status}: {error}")),
            };
        }
        if !status.is_success() {
            response.discard().await;
            return Fetched::Failed(format!("mirror returned {status}"));
        }
        match read_json::<ListLanguages>(response, MAX_LANGUAGES_BYTES).await {
            Ok(output) => Fetched::Languages(
                output
                    .languages
                    .into_iter()
                    .map(|l| (l.name, l.size))
                    .collect(),
            ),
            Err(error) => Fetched::Failed(error),
        }
    }
}

impl LanguageSource for MirrorSource {
    fn languages<'a>(&'a self, repo: &'a Did, commit: ObjectId) -> SourceFuture<'a, Fetched> {
        Box::pin(self.fetch_languages(repo, commit))
    }
}

pub(crate) async fn read_json<T: DeserializeOwned>(
    response: ProxyResponse,
    limit: usize,
) -> Result<T, String> {
    let mut body = response.into_body_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|error| error.to_string())?;
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(format!("mirror response is over {limit} bytes"));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}
