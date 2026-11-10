use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bobbin_runtime::{Clock, RuntimeHasher};
use futures::StreamExt;
use http::{HeaderMap, StatusCode};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::AtUri;
use scc::HashMap as SccMap;
use serde::Deserialize;
use tokio::sync::{Semaphore, broadcast};
use tokio::time::Instant;

use crate::{KnotProxyError, MirrorProxy};

const LIST_RECORD_ORIGINS_NSID: &str = "org.tangled.temp.repo.listRecordOrigins";
const TICKET_COLLECTION: &str = "org.tangled.track.ticket";
// about 35 KiB a page, well under MAX_PAGE_BYTES
const PAGE_LIMIT: &str = "200";
const MAX_PAGE_BYTES: usize = 256 * 1024;
const RETRY_INITIAL: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(4);
const DONE_CHANNEL_DEPTH: usize = 256;

#[derive(Clone, Copy, Debug)]
pub struct FillConfig {
    pub concurrency: usize,
    pub max_wait: Duration,
    pub refill_interval: Duration,
}

impl Default for FillConfig {
    fn default() -> Self {
        Self {
            concurrency: 8,
            max_wait: Duration::from_secs(30),
            refill_interval: Duration::from_secs(10),
        }
    }
}

#[derive(Default)]
struct RepoFill {
    running: bool,
    last_started: Option<Instant>,
}

/// backfills only see the latest editor, so the opener comes from the mirror
pub struct TicketAuthors {
    memo: SccMap<AtUri<DefaultStr>, Did<DefaultStr>, RuntimeHasher>,
    repos: Mutex<HashMap<Did<DefaultStr>, RepoFill>>,
    running: AtomicUsize,
    permits: Semaphore,
    done: broadcast::Sender<Did<DefaultStr>>,
    mirror: Option<Arc<MirrorProxy>>,
    clock: Arc<dyn Clock>,
    config: FillConfig,
}

#[derive(Deserialize)]
struct OriginsPage {
    origins: Vec<Origin>,
    #[serde(default)]
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct Origin {
    rkey: Rkey<DefaultStr>,
    author: Did<DefaultStr>,
}

enum PageError {
    GiveUp(String),
    Retry(String),
}

impl TicketAuthors {
    pub fn new(
        mirror: Option<Arc<MirrorProxy>>,
        clock: Arc<dyn Clock>,
        hasher: RuntimeHasher,
        config: FillConfig,
    ) -> Arc<Self> {
        Arc::new(Self {
            memo: SccMap::with_hasher(hasher),
            repos: Mutex::new(HashMap::new()),
            running: AtomicUsize::new(0),
            permits: Semaphore::new(config.concurrency.max(1)),
            done: broadcast::channel(DONE_CHANNEL_DEPTH).0,
            mirror,
            clock,
            config,
        })
    }

    pub fn max_wait(&self) -> Duration {
        self.config.max_wait
    }

    pub fn get(&self, uri: &AtUri<DefaultStr>) -> Option<Did<DefaultStr>> {
        self.memo.read_sync(uri, |_, author| author.clone())
    }

    pub fn remember(&self, uri: &AtUri<DefaultStr>, author: Did<DefaultStr>) {
        let _ = self.memo.insert_sync(uri.clone(), author);
    }

    pub fn forget(&self, uri: &AtUri<DefaultStr>) {
        self.memo.remove_sync(uri);
    }

    pub fn any_running(&self) -> bool {
        self.running.load(Ordering::Acquire) > 0
    }

    pub fn is_running(&self, repo: &Did<DefaultStr>) -> bool {
        self.repos
            .lock()
            .expect("ticket authors mutex poisoned")
            .get(repo)
            .is_some_and(|fill| fill.running)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Did<DefaultStr>> {
        self.done.subscribe()
    }

    /// true means a done send is coming for the repo, false means don't wait on it
    pub fn kick(self: &Arc<Self>, repo: &Did<DefaultStr>) -> bool {
        let Some(mirror) = self.mirror.clone() else {
            return false;
        };
        let now = self.clock.now_instant();
        {
            let mut repos = self.repos.lock().expect("ticket authors mutex poisoned");
            let fill = repos.entry(repo.clone()).or_default();
            if fill.running {
                return true;
            }
            let too_soon = fill
                .last_started
                .is_some_and(|at| now < at + self.config.refill_interval);
            if too_soon {
                return false;
            }
            fill.running = true;
            fill.last_started = Some(now);
        }
        self.running.fetch_add(1, Ordering::AcqRel);
        let this = Arc::clone(self);
        let repo = repo.clone();
        tokio::spawn(async move {
            this.fill(&mirror, &repo).await;
            this.finish(repo);
        });
        true
    }

    pub async fn wait(&self, repo: &Did<DefaultStr>, cap: Duration) {
        let mut done = self.done.subscribe();
        let deadline = self.clock.now_instant() + cap;
        while self.is_running(repo) {
            tokio::select! {
                biased;
                _ = self.clock.sleep_until(deadline) => return,
                _ = done.recv() => {}
            }
        }
    }

    fn finish(&self, repo: Did<DefaultStr>) {
        if let Some(fill) = self
            .repos
            .lock()
            .expect("ticket authors mutex poisoned")
            .get_mut(&repo)
        {
            fill.running = false;
        }
        self.running.fetch_sub(1, Ordering::AcqRel);
        let _ = self.done.send(repo);
    }

    async fn fill(&self, mirror: &MirrorProxy, repo: &Did<DefaultStr>) {
        let Ok(_permit) = self.permits.acquire().await else {
            return;
        };
        let deadline = self.clock.now_instant() + self.config.max_wait;
        let mut cursor: Option<String> = None;
        let mut delay = RETRY_INITIAL;
        loop {
            match fetch_page(mirror, repo, cursor.as_deref()).await {
                Ok(page) => {
                    delay = RETRY_INITIAL;
                    for origin in page.origins {
                        if let Ok(uri) = AtUri::from_parts_owned(
                            repo.as_ref(),
                            TICKET_COLLECTION,
                            origin.rkey.as_ref(),
                        ) {
                            self.remember(&uri, origin.author);
                        }
                    }
                    match page.cursor {
                        Some(next) => cursor = Some(next),
                        None => return,
                    }
                }
                Err(PageError::GiveUp(why)) => {
                    tracing::debug!(repo = repo.as_ref(), why, "ticket authors fill gave up");
                    return;
                }
                Err(PageError::Retry(why)) => {
                    if self.clock.now_instant() + delay > deadline {
                        tracing::warn!(
                            repo = repo.as_ref(),
                            why,
                            "ticket authors fill ran out of hold time"
                        );
                        return;
                    }
                    self.clock.sleep(delay).await;
                    delay = (delay * 2).min(RETRY_MAX);
                }
            }
        }
    }
}

async fn fetch_page(
    mirror: &MirrorProxy,
    repo: &Did<DefaultStr>,
    cursor: Option<&str>,
) -> Result<OriginsPage, PageError> {
    let nsid =
        Nsid::new_static(LIST_RECORD_ORIGINS_NSID).expect("list record origins NSID is valid");
    let mut query = vec![
        ("repo", repo.as_ref()),
        ("collection", TICKET_COLLECTION),
        ("limit", PAGE_LIMIT),
    ];
    if let Some(cursor) = cursor {
        query.push(("cursor", cursor));
    }
    let response = mirror
        .forward_raw(&nsid, &query, HeaderMap::new())
        .await
        .map_err(|error| match error {
            KnotProxyError::PlaintextHttp { .. } | KnotProxyError::BlockedHost { .. } => {
                PageError::GiveUp(error.to_string())
            }
            _ => PageError::Retry(error.to_string()),
        })?;
    let status = response.status();
    if !status.is_success() {
        response.discard().await;
        let why = format!("mirror returned {status}");
        let retryable = matches!(
            status,
            StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT
        );
        return Err(if retryable {
            PageError::Retry(why)
        } else {
            PageError::GiveUp(why)
        });
    }
    let mut body = response.into_body_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|error| PageError::Retry(error.to_string()))?;
        if bytes.len().saturating_add(chunk.len()) > MAX_PAGE_BYTES {
            return Err(PageError::GiveUp("origins page is too large".to_owned()));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|error| PageError::GiveUp(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_runtime::SystemClock;
    use serde_json::json;
    use url::Url;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const REPO: &str = "did:plc:repo";

    fn authors_for(server: &MockServer, config: FillConfig) -> Arc<TicketAuthors> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let mirror = MirrorProxy::new(
            &Url::parse(&server.uri()).unwrap(),
            clock.clone(),
            RuntimeHasher::default(),
        )
        .unwrap();
        TicketAuthors::new(
            Some(Arc::new(mirror)),
            clock,
            RuntimeHasher::default(),
            config,
        )
    }

    fn uri(rkey: &str) -> AtUri<DefaultStr> {
        AtUri::from_parts_owned(REPO, TICKET_COLLECTION, rkey).unwrap()
    }

    fn repo() -> Did<DefaultStr> {
        Did::new_static(REPO).unwrap()
    }

    fn origin(rkey: &str, author: &str) -> serde_json::Value {
        json!({ "rkey": rkey, "author": author, "changeId": "abc", "createdAt": "2026-05-01T00:00:00Z" })
    }

    fn page(origins: Vec<serde_json::Value>, cursor: Option<&str>) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "repo": REPO,
            "collection": TICKET_COLLECTION,
            "cursor": cursor,
            "origins": origins,
        }))
    }

    fn origins_route() -> wiremock::MockBuilder {
        Mock::given(method("GET")).and(path("/xrpc/org.tangled.temp.repo.listRecordOrigins"))
    }

    #[tokio::test]
    async fn a_fill_pages_through_every_origin_and_announces_itself() {
        let server = MockServer::start().await;
        origins_route()
            .and(query_param("repo", REPO))
            .and(query_param("collection", TICKET_COLLECTION))
            .and(query_param("cursor", "a"))
            .respond_with(page(vec![origin("b", "did:plc:bob")], None))
            .mount(&server)
            .await;
        origins_route()
            .respond_with(page(vec![origin("a", "did:plc:alice")], Some("a")))
            .mount(&server)
            .await;
        let authors = authors_for(&server, FillConfig::default());
        let mut done = authors.subscribe();

        assert!(authors.kick(&repo()));
        assert_eq!(done.recv().await.unwrap(), repo());

        assert_eq!(authors.get(&uri("a")).unwrap().as_ref(), "did:plc:alice");
        assert_eq!(authors.get(&uri("b")).unwrap().as_ref(), "did:plc:bob");
        assert!(!authors.is_running(&repo()) && !authors.any_running());
    }

    #[tokio::test]
    async fn a_second_kick_while_running_is_single_flight() {
        let server = MockServer::start().await;
        origins_route()
            .respond_with(
                page(vec![origin("a", "did:plc:alice")], None)
                    .set_delay(Duration::from_millis(100)),
            )
            .expect(1)
            .mount(&server)
            .await;
        let authors = authors_for(&server, FillConfig::default());
        let mut done = authors.subscribe();

        assert!(authors.kick(&repo()));
        assert!(authors.kick(&repo()), "joins the running fill");
        done.recv().await.unwrap();
        assert!(
            !authors.kick(&repo()),
            "the refill interval holds a repo back after a fill"
        );
    }

    #[tokio::test]
    async fn a_missing_repo_gives_up_without_retrying() {
        let server = MockServer::start().await;
        origins_route()
            .respond_with(
                ResponseTemplate::new(404).set_body_json(json!({ "error": "RepoNotFound" })),
            )
            .expect(1)
            .mount(&server)
            .await;
        let authors = authors_for(&server, FillConfig::default());
        let mut done = authors.subscribe();
        authors.kick(&repo());
        done.recv().await.unwrap();
        assert!(authors.get(&uri("a")).is_none());
    }

    #[tokio::test]
    async fn a_failing_mirror_is_retried_until_the_hold_runs_out() {
        let server = MockServer::start().await;
        origins_route()
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let authors = authors_for(
            &server,
            FillConfig {
                max_wait: Duration::from_millis(700),
                ..FillConfig::default()
            },
        );
        let mut done = authors.subscribe();
        authors.kick(&repo());
        done.recv().await.unwrap();
        let attempts = server.received_requests().await.unwrap().len();
        assert!(attempts >= 2, "retried {attempts} times");
    }

    #[tokio::test]
    async fn no_mirror_means_no_fill() {
        let authors = TicketAuthors::new(
            None,
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
            FillConfig::default(),
        );
        assert!(!authors.kick(&repo()));
        assert!(!authors.any_running());
    }

    #[tokio::test]
    async fn wait_returns_once_the_fill_lands() {
        let server = MockServer::start().await;
        origins_route()
            .respond_with(
                page(vec![origin("a", "did:plc:alice")], None)
                    .set_delay(Duration::from_millis(100)),
            )
            .mount(&server)
            .await;
        let authors = authors_for(&server, FillConfig::default());
        authors.kick(&repo());
        authors.wait(&repo(), Duration::from_secs(5)).await;
        assert_eq!(authors.get(&uri("a")).unwrap().as_ref(), "did:plc:alice");
    }

    #[test]
    fn forget_drops_a_remembered_author() {
        let authors = TicketAuthors::new(
            None,
            Arc::new(SystemClock::new()),
            RuntimeHasher::default(),
            FillConfig::default(),
        );
        authors.remember(&uri("a"), Did::new_owned("did:plc:alice").unwrap());
        assert!(authors.get(&uri("a")).is_some());
        authors.forget(&uri("a"));
        assert!(authors.get(&uri("a")).is_none());
    }
}
