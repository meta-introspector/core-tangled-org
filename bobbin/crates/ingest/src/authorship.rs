use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use bobbin_edge_index::EdgeStore;
use bobbin_knot_proxy::TicketAuthors;
use bobbin_runtime::Clock;
use bobbin_types::edges::{Edge, ticket_by_edge};
use bobbin_types::search::{SearchDoc, SearchSink};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::AtUri;
use tokio::sync::Mutex;
use tokio::time::Instant;

struct HeldDoc {
    doc: SearchDoc,
    origin_edge: Option<Edge>,
    editor: Did<DefaultStr>,
}

#[derive(Default)]
struct Held {
    by_repo: HashMap<String, HashMap<String, HeldDoc>>,
}

impl Held {
    fn remove(&mut self, repo: &str, uri: &str) -> bool {
        let Some(docs) = self.by_repo.get_mut(repo) else {
            return false;
        };
        let removed = docs.remove(uri).is_some();
        if docs.is_empty() {
            self.by_repo.remove(repo);
        }
        removed
    }
}

#[derive(Default)]
struct Deferral {
    since: Option<Instant>,
    wanted: bool,
}

pub struct TicketAuthorship {
    authors: Arc<TicketAuthors>,
    store: Arc<EdgeStore>,
    clock: Arc<dyn Clock>,
    max_held: usize,
    // search writes happen under this lock, or flushing a held doc could overwrite a newer version
    held: Mutex<Held>,
    held_count: AtomicUsize,
    deferral: StdMutex<Deferral>,
}

impl TicketAuthorship {
    pub fn new(
        authors: Arc<TicketAuthors>,
        store: Arc<EdgeStore>,
        clock: Arc<dyn Clock>,
        max_held: usize,
    ) -> Arc<Self> {
        Arc::new(Self {
            authors,
            store,
            clock,
            max_held,
            held: Mutex::new(Held::default()),
            held_count: AtomicUsize::new(0),
            deferral: StdMutex::new(Deferral::default()),
        })
    }

    pub fn authors(&self) -> &Arc<TicketAuthors> {
        &self.authors
    }

    /// `editor` is the knot's x-tngl-editor, none for records no knot hosted
    pub async fn index<S: SearchSink>(
        &self,
        search: &S,
        source: &AtUri<DefaultStr>,
        mut doc: SearchDoc,
        editor: Option<Did<DefaultStr>>,
        first_version: bool,
        origin_edge: Option<Edge>,
    ) {
        let uri = source.as_ref();
        let Some(repo) = doc.repo.clone() else {
            search.upsert(doc).await;
            return;
        };
        let mut held = self.held.lock().await;
        self.unhold(&mut held, repo.as_ref(), uri);
        let known = self.authors.get(uri).or_else(|| {
            let editor = editor.clone().filter(|_| first_version)?;
            self.authors.remember(uri, editor.clone());
            Some(editor)
        });
        if let Some(author) = known {
            self.list_under(origin_edge.as_ref(), author.clone());
            doc.author = Some(author);
            search.upsert(doc).await;
            return;
        }
        let Some(editor) = editor else {
            // without an editor the repo did is the only author we have
            self.list_under(origin_edge.as_ref(), repo);
            search.upsert(doc).await;
            return;
        };
        let filling = self.authors.kick(repo.as_ref());
        if filling && self.held_count.load(Ordering::Acquire) < self.max_held {
            held.by_repo
                .entry(repo.as_ref().to_owned())
                .or_default()
                .insert(
                    uri.to_owned(),
                    HeldDoc {
                        doc,
                        origin_edge,
                        editor,
                    },
                );
            self.held_count.fetch_add(1, Ordering::AcqRel);
        } else {
            // the latest editor stands in for an opener the mirror doesn't know
            self.list_under(origin_edge.as_ref(), editor);
            search.upsert(doc).await;
        }
    }

    fn list_under(&self, origin_edge: Option<&Edge>, author: Did<DefaultStr>) {
        if let Some(edge) = origin_edge.and_then(|edge| ticket_by_edge(edge, author)) {
            self.store.add(edge);
        }
    }

    pub async fn remove<S: SearchSink>(&self, search: &S, source: &AtUri<DefaultStr>) {
        let uri = source.as_ref();
        let mut held = self.held.lock().await;
        if let Some(repo) = bobbin_types::ids::owner_did_from_aturi(source) {
            self.unhold(&mut held, repo.as_ref(), uri);
        }
        self.authors.forget(uri);
        // earlier flushes may have listed it under its author, so clear the edges too
        self.store.remove_source(source);
        search.remove(source).await;
    }

    pub async fn flush<S: SearchSink>(&self, search: &S, repo: &str) {
        let mut held = self.held.lock().await;
        if self.authors.is_running(repo) {
            return;
        }
        let Some(docs) = held.by_repo.remove(repo) else {
            return;
        };
        self.held_count.fetch_sub(docs.len(), Ordering::AcqRel);
        for (
            uri,
            HeldDoc {
                mut doc,
                origin_edge,
                editor,
            },
        ) in docs
        {
            match self.authors.get(&uri) {
                Some(author) => {
                    self.list_under(origin_edge.as_ref(), author.clone());
                    doc.author = Some(author);
                }
                None => self.list_under(origin_edge.as_ref(), editor),
            }
            search.upsert(doc).await;
        }
    }

    pub async fn flush_idle<S: SearchSink>(&self, search: &S) {
        let repos: Vec<String> = self.held.lock().await.by_repo.keys().cloned().collect();
        for repo in repos {
            self.flush(search, &repo).await;
        }
    }

    fn unhold(&self, held: &mut Held, repo: &str, uri: &str) {
        if held.remove(repo, uri) {
            self.held_count.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn blocked(&self) -> bool {
        self.authors.any_running() || self.held_count.load(Ordering::Acquire) > 0
    }

    fn expired(&self, since: Instant) -> bool {
        self.clock.now_instant().duration_since(since) >= self.authors.max_hold()
    }

    /// stops waiting one max hold after the first time it was blocked
    pub fn defer_promotion(&self) -> bool {
        let mut deferral = self.deferral.lock().expect("deferral mutex poisoned");
        if !self.blocked() {
            deferral.since = None;
            return false;
        }
        let since = *deferral
            .since
            .get_or_insert_with(|| self.clock.now_instant());
        if self.expired(since) {
            return false;
        }
        deferral.wanted = true;
        true
    }

    pub fn release_promotion(&self) -> bool {
        let mut deferral = self.deferral.lock().expect("deferral mutex poisoned");
        if !deferral.wanted {
            return false;
        }
        let blocked = self.blocked() && !deferral.since.is_some_and(|since| self.expired(since));
        if blocked {
            return false;
        }
        deferral.wanted = false;
        true
    }

    pub fn promotion_deadline(&self) -> Option<Instant> {
        let deferral = self.deferral.lock().expect("deferral mutex poisoned");
        deferral
            .since
            .filter(|_| deferral.wanted)
            .map(|since| since + self.authors.max_hold())
    }
}
