use std::sync::Arc;

use bobbin_knot_proxy::{MirrorProxy, ProxyResponse};
use futures::StreamExt as _;
use gix_hash::ObjectId;
use http::{HeaderMap, HeaderValue, header::AUTHORIZATION};
use jacquard_common::deps::smol_str::SmolStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tracing::warn;

use crate::source::{Fetched, IndexedRepo, LanguageSource, Page, SourceFuture};

const LIST_LANGUAGES: &str = "sh.tangled.git.temp.listLanguages";
const LIST_INDEXED_LANGUAGES: &str = "sh.tangled.git.temp.listIndexedLanguages";
const MAX_LANGUAGES_BYTES: usize = 256 * 1024;
const MAX_PAGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Deserialize)]
struct Language {
    name: SmolStr,
    size: i64,
}

#[derive(Deserialize)]
struct ListLanguages {
    languages: Vec<Language>,
}

#[derive(Deserialize)]
struct ListIndexedLanguages {
    repos: Vec<RepoLanguages>,
    cursor: Option<SmolStr>,
}

#[derive(Deserialize)]
struct RepoLanguages {
    repo: Did,
    commit: SmolStr,
    languages: Vec<Language>,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: SmolStr,
}

type Bearer = dyn Fn(&Nsid, &Did) -> Result<HeaderValue, String> + Send + Sync;

pub struct MirrorSource {
    mirror: Arc<MirrorProxy>,
    bearer: Option<Box<Bearer>>,
}

impl MirrorSource {
    pub fn new(mirror: Arc<MirrorProxy>) -> Self {
        Self {
            mirror,
            bearer: None,
        }
    }

    pub fn with_bearer(
        mut self,
        bearer: impl Fn(&Nsid, &Did) -> Result<HeaderValue, String> + Send + Sync + 'static,
    ) -> Self {
        self.bearer = Some(Box::new(bearer));
        self
    }

    async fn fetch_page(&self, cursor: Option<&str>, limit: usize) -> Result<Page, String> {
        let nsid =
            Nsid::new_static(LIST_INDEXED_LANGUAGES).expect("listIndexedLanguages NSID is valid");
        let limit = limit.to_string();
        let mut query = vec![("limit", limit.as_str())];
        query.extend(cursor.map(|cursor| ("cursor", cursor)));
        let response = self
            .mirror
            .forward_raw(&nsid, &query, HeaderMap::new())
            .await
            .map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            let status = response.status();
            response.discard().await;
            return Err(format!("mirror returned {status}"));
        }
        let output: ListIndexedLanguages = read_json(response, MAX_PAGE_BYTES).await?;
        Ok(Page {
            repos: output.repos.into_iter().filter_map(indexed_repo).collect(),
            cursor: output.cursor,
        })
    }

    async fn fetch_languages(&self, repo: &Did, commit: ObjectId) -> Fetched {
        let nsid = Nsid::new_static(LIST_LANGUAGES).expect("listLanguages NSID is valid");
        let commit = commit.to_string();
        let query = [
            ("repo", repo.as_str()),
            ("ref", commit.as_str()),
            ("indexedOnly", "true"),
        ];
        let mut headers = HeaderMap::new();
        if let Some(bearer) = &self.bearer {
            match bearer(&nsid, repo) {
                Ok(value) => {
                    headers.insert(AUTHORIZATION, value);
                }
                Err(error) => return Fetched::Failed(error),
            }
        }
        let response = match self.mirror.forward_raw(&nsid, &query, headers).await {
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
    fn page<'a>(
        &'a self,
        cursor: Option<&'a str>,
        limit: usize,
    ) -> SourceFuture<'a, Result<Page, String>> {
        Box::pin(self.fetch_page(cursor, limit))
    }

    fn languages<'a>(&'a self, repo: &'a Did, commit: ObjectId) -> SourceFuture<'a, Fetched> {
        Box::pin(self.fetch_languages(repo, commit))
    }
}

fn indexed_repo(row: RepoLanguages) -> Option<IndexedRepo> {
    let Ok(commit) = ObjectId::from_hex(row.commit.as_bytes()) else {
        warn!(repo = %row.repo, commit = %row.commit, "mirror sent a malformed commit");
        return None;
    };
    Some(IndexedRepo {
        repo: row.repo,
        commit,
        languages: row
            .languages
            .into_iter()
            .map(|l| (l.name, l.size))
            .collect(),
    })
}

async fn read_json<T: DeserializeOwned>(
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
