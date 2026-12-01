mod actor;
mod cursor;

pub use actor::{ActorIndex, ActorIndexError, ActorIndexStats, ActorSuggestion};
pub use bobbin_query::{Sort, TicketKind, TicketState};
pub use cursor::{SearchCursor, SearchKey, SearchOffset, SearchOffsetError};

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::ops::Bound;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bobbin_runtime::{Clock, SleepFuture};
use bobbin_types::search::{SearchDoc, SearchSink};
use jacquard_common::DefaultStr;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::string::{AtUri, Did};
use tantivy::collector::sort_key::{SortByStaticFastValue, SortByString};
use tantivy::collector::{Count, TopDocs};
use tantivy::directory::{Directory, RamDirectory, WatchCallback};
use tantivy::query::{
    AllQuery, BooleanQuery, BoostQuery, ConstScoreQuery, EmptyQuery, Occur, PhrasePrefixQuery,
    PhraseQuery, Query, RangeQuery, TermQuery, TermSetQuery,
};
use tantivy::schema::{
    FAST, Field, IndexRecordOption, STORED, Schema, TEXT, TextFieldIndexing, TextOptions, Value,
};
use tantivy::store::{Compressor, ZstdCompressor};
use tantivy::tokenizer::TextAnalyzer;
use tantivy::{
    DocAddress, DocId, Index, IndexReader, IndexSettings, IndexWriter, Order, ReloadPolicy, Score,
    Searcher, SegmentReader, TantivyDocument, TantivyError, Term,
};
use thiserror::Error;
use tokio::sync::{Notify, Semaphore, mpsc, oneshot};
use tokio::time::Instant;
use tracing::warn;

pub const DEFAULT_WRITER_HEAP_BYTES: usize = 20_000_000;
/// only sizes the initial hash table because `single_segment_index_writer` grows instead of flushing
const REPO_WRITER_BYTES: usize = 1 << 20;
/// the maximum of offset plus limit
pub const MAX_WINDOW: usize = 10_000;
const BATCH_INTERVAL: Duration = Duration::from_millis(250);
const WRITER_IDLE_RELEASE: Duration = Duration::from_secs(2);
const BULK_BATCH_INTERVAL: Duration = Duration::from_secs(1);
const BULK_BATCH_MIN_OPS: usize = 2_048;
const TITLE_BOOST: f32 = 4.0;
const TOPIC_BOOST: f32 = 2.0;
const PREFIX_WEIGHT: f32 = 0.5;
const FORK_WEIGHT: f32 = 0.5;
const IS_FORK: &str = "is_fork";
const MIN_PREFIX_CHARS: usize = 2;
const MAX_PREFIX_TERMS: usize = 3;
const WRITE_QUEUE_CAPACITY: usize = 4096;
const DOCSTORE_CACHE_BLOCKS_PER_SEGMENT: usize = 32;
const LABEL_DEFINITION_NSID: &str = "org.tangled.label.definition";
const MAX_LABEL_DEFINITIONS: usize = 1_000;
const TERM_SET_THRESHOLD: usize = 8;
const CREATED_AT: &str = "created_at";
const URI: &str = "uri";
const SEARCHES_PER_CORE: usize = 2;
/// how long a search waits for a free slot before it's turned away
const SLOT_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug)]
pub struct SearchHit {
    pub uri: AtUri<DefaultStr>,
    pub nsid: Nsid<DefaultStr>,
    pub score: f32,
}

#[derive(Debug)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub next: Option<SearchCursor>,
    /// the number of matches on all pages
    pub total: u64,
    pub state_counts: Option<StateCounts>,
}

impl SearchPage {
    fn empty(state_counts: bool) -> Self {
        Self {
            hits: Vec::new(),
            next: None,
            total: 0,
            state_counts: state_counts.then(StateCounts::default),
        }
    }
}

/// the number of matches for each state without the state filters
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StateCounts {
    pub open: u64,
    pub closed: u64,
    pub completed: u64,
}

impl StateCounts {
    fn slot(&mut self, state: TicketState) -> &mut u64 {
        match state {
            TicketState::Open => &mut self.open,
            TicketState::Closed => &mut self.closed,
            TicketState::Completed => &mut self.completed,
        }
    }
}

#[derive(Debug, Error)]
pub enum SearchError {
    #[error("tantivy: {0}")]
    Tantivy(#[from] TantivyError),
    #[error("offset + limit must not exceed {MAX_WINDOW}; follow the cursor instead")]
    WindowTooLarge,
    #[error("this cursor belongs to a created sort")]
    CursorSortMismatch,
    #[error("indexed uri is invalid: {0}")]
    InvalidUri(String),
    #[error("indexed nsid is invalid: {0}")]
    InvalidNsid(String),
    #[error("indexed document missing field: {0}")]
    MissingField(&'static str),
    #[error("search blocking task cancelled: {0}")]
    Cancelled(String),
    #[error("every search slot stayed busy")]
    Busy,
}

/// a free text term that can contain a phrase
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TextTerm {
    pub text: String,
    pub negated: bool,
    pub prefix: bool,
}

#[derive(Clone, Debug)]
pub struct SearchRequest {
    /// all positive terms must match
    pub text: Vec<TextTerm>,
    pub filters: SearchFilters,
    pub sort: Sort,
    pub cursor: SearchCursor,
    pub limit: u32,
    pub state_counts: bool,
}

impl SearchRequest {
    pub fn new(limit: u32) -> Self {
        Self {
            text: Vec::new(),
            filters: SearchFilters::default(),
            sort: Sort::Relevance,
            cursor: SearchCursor::Start,
            limit,
            state_counts: false,
        }
    }

    /// makes a request from words that spaces separate
    pub fn words(q: &str, limit: u32) -> Self {
        Self {
            text: q
                .split_whitespace()
                .map(|w| TextTerm {
                    text: w.to_owned(),
                    negated: false,
                    prefix: false,
                })
                .collect(),
            ..Self::new(limit)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SearchFilters {
    pub nsid: Option<Nsid<DefaultStr>>,
    pub author: Option<Did<DefaultStr>>,
    pub repo: Option<Did<DefaultStr>>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    /// all facets must match
    pub facets: Vec<Facet>,
}

impl SearchFilters {
    pub fn is_empty(&self) -> bool {
        self.nsid.is_none()
            && self.author.is_none()
            && self.repo.is_none()
            && self.since.is_none()
            && self.until.is_none()
            && self.facets.is_empty()
    }

    /// a facet that must match one of no values rules out every document
    fn never_match(&self) -> bool {
        self.facets.iter().any(|f| !f.negated && f.kind.is_empty())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Facet {
    pub negated: bool,
    pub kind: FacetKind,
}

impl Facet {
    pub fn is(kind: FacetKind) -> Self {
        Self {
            negated: false,
            kind,
        }
    }

    pub fn not(kind: FacetKind) -> Self {
        Self {
            negated: true,
            kind,
        }
    }
}

/// a list matches one of its values
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FacetKind {
    State(Vec<TicketState>),
    Kind(Vec<TicketKind>),
    /// the rkeys of label definitions
    Label(Vec<Rkey<DefaultStr>>),
    /// the account that opened a ticket, or the owner of any other record
    Author(Vec<Did<DefaultStr>>),
    Assignee(Vec<Did<DefaultStr>>),
    Repo(Vec<Did<DefaultStr>>),
}

impl FacetKind {
    fn is_empty(&self) -> bool {
        match self {
            Self::State(v) => v.is_empty(),
            Self::Kind(v) => v.is_empty(),
            Self::Label(v) => v.is_empty(),
            Self::Author(v) | Self::Assignee(v) | Self::Repo(v) => v.is_empty(),
        }
    }
}

enum Edit {
    Upsert(Box<SearchDoc>),
    Remove(AtUri<DefaultStr>),
}

enum WriteOp {
    Edit(Edit),
    Flush(oneshot::Sender<()>),
    /// waits for a pending batch, cutting short the bulk interval
    Committed(oneshot::Sender<()>),
}

pub struct SearchIndex {
    inner: Arc<Inner>,
    /// searches are cpu bound and more than two per core only slow each other down
    slots: Arc<Semaphore>,
}

struct Inner {
    engine: Engine,
    reader: IndexReader,
    tx: mpsc::Sender<WriteOp>,
}

pub struct RepoIndex {
    engine: Engine,
    searcher: Searcher,
}

impl RepoIndex {
    pub fn build(docs: impl IntoIterator<Item = SearchDoc>) -> Result<Self, SearchError> {
        let (schema, fields) = schema();
        let mut docs = docs.into_iter().peekable();
        // tantivy panics querying a zero-doc segment, but an index with no segments works
        let index = match docs.peek() {
            None => Index::builder().schema(schema).create_in_ram()?,
            Some(_) => {
                let mut writer = Index::builder()
                    .schema(schema)
                    .single_segment_index_writer::<TantivyDocument>(
                        RamDirectory::create(),
                        REPO_WRITER_BYTES,
                    )?;
                for doc in docs {
                    writer.add_document(document(fields, &doc))?;
                }
                writer.finalize()?
            }
        };
        let reader: IndexReader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()?;
        Ok(Self {
            engine: Engine::of(&index, fields)?,
            searcher: reader.searcher(),
        })
    }

    pub fn search(&self, request: &SearchRequest) -> Result<SearchPage, SearchError> {
        if request.filters.never_match() {
            return Ok(SearchPage::empty(request.state_counts));
        }
        self.engine.search(&self.searcher, request)
    }

    pub fn label_keys(
        &self,
        repo: &Did<DefaultStr>,
        names: &[String],
    ) -> Result<HashMap<String, Vec<Rkey<DefaultStr>>>, SearchError> {
        self.engine.label_keys(&self.searcher, repo, names)
    }
}

struct Engine {
    fields: Fields,
    analyzer: TextAnalyzer,
}

impl Engine {
    fn of(index: &Index, fields: Fields) -> Result<Self, SearchError> {
        let analyzer = index.tokenizer_for_field(fields.title)?;
        Ok(Self { fields, analyzer })
    }
}

fn schema() -> (Schema, Fields) {
    let mut sb = Schema::builder();
    let exact = TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer("raw")
            .set_index_option(IndexRecordOption::Basic)
            .set_fieldnorms(false),
    );
    let uri = sb.add_text_field(URI, exact.clone() | STORED | FAST);
    let nsid = sb.add_text_field("nsid", exact.clone() | STORED);
    let title = sb.add_text_field("title", TEXT);
    let label_name = sb.add_text_field("label_name", STORED);
    let body = sb.add_text_field("body", TEXT);
    let topics = sb.add_text_field("topics", TEXT);
    let website = sb.add_text_field("website", TEXT);
    let author = sb.add_text_field("author", exact.clone());
    let created_at = sb.add_i64_field(CREATED_AT, FAST);
    let repo = sb.add_text_field("repo", exact.clone());
    let kind = sb.add_text_field("kind", exact.clone());
    let state = sb.add_text_field("state", exact.clone());
    let label = sb.add_text_field("label", exact.clone());
    let assignee = sb.add_text_field("assignee", exact);
    let is_fork = sb.add_bool_field(IS_FORK, FAST);
    let fields = Fields {
        uri,
        nsid,
        title,
        label_name,
        body,
        topics,
        website,
        author,
        created_at,
        repo,
        kind,
        state,
        label,
        assignee,
        is_fork,
    };
    (sb.build(), fields)
}

#[derive(Clone, Copy)]
struct Fields {
    uri: Field,
    nsid: Field,
    title: Field,
    label_name: Field,
    body: Field,
    topics: Field,
    website: Field,
    author: Field,
    created_at: Field,
    repo: Field,
    kind: Field,
    state: Field,
    label: Field,
    assignee: Field,
    is_fork: Field,
}

impl SearchIndex {
    pub fn new(heap_bytes: usize, clock: Arc<dyn Clock>) -> Result<Self, SearchError> {
        // tantivy's per-thread writer bounds are private. check them before lazy open
        if !(15_000_000..u32::MAX as usize - 1_000_000).contains(&heap_bytes) {
            return Err(TantivyError::InvalidArgument(format!(
                "invalid search writer heap budget: {heap_bytes} bytes"
            ))
            .into());
        }
        let (schema, fields) = schema();
        let index = Index::builder()
            .schema(schema)
            .settings(IndexSettings {
                docstore_compression: Compressor::Zstd(ZstdCompressor {
                    compression_level: Some(1),
                }),
                ..IndexSettings::default()
            })
            .create_in_ram()?;
        let engine = Engine::of(&index, fields)?;
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .doc_store_cache_num_blocks(DOCSTORE_CACHE_BLOCKS_PER_SEGMENT)
            .try_into()?;
        let (tx, rx) = mpsc::channel(WRITE_QUEUE_CAPACITY);
        let metadata_changed = Arc::new(Notify::new());
        let notify = metadata_changed.clone();
        let watch = index.directory().watch(WatchCallback::new(move || {
            notify.notify_one();
        }))?;
        let writer_reader = reader.clone();
        tokio::spawn(async move {
            let _watch = watch;
            writer_loop(
                index,
                heap_bytes,
                fields,
                writer_reader,
                rx,
                clock,
                metadata_changed,
            )
            .await;
        });
        let slots = std::thread::available_parallelism().map_or(1, |n| n.get()) * SEARCHES_PER_CORE;
        Ok(Self {
            inner: Arc::new(Inner { engine, reader, tx }),
            slots: Arc::new(Semaphore::new(slots)),
        })
    }

    pub async fn flush(&self) {
        let (done_tx, done_rx) = oneshot::channel();
        if self.inner.tx.send(WriteOp::Flush(done_tx)).await.is_err() {
            warn!("search writer channel closed before flush");
            return;
        }
        if done_rx.await.is_err() {
            warn!("search writer dropped before completing flush");
        }
    }

    pub async fn committed(&self) {
        let (done_tx, done_rx) = oneshot::channel();
        if self
            .inner
            .tx
            .send(WriteOp::Committed(done_tx))
            .await
            .is_err()
        {
            warn!("search writer channel closed before committed");
            return;
        }
        if done_rx.await.is_err() {
            warn!("search writer dropped before committing");
        }
    }

    pub async fn search(&self, request: SearchRequest) -> Result<SearchPage, SearchError> {
        if request.filters.never_match() {
            return Ok(SearchPage::empty(request.state_counts));
        }
        let slot = tokio::time::timeout(SLOT_WAIT, Arc::clone(&self.slots).acquire_owned())
            .await
            .map_err(|_| SearchError::Busy)?
            .expect("the search slots are never closed");
        let inner = Arc::clone(&self.inner);
        // the blocking task keeps running after the caller hangs up and holds the slot until it's done
        blocking(move || {
            let _slot = slot;
            inner.engine.search(&inner.reader.searcher(), &request)
        })
        .await
    }

    /// finds the label definition rkeys in a repo by lowercase name
    pub async fn label_keys(
        &self,
        repo: Did<DefaultStr>,
        names: Vec<String>,
    ) -> Result<HashMap<String, Vec<Rkey<DefaultStr>>>, SearchError> {
        let inner = Arc::clone(&self.inner);
        blocking(move || {
            let searcher = inner.reader.searcher();
            inner.engine.label_keys(&searcher, &repo, &names)
        })
        .await
    }
}

fn occur(negated: bool) -> Occur {
    if negated { Occur::MustNot } else { Occur::Must }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, SearchError> + Send + 'static,
) -> Result<T, SearchError> {
    match tokio::task::spawn_blocking(f).await {
        Ok(result) => result,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(e) => Err(SearchError::Cancelled(e.to_string())),
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SearchSpaceUsage {
    pub num_docs: u64,
    pub num_segments: u64,
    pub total_bytes: u64,
}

impl SearchIndex {
    pub fn space_usage(&self) -> SearchSpaceUsage {
        let searcher = self.inner.reader.searcher();
        let segments = searcher.segment_readers();
        let total_bytes = segments
            .iter()
            .map(|s| s.space_usage().map(|u| u.total().get_bytes()).unwrap_or(0))
            .sum();
        SearchSpaceUsage {
            num_docs: searcher.num_docs(),
            num_segments: segments.len() as u64,
            total_bytes,
        }
    }
}

pub type SearchReadFuture<'a> =
    Pin<Box<dyn Future<Output = Result<SearchPage, SearchError>> + Send + 'a>>;
pub type LabelKeysFuture<'a> = Pin<
    Box<
        dyn Future<Output = Result<HashMap<String, Vec<Rkey<DefaultStr>>>, SearchError>>
            + Send
            + 'a,
    >,
>;

pub type CommittedFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

pub trait SearchReader: Send + Sync + 'static {
    fn search<'a>(&'a self, request: SearchRequest) -> SearchReadFuture<'a>;

    /// no writer here, so the default returns at once
    fn committed<'a>(&'a self) -> CommittedFuture<'a> {
        Box::pin(async {})
    }

    fn label_keys<'a>(&'a self, repo: Did<DefaultStr>, names: Vec<String>) -> LabelKeysFuture<'a>;
}

impl SearchReader for SearchIndex {
    fn search<'a>(&'a self, request: SearchRequest) -> SearchReadFuture<'a> {
        Box::pin(SearchIndex::search(self, request))
    }

    fn committed<'a>(&'a self) -> CommittedFuture<'a> {
        Box::pin(SearchIndex::committed(self))
    }

    fn label_keys<'a>(&'a self, repo: Did<DefaultStr>, names: Vec<String>) -> LabelKeysFuture<'a> {
        Box::pin(SearchIndex::label_keys(self, repo, names))
    }
}

type Clauses = Vec<(Occur, Box<dyn Query>)>;

impl Engine {
    fn search(&self, searcher: &Searcher, req: &SearchRequest) -> Result<SearchPage, SearchError> {
        let limit = req.limit as usize;
        let offset = req.cursor.offset() as usize;
        if offset.saturating_add(limit) > MAX_WINDOW {
            return Err(SearchError::WindowTooLarge);
        }
        if matches!(req.cursor, SearchCursor::After(_)) && req.sort == Sort::Relevance {
            return Err(SearchError::CursorSortMismatch);
        }
        let Some((text, positive)) = self.text_clauses(&req.text) else {
            return Ok(SearchPage::empty(req.state_counts));
        };
        if !positive && req.filters.is_empty() {
            return Ok(SearchPage::empty(req.state_counts));
        }
        let state_counts = if req.state_counts {
            Some(self.state_counts(searcher, &text, &req.filters)?)
        } else {
            None
        };
        let base = self.query(&text, &req.filters, false);
        let (total, hits, next) = match req.sort {
            Sort::Relevance => self.by_score(searcher, &base, offset, limit)?,
            Sort::CreatedDesc => self.by_created(searcher, base, req, Order::Desc)?,
            Sort::CreatedAsc => self.by_created(searcher, base, req, Order::Asc)?,
        };
        Ok(SearchPage {
            hits,
            next,
            total,
            state_counts,
        })
    }

    fn by_score(
        &self,
        searcher: &Searcher,
        query: &dyn Query,
        offset: usize,
        limit: usize,
    ) -> Result<(u64, Vec<SearchHit>, Option<SearchCursor>), SearchError> {
        let collector = TopDocs::with_limit(limit + 1)
            .and_offset(offset)
            .tweak_score(|segment: &SegmentReader| {
                let is_fork = segment
                    .fast_fields()
                    .bool(IS_FORK)
                    .expect("is_fork is a bool fast field in the schema")
                    .first_or_default_col(false);
                move |doc: DocId, score: Score| {
                    if is_fork.get_val(doc) {
                        score * FORK_WEIGHT
                    } else {
                        score
                    }
                }
            });
        let (total, raw) = searcher.search(query, &(Count, collector))?;
        let has_more = raw.len() > limit;
        let hits = raw
            .into_iter()
            .take(limit)
            .map(|(score, addr)| self.hit(searcher, addr, score))
            .collect::<Result<Vec<_>, _>>()?;
        let next = next_cursor(offset, limit, has_more).map(SearchCursor::At);
        Ok((total as u64, hits, next))
    }

    /// sorts by created time and then by uri
    fn by_created(
        &self,
        searcher: &Searcher,
        base: BooleanQuery,
        req: &SearchRequest,
        order: Order,
    ) -> Result<(u64, Vec<SearchHit>, Option<SearchCursor>), SearchError> {
        let limit = req.limit as usize;
        let offset = req.cursor.offset() as usize;
        let collector = TopDocs::with_limit(limit + 1).and_offset(offset).order_by((
            (SortByStaticFastValue::<i64>::for_field(CREATED_AT), order),
            (SortByString::for_field(URI), Order::Asc),
        ));
        let (total, raw) = match &req.cursor {
            SearchCursor::After(key) => {
                let total = searcher.search(&base, &Count)?;
                let after = BooleanQuery::new(vec![
                    (Occur::Must, Box::new(base) as Box<dyn Query>),
                    (Occur::Must, self.after(key, order)),
                ]);
                (total, searcher.search(&after, &collector)?)
            }
            SearchCursor::Start | SearchCursor::At(_) => {
                searcher.search(&base, &(Count, collector))?
            }
        };
        let has_more = raw.len() > limit;
        let mut last = None;
        let mut hits = Vec::with_capacity(limit.min(raw.len()));
        for ((created_at, uri), addr) in raw.into_iter().take(limit) {
            hits.push(self.hit(searcher, addr, 0.0)?);
            last = Some((created_at, uri));
        }
        let next = match (has_more, last) {
            (false, _) | (true, None) => None,
            (true, Some((Some(created_at), Some(uri)))) => {
                let uri = AtUri::<DefaultStr>::new_owned(&uri)
                    .map_err(|e| SearchError::InvalidUri(format!("{e}: {uri}")))?;
                Some(SearchCursor::After(SearchKey { created_at, uri }))
            }
            (true, Some(_)) => next_cursor(offset, limit, true).map(SearchCursor::At),
        };
        Ok((total as u64, hits, next))
    }

    fn after(&self, key: &SearchKey, order: Order) -> Box<dyn Query> {
        let at = Term::from_field_i64(self.fields.created_at, key.created_at);
        let past = match order {
            Order::Desc => RangeQuery::new(Bound::Unbounded, Bound::Excluded(at.clone())),
            Order::Asc => RangeQuery::new(Bound::Excluded(at.clone()), Bound::Unbounded),
        };
        let tie = BooleanQuery::new(vec![
            (
                Occur::Must,
                Box::new(RangeQuery::new(
                    Bound::Included(at.clone()),
                    Bound::Included(at),
                )) as Box<dyn Query>,
            ),
            (
                Occur::Must,
                Box::new(RangeQuery::new(
                    Bound::Excluded(Term::from_field_text(self.fields.uri, &key.uri)),
                    Bound::Unbounded,
                )),
            ),
        ]);
        Box::new(BooleanQuery::new(vec![
            (Occur::Should, Box::new(past) as Box<dyn Query>),
            (Occur::Should, Box::new(tie)),
        ]))
    }

    fn state_counts(
        &self,
        searcher: &Searcher,
        text: &Clauses,
        filters: &SearchFilters,
    ) -> Result<StateCounts, SearchError> {
        let base = self.query(text, filters, true);
        let mut counts = StateCounts::default();
        for state in TicketState::ALL {
            let query = BooleanQuery::new(vec![
                (Occur::Must, Box::new(base.clone()) as Box<dyn Query>),
                (
                    Occur::Must,
                    self.any_of(self.fields.state, [state.as_str()]),
                ),
            ]);
            *counts.slot(state) = searcher.search(&query, &Count)? as u64;
        }
        Ok(counts)
    }

    fn hit(
        &self,
        searcher: &Searcher,
        addr: DocAddress,
        score: f32,
    ) -> Result<SearchHit, SearchError> {
        let doc: TantivyDocument = searcher.doc(addr)?;
        let uri_str = stored_text(&doc, self.fields.uri, "uri")?;
        let nsid_str = stored_text(&doc, self.fields.nsid, "nsid")?;
        let uri = AtUri::<DefaultStr>::new_owned(uri_str)
            .map_err(|e| SearchError::InvalidUri(format!("{e}: {uri_str}")))?;
        let nsid = Nsid::<DefaultStr>::new_owned(nsid_str)
            .map_err(|e| SearchError::InvalidNsid(format!("{e}: {nsid_str}")))?;
        Ok(SearchHit { uri, nsid, score })
    }

    /// returns the text clauses and whether one is positive, or none when a word is required and excluded
    fn text_clauses(&self, terms: &[TextTerm]) -> Option<(Clauses, bool)> {
        let mut tokenized = Vec::with_capacity(terms.len());
        for t in terms {
            let words = self.tokenize(&t.text);
            if !words.is_empty() {
                tokenized.push((t.negated, t.prefix, words));
            }
        }
        let prefix_from = tokenized.len().saturating_sub(MAX_PREFIX_TERMS);
        let mut kept: Vec<(bool, bool, Vec<String>)> = Vec::with_capacity(tokenized.len());
        for (i, (negated, prefix, words)) in tokenized.into_iter().enumerate() {
            let allow_prefix = i >= prefix_from
                && prefix
                && !negated
                && words
                    .last()
                    .is_some_and(|w| w.chars().count() >= MIN_PREFIX_CHARS);
            // a repeated word counts once, and as a prefix only when every copy of it is one
            match kept
                .iter_mut()
                .find(|(n, _, w)| *n == negated && *w == words)
            {
                Some(seen) => seen.1 &= allow_prefix,
                None => kept.push((negated, allow_prefix, words)),
            }
        }
        let excluded = |words: &Vec<String>| kept.iter().any(|(n, _, w)| *n && w == words);
        if kept.iter().any(|(n, p, w)| !n && !p && excluded(w)) {
            return None;
        }
        let positive = kept.iter().any(|(n, _, _)| !n);
        let clauses = kept
            .into_iter()
            .map(|(negated, prefix, words)| (occur(negated), self.words_query(&words, prefix)))
            .collect();
        Some((clauses, positive))
    }

    fn tokenize(&self, text: &str) -> Vec<String> {
        let mut analyzer = self.analyzer.clone();
        let mut stream = analyzer.token_stream(text);
        let mut words = Vec::new();
        while stream.advance() {
            words.push(stream.token().text.clone());
        }
        words
    }

    fn words_query(&self, words: &[String], prefix: bool) -> Box<dyn Query> {
        let in_field = |field: Field| -> Box<dyn Query> {
            match words {
                [word] => Box::new(TermQuery::new(
                    Term::from_field_text(field, word),
                    IndexRecordOption::WithFreqs,
                )),
                many => Box::new(PhraseQuery::new(
                    many.iter()
                        .map(|w| Term::from_field_text(field, w))
                        .collect(),
                )),
            }
        };
        let mut clauses: Clauses = Vec::new();
        for (field, boost) in [
            (self.fields.title, TITLE_BOOST),
            (self.fields.topics, TOPIC_BOOST),
            (self.fields.body, 1.0),
            (self.fields.website, 1.0),
        ] {
            clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(in_field(field), boost)),
            ));
            if prefix {
                let starts_with = PhrasePrefixQuery::new(
                    words
                        .iter()
                        .map(|w| Term::from_field_text(field, w))
                        .collect(),
                );
                clauses.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(
                        Box::new(starts_with),
                        boost * PREFIX_WEIGHT,
                    )),
                ));
            }
        }
        Box::new(BooleanQuery::new(clauses))
    }

    /// applies all filters to the text clauses and can skip state facets
    fn query(&self, text: &Clauses, filters: &SearchFilters, skip_state: bool) -> BooleanQuery {
        let mut clauses: Clauses = vec![(Occur::Must, Box::new(AllQuery))];
        clauses.extend(text.iter().map(|(occur, q)| (*occur, q.box_clone())));
        for (field, value) in [
            (self.fields.nsid, filters.nsid.as_ref().map(|v| v.as_ref())),
            (
                self.fields.author,
                filters.author.as_ref().map(|v| v.as_ref()),
            ),
            (self.fields.repo, filters.repo.as_ref().map(|v| v.as_ref())),
        ] {
            if let Some(value) = value {
                clauses.push((Occur::Must, self.any_of(field, [value])));
            }
        }
        if filters.since.is_some() || filters.until.is_some() {
            clauses.push((
                Occur::Must,
                self.created_range(filters.since, filters.until),
            ));
        }
        for facet in &filters.facets {
            if skip_state && matches!(facet.kind, FacetKind::State(_)) {
                continue;
            }
            clauses.push((occur(facet.negated), self.facet_query(&facet.kind)));
        }
        BooleanQuery::new(clauses)
    }

    fn facet_query(&self, kind: &FacetKind) -> Box<dyn Query> {
        let f = self.fields;
        match kind {
            FacetKind::State(states) => self.any_of(f.state, states.iter().map(|s| s.as_str())),
            FacetKind::Kind(kinds) => self.any_of(f.kind, kinds.iter().map(|k| k.as_str())),
            FacetKind::Label(keys) => self.any_of(f.label, keys.iter().map(Rkey::as_str)),
            FacetKind::Author(dids) => self.any_of(f.author, dids.iter().map(|d| d.as_str())),
            FacetKind::Assignee(dids) => self.any_of(f.assignee, dids.iter().map(|d| d.as_str())),
            FacetKind::Repo(dids) => self.any_of(f.repo, dids.iter().map(|d| d.as_str())),
        }
    }

    fn any_of<'v>(
        &self,
        field: Field,
        values: impl IntoIterator<Item = &'v str>,
    ) -> Box<dyn Query> {
        let mut terms: Vec<Term> = values
            .into_iter()
            .map(|v| Term::from_field_text(field, v))
            .collect();
        terms.sort_unstable();
        terms.dedup();
        let filter: Box<dyn Query> = match terms.len() {
            0 => return Box::new(EmptyQuery),
            1 => Box::new(TermQuery::new(
                terms.pop().unwrap(),
                IndexRecordOption::Basic,
            )),
            2..=TERM_SET_THRESHOLD => Box::new(BooleanQuery::new(
                terms
                    .into_iter()
                    .map(|t| {
                        (
                            Occur::Should,
                            Box::new(TermQuery::new(t, IndexRecordOption::Basic)) as Box<dyn Query>,
                        )
                    })
                    .collect(),
            )),
            _ => Box::new(TermSetQuery::new(terms)),
        };
        Box::new(ConstScoreQuery::new(filter, 0.0))
    }

    /// since is inclusive and until is exclusive
    fn created_range(&self, since: Option<i64>, until: Option<i64>) -> Box<dyn Query> {
        let lower = since.map_or(Bound::Unbounded, |s| {
            Bound::Included(Term::from_field_i64(self.fields.created_at, s))
        });
        let upper = until.map_or(Bound::Unbounded, |u| {
            Bound::Excluded(Term::from_field_i64(self.fields.created_at, u))
        });
        Box::new(RangeQuery::new(lower, upper))
    }

    fn label_keys(
        &self,
        searcher: &Searcher,
        repo: &Did<DefaultStr>,
        names: &[String],
    ) -> Result<HashMap<String, Vec<Rkey<DefaultStr>>>, SearchError> {
        let wanted: HashSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
        let mut out: HashMap<String, Vec<Rkey<DefaultStr>>> = HashMap::new();
        if wanted.is_empty() {
            return Ok(out);
        }
        let query = BooleanQuery::new(vec![
            (
                Occur::Must,
                self.any_of(self.fields.nsid, [LABEL_DEFINITION_NSID]),
            ),
            (Occur::Must, self.any_of(self.fields.repo, [repo.as_str()])),
        ]);
        let collector = TopDocs::with_limit(MAX_LABEL_DEFINITIONS).order_by_score();
        for (_, addr) in searcher.search(&query, &collector)? {
            let doc: TantivyDocument = searcher.doc(addr)?;
            let name = stored_text(&doc, self.fields.label_name, "label_name")?.to_lowercase();
            if !wanted.contains(&name) {
                continue;
            }
            let uri = stored_text(&doc, self.fields.uri, "uri")?;
            let parsed = AtUri::<DefaultStr>::new_owned(uri)
                .map_err(|e| SearchError::InvalidUri(format!("{e}: {uri}")))?;
            if let Some(rkey) = parsed.rkey() {
                out.entry(name)
                    .or_default()
                    .push(rkey.convert::<DefaultStr>());
            }
        }
        Ok(out)
    }
}

fn next_cursor(offset: usize, limit: usize, has_more: bool) -> Option<SearchOffset> {
    has_more
        .then(|| u32::try_from(offset.saturating_add(limit)).ok())
        .flatten()
        .map(SearchOffset::new)
}

enum WriterPhase {
    Idle,
    Batch(usize),
    Bulk,
}

struct Deadline {
    phase: WriterPhase,
    at: Instant,
    timer: SleepFuture,
}

impl WriterPhase {
    fn until(self, at: Instant, clock: &dyn Clock) -> Deadline {
        Deadline {
            phase: self,
            at,
            timer: clock.sleep_until(at),
        }
    }
}

struct OpenWriter {
    writer: IndexWriter,
    deadline: Deadline,
}

impl OpenWriter {
    fn get_or_open<'a>(
        slot: &'a mut Option<Self>,
        index: &Index,
        heap_bytes: usize,
        clock: &dyn Clock,
    ) -> Option<&'a mut Self> {
        Some(match slot {
            Some(active) => active,
            None => {
                let writer = index
                    .writer_with_num_threads(1, heap_bytes)
                    .inspect_err(|error| {
                        warn!(
                            ?error,
                            "dropping write because search writer could not open"
                        )
                    })
                    .ok()?;
                let deadline =
                    WriterPhase::Batch(0).until(clock.now_instant() + BATCH_INTERVAL, clock);
                slot.insert(Self { writer, deadline })
            }
        })
    }

    fn apply(&mut self, edit: Edit, fields: Fields, clock: &dyn Clock) {
        if matches!(self.deadline.phase, WriterPhase::Idle) {
            self.deadline =
                WriterPhase::Batch(0).until(clock.now_instant() + BATCH_INTERVAL, clock);
        }
        match edit {
            Edit::Upsert(doc) => apply_upsert(&mut self.writer, fields, *doc),
            Edit::Remove(uri) => apply_remove(&mut self.writer, fields, &uri),
        }
        if let WriterPhase::Batch(n) = &mut self.deadline.phase {
            *n += 1;
        }
    }

    fn finish(mut self, index: Index, reader: IndexReader, close: bool) -> Option<IndexWriter> {
        if !matches!(self.deadline.phase, WriterPhase::Idle)
            && commit_and_reload(&mut self.writer, &reader)
            && !close
        {
            return Some(self.writer);
        }
        if let Err(error) = self.writer.wait_merging_threads() {
            warn!(?error, "search writer shutdown failed");
        }
        reload_after_merge(&index, &reader);
        None
    }
}

async fn writer_loop(
    index: Index,
    heap_bytes: usize,
    fields: Fields,
    reader: IndexReader,
    mut rx: mpsc::Receiver<WriteOp>,
    clock: Arc<dyn Clock>,
    metadata_changed: Arc<Notify>,
) {
    let clock = clock.as_ref();
    let mut open: Option<OpenWriter> = None;
    let mut waiting = Vec::new();
    loop {
        let mut stopping = false;
        let close = tokio::select! {
            biased;
            _ = metadata_changed.notified() => {
                let (index, reader) = (index.clone(), reader.clone());
                let reload = move || reload_after_merge(&index, &reader);
                if let Err(error) = tokio::task::spawn_blocking(reload).await {
                    warn!(?error, "search reader reload task failed");
                }
                continue;
            }
            msg = rx.recv() => match msg {
                Some(WriteOp::Edit(edit)) => {
                    let Some(active) = OpenWriter::get_or_open(&mut open, &index, heap_bytes, clock) else {
                        continue;
                    };
                    active.apply(edit, fields, clock);
                    if clock.now_instant() < active.deadline.at {
                        continue;
                    }
                    false
                }
                Some(WriteOp::Committed(done)) => {
                    let Some(active) = &open else {
                        let _ = done.send(());
                        continue;
                    };
                    if matches!(active.deadline.phase, WriterPhase::Idle) {
                        let _ = done.send(());
                    } else {
                        waiting.push(done);
                    }
                    if !matches!(active.deadline.phase, WriterPhase::Bulk)
                        && clock.now_instant() < active.deadline.at
                    {
                        continue;
                    }
                    false
                }
                Some(WriteOp::Flush(done)) => {
                    waiting.push(done);
                    true
                }
                None => {
                    stopping = true;
                    true
                }
            },
            _ = async {
                match &mut open {
                    Some(w) => w.deadline.timer.as_mut().await,
                    None => std::future::pending().await,
                }
            } => false,
        };
        if let Some(mut active) = open.take() {
            if !close
                && waiting.is_empty()
                && matches!(active.deadline.phase, WriterPhase::Batch(n) if n >= BULK_BATCH_MIN_OPS)
            {
                let at = active.deadline.at + (BULK_BATCH_INTERVAL - BATCH_INTERVAL);
                active.deadline = WriterPhase::Bulk.until(at, clock);
                open = Some(active);
                continue;
            }
            let (index, reader) = (index.clone(), reader.clone());
            match tokio::task::spawn_blocking(move || active.finish(index, reader, close)).await {
                Ok(Some(writer)) => {
                    let deadline =
                        WriterPhase::Idle.until(clock.now_instant() + WRITER_IDLE_RELEASE, clock);
                    open = Some(OpenWriter { writer, deadline });
                }
                Ok(None) => {}
                Err(error) => warn!(?error, "search writer task failed"),
            }
        }
        for done in waiting.drain(..) {
            let _ = done.send(());
        }
        if stopping {
            break;
        }
    }
}

fn reload_after_merge(index: &Index, reader: &IndexReader) {
    let result = (|| {
        // commit fires this same notification after reloading synchronously
        let searcher = reader.searcher();
        let current = index.searchable_segment_metas()?;
        let current = current.iter().map(|m| (m.id(), m.delete_opstamp()));
        let loaded = searcher
            .segment_readers()
            .iter()
            .map(|s| (s.segment_id(), s.delete_opstamp()));
        if loaded.ne(current) {
            reader.reload()?;
        }
        Ok::<_, TantivyError>(())
    })();
    if let Err(error) = result {
        warn!(?error, "search reader reload after merge failed");
    }
}

fn apply_upsert(writer: &mut IndexWriter, fields: Fields, doc: SearchDoc) {
    let uri_term = Term::from_field_text(fields.uri, doc.uri.as_ref());
    writer.delete_term(uri_term);
    if let Err(e) = writer.add_document(document(fields, &doc)) {
        warn!(?e, "search add_document failed");
    }
}

fn document(fields: Fields, doc: &SearchDoc) -> TantivyDocument {
    let mut td = TantivyDocument::default();
    td.add_text(fields.uri, doc.uri.as_ref());
    td.add_text(fields.nsid, doc.nsid.as_ref());
    td.add_text(fields.title, &doc.title);
    if doc.nsid.as_str() == LABEL_DEFINITION_NSID {
        td.add_text(fields.label_name, &doc.title);
    }
    td.add_text(fields.body, &doc.body);
    if let Some(author) = &doc.author {
        td.add_text(fields.author, author.as_ref());
    }
    if let Some(ts) = doc.created_at {
        td.add_i64(fields.created_at, ts);
    }
    if let Some(repo) = &doc.repo {
        td.add_text(fields.repo, repo.as_ref());
    }
    if let Some(repo_text) = &doc.repo_text {
        for topic in &repo_text.topics {
            td.add_text(fields.topics, topic);
        }
        if let Some(website) = &repo_text.website {
            td.add_text(fields.website, website);
        }
        td.add_bool(fields.is_fork, repo_text.is_fork);
    }
    if let Some(ticket) = &doc.ticket {
        td.add_text(fields.kind, ticket.kind);
        td.add_text(fields.state, &ticket.state);
        for label in &ticket.labels {
            td.add_text(fields.label, label);
        }
        for assignee in &ticket.assignees {
            td.add_text(fields.assignee, assignee.as_ref());
        }
    }
    td
}

fn apply_remove(writer: &mut IndexWriter, fields: Fields, uri: &AtUri<DefaultStr>) {
    let term = Term::from_field_text(fields.uri, uri.as_ref());
    writer.delete_term(term);
}

fn commit_and_reload(writer: &mut IndexWriter, reader: &IndexReader) -> bool {
    match writer.commit() {
        Ok(_) => {
            if let Err(e) = reader.reload() {
                warn!(?e, "search reader reload failed");
                return false;
            }
            true
        }
        Err(e) => {
            warn!(?e, "search index commit failed");
            false
        }
    }
}

fn stored_text<'a>(
    doc: &'a TantivyDocument,
    field: Field,
    name: &'static str,
) -> Result<&'a str, SearchError> {
    doc.get_first(field)
        .and_then(|value| value.as_str())
        .ok_or(SearchError::MissingField(name))
}

impl SearchSink for SearchIndex {
    async fn upsert(&self, doc: SearchDoc) {
        if self
            .inner
            .tx
            .send(WriteOp::Edit(Edit::Upsert(Box::new(doc))))
            .await
            .is_err()
        {
            warn!("dropping upsert because search writer channel closed");
        }
    }

    async fn remove(&self, uri: &AtUri<DefaultStr>) {
        if self
            .inner
            .tx
            .send(WriteOp::Edit(Edit::Remove(uri.clone())))
            .await
            .is_err()
        {
            warn!("dropping remove because search writer channel closed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bobbin_runtime::SystemClock;
    use bobbin_testkit::{at, did, nsid, rkey};
    use bobbin_types::search::{RepoText, SearchDoc, TicketFacets, ticket_facet_kind};
    use jacquard_common::types::nsid::Nsid as NsidType;

    const TICKET: &str = "org.tangled.track.ticket";
    const MANIFEST: &str = "org.tangled.repo.manifest";
    const REPO: &str = "did:plc:reef";

    fn doc(
        uri: AtUri<DefaultStr>,
        nsid: NsidType<DefaultStr>,
        title: &str,
        body: &str,
    ) -> SearchDoc {
        SearchDoc {
            uri,
            nsid,
            title: title.to_owned(),
            body: body.to_owned(),
            author: None,
            created_at: None,
            repo: None,
            ticket: None,
            repo_text: None,
        }
    }

    struct T<'a> {
        rkey: &'a str,
        title: &'a str,
        created_at: i64,
        state: &'a str,
        pull: bool,
        labels: &'a [&'a str],
        author: Option<&'a str>,
        assignees: &'a [&'a str],
    }

    impl Default for T<'_> {
        fn default() -> Self {
            Self {
                rkey: "t",
                title: "untitled",
                created_at: 1_000,
                state: "open",
                pull: false,
                labels: &[],
                author: None,
                assignees: &[],
            }
        }
    }

    fn ticket(t: T<'_>) -> SearchDoc {
        SearchDoc {
            author: Some(did(t.author.unwrap_or(REPO))),
            created_at: Some(t.created_at),
            repo: Some(did(REPO)),
            ticket: Some(TicketFacets {
                kind: ticket_facet_kind(t.pull),
                state: t.state.to_owned(),
                labels: t
                    .labels
                    .iter()
                    .map(|l| Rkey::new_owned(*l).unwrap())
                    .collect(),
                assignees: t.assignees.iter().map(|a| did(a)).collect(),
            }),
            ..doc(
                at(&format!("at://{REPO}/{TICKET}/{}", t.rkey)),
                nsid(TICKET),
                t.title,
                "",
            )
        }
    }

    fn repo(
        did_str: &str,
        name: &str,
        description: &str,
        topics: &[&str],
        website: &str,
    ) -> SearchDoc {
        SearchDoc {
            repo: Some(did(did_str)),
            repo_text: Some(RepoText {
                topics: topics.iter().map(|t| (*t).to_owned()).collect(),
                website: (!website.is_empty()).then(|| website.to_owned()),
                is_fork: false,
            }),
            ..doc(
                at(&format!("at://{did_str}/{MANIFEST}/self")),
                nsid(MANIFEST),
                name,
                description,
            )
        }
    }

    fn repos(page: &SearchPage) -> Vec<String> {
        page.hits
            .iter()
            .map(|h| h.uri.as_ref().split('/').nth(2).unwrap().to_owned())
            .collect()
    }

    fn build() -> SearchIndex {
        SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, Arc::new(SystemClock::new())).unwrap()
    }

    #[test]
    fn a_repo_index_of_nothing_answers_a_query() {
        let index = RepoIndex::build([]).unwrap();
        let page = index.search(&SearchRequest::words("kelp", 10)).unwrap();
        assert_eq!((page.total, page.hits.len()), (0, 0));
        let deep = SearchRequest {
            cursor: SearchCursor::At(SearchOffset::new(MAX_WINDOW as u32)),
            ..SearchRequest::words("kelp", 10)
        };
        assert!(matches!(
            index.search(&deep),
            Err(SearchError::WindowTooLarge)
        ));
    }

    #[test]
    fn a_repo_index_answers_like_the_shared_one() {
        let bug = format!("at://{REPO}/{LABEL_DEFINITION_NSID}/3lbug");
        let label = SearchDoc {
            repo: Some(did(REPO)),
            ..doc(at(&bug), nsid(LABEL_DEFINITION_NSID), "Bug", "")
        };
        let index = RepoIndex::build([
            ticket(T {
                rkey: "a",
                title: "kelp forest",
                labels: &["3lbug"],
                ..T::default()
            }),
            ticket(T {
                rkey: "b",
                title: "kelp bed",
                state: "closed",
                ..T::default()
            }),
            ticket(T {
                rkey: "c",
                title: "tide pools",
                ..T::default()
            }),
            label,
        ])
        .unwrap();
        let mut request = SearchRequest::words("kelp", 10);
        request.filters.repo = Some(did(REPO));
        request.filters.facets = vec![Facet::is(FacetKind::State(vec![TicketState::Open]))];
        request.state_counts = true;
        let page = index.search(&request).unwrap();
        let found: Vec<_> = page.hits.iter().map(|hit| hit.uri.as_ref()).collect();
        assert_eq!(found, [format!("at://{REPO}/{TICKET}/a")]);
        assert_eq!(
            page.state_counts,
            Some(StateCounts {
                open: 1,
                closed: 1,
                completed: 0
            })
        );
        assert_eq!(
            index.label_keys(&did(REPO), &["bug".to_owned()]).unwrap(),
            HashMap::from([("bug".to_owned(), vec![rkey("3lbug")])])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_search_is_turned_away_while_every_slot_stays_busy() {
        let idx = build();
        let all = u32::try_from(idx.slots.available_permits()).unwrap();
        let held = Arc::clone(&idx.slots)
            .acquire_many_owned(all)
            .await
            .unwrap();
        assert!(matches!(
            idx.search(SearchRequest::words("kelp", 10)).await,
            Err(SearchError::Busy)
        ));
        drop(held);
        assert!(idx.search(SearchRequest::words("kelp", 10)).await.is_ok());
    }

    fn dated(docs: &[(&str, i64)]) -> Vec<SearchDoc> {
        docs.iter()
            .map(|&(rkey, created_at)| {
                ticket(T {
                    rkey,
                    created_at,
                    ..T::default()
                })
            })
            .collect()
    }

    async fn seeded(docs: Vec<SearchDoc>) -> SearchIndex {
        let idx = build();
        for d in docs {
            idx.upsert(d).await;
        }
        idx.flush().await;
        idx
    }

    fn rkeys(page: &SearchPage) -> Vec<String> {
        page.hits
            .iter()
            .map(|h| h.uri.as_ref().rsplit('/').next().unwrap().to_owned())
            .collect()
    }

    fn tickets(facets: Vec<Facet>, limit: u32) -> SearchRequest {
        SearchRequest {
            filters: SearchFilters {
                nsid: Some(nsid(TICKET)),
                repo: Some(did(REPO)),
                facets,
                ..SearchFilters::default()
            },
            sort: Sort::CreatedDesc,
            ..SearchRequest::new(limit)
        }
    }

    #[tokio::test]
    async fn committed_waits_for_the_batch_that_holds_the_doc() {
        let idx = build();
        idx.upsert(doc(
            at("at://did:plc:nel/sh.tangled.repo.issue/r1"),
            nsid("sh.tangled.repo.issue"),
            "barnacle pagination",
            "scroll resets",
        ))
        .await;

        idx.committed().await;

        let page = idx
            .search(SearchRequest::words("barnacle", 10))
            .await
            .unwrap();
        assert_eq!(
            page.hits.len(),
            1,
            "the doc wasn't searchable once committed answered"
        );
    }

    #[tokio::test]
    async fn committed_answers_at_once_with_nothing_to_commit() {
        let idx = build();
        tokio::time::timeout(Duration::from_millis(100), idx.committed())
            .await
            .expect("there was nothing queued, so there was nothing to wait for");
    }

    #[tokio::test]
    async fn upsert_then_query_returns_matching_doc() {
        let idx = seeded(vec![
            doc(
                at("at://did:plc:nel/sh.tangled.repo.issue/r1"),
                nsid("sh.tangled.repo.issue"),
                "barnacle pagination",
                "scroll resets",
            ),
            doc(
                at("at://did:plc:teq/sh.tangled.repo.issue/r2"),
                nsid("sh.tangled.repo.issue"),
                "kelp grew sideways",
                "kelp",
            ),
        ])
        .await;
        let page = idx
            .search(SearchRequest::words("barnacle", 10))
            .await
            .unwrap();
        assert_eq!(page.hits.len(), 1);
        assert_eq!(
            page.hits[0].uri.as_ref(),
            "at://did:plc:nel/sh.tangled.repo.issue/r1"
        );
        assert_eq!(page.total, 1);
        assert!(page.next.is_none());
    }

    #[tokio::test]
    async fn repo_names_outrank_topics_and_topics_outrank_the_rest() {
        let idx = seeded(vec![
            repo("did:plc:described", "tide", "a kelp forest", &[], ""),
            repo("did:plc:linked", "wave", "", &[], "https://kelp.example"),
            repo("did:plc:topical", "reef", "", &["kelp"], ""),
            repo("did:plc:named", "kelp", "", &[], ""),
            repo("did:plc:other", "sand", "nothing here", &["dune"], ""),
        ])
        .await;
        let found = repos(&idx.search(SearchRequest::words("kelp", 10)).await.unwrap());
        assert_eq!(found[..2], ["did:plc:named", "did:plc:topical"]);
        let mut rest = found[2..].to_vec();
        rest.sort();
        assert_eq!(rest, ["did:plc:described", "did:plc:linked"]);
    }

    #[tokio::test]
    async fn forks_rank_below_the_repos_they_share_text_with() {
        let fork = |did_str: &str| {
            let mut doc = repo(did_str, "tranquil-pds", "a pds", &[], "");
            doc.repo_text.as_mut().unwrap().is_fork = true;
            doc
        };
        let idx = seeded(vec![
            fork("did:plc:fork1"),
            fork("did:plc:fork2"),
            repo("did:plc:upstream", "tranquil-pds", "a pds", &[], ""),
            fork("did:plc:fork3"),
        ])
        .await;
        let found = repos(
            &idx.search(SearchRequest::words("tranquil-pds", 10))
                .await
                .unwrap(),
        );
        assert_eq!(found.len(), 4);
        assert_eq!(found[0], "did:plc:upstream");
    }

    #[tokio::test]
    async fn prefixes_match_word_starts_below_whole_words() {
        let idx = seeded(vec![
            repo("did:plc:whole", "kern", "", &[], ""),
            repo("did:plc:start", "c-kernel", "", &[], ""),
            repo("did:plc:inside", "unkernel", "", &[], ""),
            repo("did:plc:phrase", "tide", "a toy kernel in c", &[], ""),
        ])
        .await;
        let typed = |text: &str, prefix: bool| SearchRequest {
            text: vec![TextTerm {
                text: text.into(),
                negated: false,
                prefix,
            }],
            ..SearchRequest::new(10)
        };
        let found = repos(&idx.search(typed("kern", true)).await.unwrap());
        assert_eq!(found[0], "did:plc:whole");
        let mut rest = found[1..].to_vec();
        rest.sort();
        assert_eq!(rest, ["did:plc:phrase", "did:plc:start"]);
        assert_eq!(
            repos(&idx.search(typed("kern", false)).await.unwrap()),
            ["did:plc:whole"]
        );
        assert_eq!(
            repos(&idx.search(typed("toy ker", true)).await.unwrap()),
            ["did:plc:phrase"]
        );
        assert!(
            repos(&idx.search(typed("k", true)).await.unwrap()).is_empty(),
            "a single letter is not a prefix"
        );

        let multi = |words: &[&str]| SearchRequest {
            text: words
                .iter()
                .map(|w| TextTerm {
                    text: (*w).into(),
                    negated: false,
                    prefix: true,
                })
                .collect(),
            ..SearchRequest::new(10)
        };
        assert_eq!(
            repos(&idx.search(multi(&["toy", "ker"])).await.unwrap()),
            ["did:plc:phrase"]
        );
        assert_eq!(
            repos(&idx.search(multi(&["to", "ker", "in"])).await.unwrap()),
            ["did:plc:phrase"]
        );
        assert!(
            repos(
                &idx.search(multi(&["to", "kernel", "in", "c"]))
                    .await
                    .unwrap()
            )
            .is_empty(),
            "words before the prefix tail must not prefix-expand"
        );
    }

    #[tokio::test]
    async fn repo_facets_keep_or_drop_the_listed_repos() {
        let idx = seeded(vec![
            repo("did:plc:a", "kelp", "", &[], ""),
            repo("did:plc:b", "kelp", "", &[], ""),
            repo("did:plc:c", "kelp", "", &[], ""),
        ])
        .await;
        let run = |facet: Facet| {
            let mut request = SearchRequest::words("kelp", 10);
            request.filters.facets.push(facet);
            let idx = &idx;
            async move {
                let mut found = repos(&idx.search(request).await.unwrap());
                found.sort();
                found
            }
        };
        let listed = || vec![did("did:plc:a"), did("did:plc:c")];
        assert_eq!(
            run(Facet::is(FacetKind::Repo(listed()))).await,
            ["did:plc:a", "did:plc:c"]
        );
        assert_eq!(
            run(Facet::not(FacetKind::Repo(listed()))).await,
            ["did:plc:b"]
        );
        assert!(run(Facet::is(FacetKind::Repo(Vec::new()))).await.is_empty());
    }

    #[tokio::test]
    async fn duplicate_and_contradictory_words_collapse() {
        let idx = seeded(vec![
            repo("did:plc:whole", "kelp", "lang c reef", &[], ""),
            repo("did:plc:pref", "kelpie", "lang c reef", &[], ""),
        ])
        .await;

        let single = idx
            .search(SearchRequest {
                text: vec![
                    TextTerm {
                        text: "reef".into(),
                        negated: false,
                        prefix: true,
                    },
                    TextTerm {
                        text: "kelp".into(),
                        negated: false,
                        prefix: true,
                    },
                ],
                ..SearchRequest::new(10)
            })
            .await
            .unwrap();
        let doubled = idx
            .search(SearchRequest {
                text: vec![
                    TextTerm {
                        text: "reef".into(),
                        negated: false,
                        prefix: true,
                    },
                    TextTerm {
                        text: "kelp".into(),
                        negated: false,
                        prefix: true,
                    },
                    TextTerm {
                        text: "kelp".into(),
                        negated: false,
                        prefix: true,
                    },
                ],
                ..SearchRequest::new(10)
            })
            .await
            .unwrap();
        assert_eq!(repos(&single), ["did:plc:whole", "did:plc:pref"]);
        assert_eq!(repos(&doubled), ["did:plc:whole", "did:plc:pref"]);
        for (a, b) in single.hits.iter().zip(&doubled.hits) {
            assert!(
                (a.score - b.score).abs() < 1e-6,
                "duplicate word changed score: {} vs {}",
                a.score,
                b.score
            );
        }

        let exact_then_prefix = SearchRequest {
            text: ["kelp", "lang", "c", "reef", "kelp"]
                .into_iter()
                .map(|w| TextTerm {
                    text: w.into(),
                    negated: false,
                    prefix: true,
                })
                .collect(),
            ..SearchRequest::new(10)
        };
        assert_eq!(
            repos(&idx.search(exact_then_prefix).await.unwrap()),
            ["did:plc:whole"]
        );

        let exact_contradiction = SearchRequest {
            text: vec![
                TextTerm {
                    text: "kelp".into(),
                    negated: false,
                    prefix: false,
                },
                TextTerm {
                    text: "kelp".into(),
                    negated: true,
                    prefix: true,
                },
            ],
            ..SearchRequest::new(10)
        };
        assert!(
            idx.search(exact_contradiction)
                .await
                .unwrap()
                .hits
                .is_empty()
        );

        let earlier_contradiction = SearchRequest {
            text: ["kelp", "lang", "reef", "c"]
                .into_iter()
                .map(|w| TextTerm {
                    text: w.into(),
                    negated: false,
                    prefix: true,
                })
                .chain([TextTerm {
                    text: "kelp".into(),
                    negated: true,
                    prefix: true,
                }])
                .collect(),
            ..SearchRequest::new(10)
        };
        assert!(
            idx.search(earlier_contradiction)
                .await
                .unwrap()
                .hits
                .is_empty()
        );

        let prefix_minus_exact = SearchRequest {
            text: vec![
                TextTerm {
                    text: "kelp".into(),
                    negated: true,
                    prefix: true,
                },
                TextTerm {
                    text: "kelp".into(),
                    negated: false,
                    prefix: true,
                },
            ],
            ..SearchRequest::new(10)
        };
        assert_eq!(
            repos(&idx.search(prefix_minus_exact).await.unwrap()),
            ["did:plc:pref"]
        );
    }

    #[tokio::test]
    async fn words_are_and_ed_and_negation_excludes() {
        let idx = seeded(vec![
            ticket(T {
                rkey: "a",
                title: "kelp forest crash",
                ..T::default()
            }),
            ticket(T {
                rkey: "b",
                title: "kelp forest",
                ..T::default()
            }),
            ticket(T {
                rkey: "c",
                title: "forest fire crash",
                ..T::default()
            }),
        ])
        .await;
        let both = idx
            .search(SearchRequest::words("kelp crash", 10))
            .await
            .unwrap();
        assert_eq!(rkeys(&both), vec!["a"]);

        let mut req = SearchRequest::words("forest", 10);
        req.text.push(TextTerm {
            text: "crash".into(),
            negated: true,
            prefix: false,
        });
        assert_eq!(rkeys(&idx.search(req).await.unwrap()), vec!["b"]);
    }

    #[tokio::test]
    async fn multi_token_terms_match_as_phrases() {
        let idx = seeded(vec![
            ticket(T {
                rkey: "a",
                title: "sea urchin bloom",
                ..T::default()
            }),
            ticket(T {
                rkey: "b",
                title: "urchin by the sea",
                ..T::default()
            }),
        ])
        .await;
        let page = idx
            .search(SearchRequest {
                text: vec![TextTerm {
                    text: "sea urchin".into(),
                    negated: false,
                    prefix: false,
                }],
                ..SearchRequest::new(10)
            })
            .await
            .unwrap();
        assert_eq!(rkeys(&page), vec!["a"]);
    }

    #[tokio::test]
    async fn query_filters_by_nsid() {
        let idx = seeded(vec![
            doc(
                at("at://did:plc:nel/sh.tangled.repo.issue/r1"),
                nsid("sh.tangled.repo.issue"),
                "anemone tide",
                "",
            ),
            doc(
                at("at://did:plc:teq/org.tangled.snippet.string/k1"),
                nsid("org.tangled.snippet.string"),
                "anemone.md",
                "anemone again",
            ),
        ])
        .await;
        let only_strings = idx
            .search(SearchRequest {
                filters: SearchFilters {
                    nsid: Some(nsid("org.tangled.snippet.string")),
                    ..SearchFilters::default()
                },
                ..SearchRequest::words("anemone", 10)
            })
            .await
            .unwrap();
        assert_eq!(only_strings.hits.len(), 1);
        assert_eq!(
            only_strings.hits[0].nsid.as_ref(),
            "org.tangled.snippet.string"
        );
    }

    #[tokio::test]
    async fn facets_filter_state_kind_label_author_and_assignee() {
        let idx = seeded(vec![
            ticket(T {
                rkey: "open-issue",
                labels: &["bug"],
                author: Some("did:plc:alice"),
                assignees: &["did:plc:bob", "did:plc:carol"],
                created_at: 5,
                ..T::default()
            }),
            ticket(T {
                rkey: "closed-issue",
                state: "closed",
                labels: &["bug", "docs"],
                created_at: 4,
                ..T::default()
            }),
            ticket(T {
                rkey: "merged-pull",
                state: "completed",
                pull: true,
                labels: &["docs"],
                author: Some("did:plc:bob"),
                assignees: &["did:plc:carol"],
                created_at: 3,
                ..T::default()
            }),
            ticket(T {
                rkey: "open-pull",
                pull: true,
                created_at: 2,
                ..T::default()
            }),
        ])
        .await;
        let run = |facets: Vec<Facet>| {
            let idx = &idx;
            async move { rkeys(&idx.search(tickets(facets, 10)).await.unwrap()) }
        };

        assert_eq!(
            run(vec![Facet::is(FacetKind::State(vec![TicketState::Open]))]).await,
            vec!["open-issue", "open-pull"]
        );
        assert_eq!(
            run(vec![Facet::is(FacetKind::Kind(vec![TicketKind::Pull]))]).await,
            vec!["merged-pull", "open-pull"]
        );
        assert_eq!(
            run(vec![Facet::is(FacetKind::State(vec![
                TicketState::Closed,
                TicketState::Completed
            ]))])
            .await,
            vec!["closed-issue", "merged-pull"]
        );
        assert_eq!(
            run(vec![Facet::is(FacetKind::Label(vec![
                rkey("bug"),
                rkey("docs")
            ]))])
            .await,
            vec!["open-issue", "closed-issue", "merged-pull"]
        );
        assert_eq!(
            run(vec![
                Facet::is(FacetKind::Label(vec![rkey("bug")])),
                Facet::is(FacetKind::Label(vec![rkey("docs")])),
            ])
            .await,
            vec!["closed-issue"]
        );
        assert_eq!(
            run(vec![Facet::not(FacetKind::Label(vec![rkey("bug")]))]).await,
            vec!["merged-pull", "open-pull"]
        );
        assert_eq!(
            run(vec![Facet::is(FacetKind::Author(vec![did("did:plc:bob")]))]).await,
            vec!["merged-pull"]
        );
        assert_eq!(
            run(vec![Facet::is(FacetKind::Author(vec![did(REPO)]))]).await,
            vec!["closed-issue", "open-pull"],
            "the repo only counts as an author for the tickets it opened itself"
        );
        assert_eq!(
            run(vec![Facet::is(FacetKind::Assignee(vec![did(
                "did:plc:carol"
            )]))])
            .await,
            vec!["open-issue", "merged-pull"]
        );
        assert_eq!(
            run(vec![Facet::not(FacetKind::Assignee(vec![did(
                "did:plc:bob"
            )]))])
            .await,
            vec!["closed-issue", "merged-pull", "open-pull"]
        );
        assert!(
            run(vec![Facet::is(FacetKind::Label(vec![]))])
                .await
                .is_empty()
        );
        assert_eq!(
            run(vec![Facet::not(FacetKind::Label(vec![]))]).await.len(),
            4
        );
    }

    #[tokio::test]
    async fn filters_alone_list_without_text() {
        let idx = seeded(dated(&[("a", 1), ("b", 2)])).await;
        let page = idx.search(tickets(vec![], 10)).await.unwrap();
        assert_eq!(rkeys(&page), vec!["b", "a"]);
        assert_eq!(page.total, 2);
        let asc = SearchRequest {
            sort: Sort::CreatedAsc,
            ..tickets(vec![], 10)
        };
        assert_eq!(rkeys(&idx.search(asc).await.unwrap()), vec!["a", "b"]);
    }

    #[tokio::test]
    async fn state_counts_ignore_the_state_filter_but_keep_the_rest() {
        let idx = seeded(vec![
            ticket(T {
                rkey: "a",
                title: "kelp",
                ..T::default()
            }),
            ticket(T {
                rkey: "b",
                title: "kelp",
                state: "closed",
                ..T::default()
            }),
            ticket(T {
                rkey: "c",
                title: "kelp",
                state: "closed",
                ..T::default()
            }),
            ticket(T {
                rkey: "d",
                title: "squid",
                ..T::default()
            }),
            ticket(T {
                rkey: "e",
                title: "kelp",
                state: "completed",
                pull: true,
                ..T::default()
            }),
        ])
        .await;
        let page = idx
            .search(SearchRequest {
                text: vec![TextTerm {
                    text: "kelp".into(),
                    negated: false,
                    prefix: false,
                }],
                state_counts: true,
                ..tickets(
                    vec![
                        Facet::is(FacetKind::State(vec![TicketState::Closed])),
                        Facet::is(FacetKind::Kind(vec![TicketKind::Issue])),
                    ],
                    10,
                )
            })
            .await
            .unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(
            page.state_counts,
            Some(StateCounts {
                open: 1,
                closed: 2,
                completed: 0
            })
        );
    }

    #[tokio::test]
    async fn keyset_pages_walk_ties_in_uri_order_without_gaps() {
        let idx = seeded(dated(&[
            ("a", 9),
            ("b", 7),
            ("c", 7),
            ("d", 7),
            ("e", 5),
            ("f", 3),
        ]))
        .await;
        let mut seen = Vec::new();
        let mut cursor = SearchCursor::Start;
        loop {
            let page = idx
                .search(SearchRequest {
                    cursor: cursor.clone(),
                    ..tickets(vec![], 2)
                })
                .await
                .unwrap();
            assert_eq!(page.total, 6);
            seen.extend(rkeys(&page));
            match page.next {
                Some(next @ SearchCursor::After(_)) => cursor = next,
                Some(other) => panic!("created sort must hand out keyset cursors: {other:?}"),
                None => break,
            }
        }
        assert_eq!(seen, vec!["a", "b", "c", "d", "e", "f"]);
    }

    #[tokio::test]
    async fn keyset_cursor_is_stable_under_inserts() {
        let idx = seeded(dated(&[("a", 9), ("b", 8), ("c", 7), ("d", 6)])).await;
        let first = idx.search(tickets(vec![], 2)).await.unwrap();
        assert_eq!(rkeys(&first), vec!["a", "b"]);
        idx.upsert(ticket(T {
            rkey: "new",
            created_at: 10,
            ..T::default()
        }))
        .await;
        idx.flush().await;
        let second = idx
            .search(SearchRequest {
                cursor: first.next.unwrap(),
                ..tickets(vec![], 2)
            })
            .await
            .unwrap();
        assert_eq!(rkeys(&second), vec!["c", "d"]);
        assert!(second.next.is_none());
    }

    #[tokio::test]
    async fn offsets_page_created_order_too() {
        let idx = seeded(dated(&[("a", 10), ("b", 9), ("c", 8), ("d", 7), ("e", 6)])).await;
        let page = idx
            .search(SearchRequest {
                cursor: SearchCursor::At(SearchOffset::new(2)),
                ..tickets(vec![], 2)
            })
            .await
            .unwrap();
        assert_eq!(rkeys(&page), vec!["c", "d"]);
        assert_eq!(page.total, 5);
        assert!(matches!(page.next, Some(SearchCursor::After(_))));
    }

    #[tokio::test]
    async fn relevance_pagination_advances_offset_cursor() {
        let names = ["nel", "olaren", "teq", "lyna", "bailey"];
        let idx = seeded(
            names
                .iter()
                .enumerate()
                .map(|(i, owner)| {
                    doc(
                        at(&format!("at://did:plc:{owner}/sh.tangled.repo.issue/r{i}")),
                        nsid("sh.tangled.repo.issue"),
                        "anemone",
                        "tides",
                    )
                })
                .collect(),
        )
        .await;
        let mut seen = 0;
        let mut cursor = SearchCursor::Start;
        loop {
            let page = idx
                .search(SearchRequest {
                    cursor: cursor.clone(),
                    ..SearchRequest::words("anemone", 2)
                })
                .await
                .unwrap();
            assert_eq!(page.total, 5);
            seen += page.hits.len();
            match page.next {
                Some(next @ SearchCursor::At(_)) => cursor = next,
                Some(other) => panic!("relevance must hand out offsets: {other:?}"),
                None => break,
            }
        }
        assert_eq!(seen, 5);
    }

    #[tokio::test]
    async fn rejects_deep_windows_and_mismatched_cursors() {
        let idx = build();
        let deep = SearchRequest {
            cursor: SearchCursor::At(SearchOffset::new(MAX_WINDOW as u32)),
            ..SearchRequest::words("x", 1)
        };
        assert!(matches!(
            idx.search(deep).await,
            Err(SearchError::WindowTooLarge)
        ));
        let mismatched = SearchRequest {
            cursor: SearchCursor::After(SearchKey {
                created_at: 1,
                uri: at("at://did:plc:squid/org.tangled.track.ticket/3lkelp"),
            }),
            ..SearchRequest::words("x", 1)
        };
        assert!(matches!(
            idx.search(mismatched).await,
            Err(SearchError::CursorSortMismatch)
        ));
    }

    #[tokio::test]
    async fn label_keys_resolve_names_within_a_repo() {
        let def = |repo: &str, rkey: &str, name: &str| SearchDoc {
            repo: Some(did(repo)),
            ..doc(
                at(&format!("at://{repo}/{LABEL_DEFINITION_NSID}/{rkey}")),
                nsid(LABEL_DEFINITION_NSID),
                name,
                "",
            )
        };
        let idx = seeded(vec![
            def(REPO, "3lbug", "Bug"),
            def(REPO, "3ldocs", "good first issue"),
            def("did:plc:other", "3lelse", "bug"),
        ])
        .await;
        let keys = idx
            .label_keys(
                did(REPO),
                vec!["bug".into(), "Good First Issue".into(), "missing".into()],
            )
            .await
            .unwrap();
        assert_eq!(keys.get("bug"), Some(&vec![rkey("3lbug")]));
        assert_eq!(keys.get("good first issue"), Some(&vec![rkey("3ldocs")]));
        assert!(!keys.contains_key("missing"));
    }

    #[tokio::test]
    async fn upsert_replaces_prior_document_for_same_uri() {
        let uri = at("at://did:plc:nel/sh.tangled.repo.issue/r1");
        let idx = seeded(vec![
            doc(uri.clone(), nsid("sh.tangled.repo.issue"), "abalone", ""),
            doc(uri, nsid("sh.tangled.repo.issue"), "limpet", ""),
        ])
        .await;
        let abalone = idx
            .search(SearchRequest::words("abalone", 10))
            .await
            .unwrap();
        assert!(abalone.hits.is_empty(), "old title must be evicted");
        let limpet = idx
            .search(SearchRequest::words("limpet", 10))
            .await
            .unwrap();
        assert_eq!(limpet.hits.len(), 1);
    }

    #[tokio::test]
    async fn state_changes_reindex_with_the_record() {
        let idx = seeded(vec![ticket(T {
            rkey: "a",
            ..T::default()
        })])
        .await;
        let open = || {
            tickets(
                vec![Facet::is(FacetKind::State(vec![TicketState::Open]))],
                10,
            )
        };
        assert_eq!(idx.search(open()).await.unwrap().total, 1);
        idx.upsert(ticket(T {
            rkey: "a",
            state: "closed",
            ..T::default()
        }))
        .await;
        idx.flush().await;
        assert_eq!(idx.search(open()).await.unwrap().total, 0);
    }

    #[tokio::test]
    async fn remove_drops_document_from_index() {
        let idx = build();
        let uri = at("at://did:plc:nel/sh.tangled.repo.issue/r1");
        idx.upsert(doc(
            uri.clone(),
            nsid("sh.tangled.repo.issue"),
            "whelk",
            "shell",
        ))
        .await;
        idx.remove(&uri).await;
        idx.flush().await;
        let hits = idx.search(SearchRequest::words("whelk", 10)).await.unwrap();
        assert!(hits.hits.is_empty());
    }

    #[tokio::test]
    async fn empty_query_short_circuits_to_empty_page() {
        let idx = seeded(vec![doc(
            at("at://did:plc:nel/sh.tangled.repo.issue/r1"),
            nsid("sh.tangled.repo.issue"),
            "abalone",
            "",
        )])
        .await;
        let page = idx.search(SearchRequest::words("   ", 10)).await.unwrap();
        assert!(page.hits.is_empty());
        assert!(page.next.is_none());
        let only_negated = SearchRequest {
            text: vec![TextTerm {
                text: "abalone".into(),
                negated: true,
                prefix: false,
            }],
            ..SearchRequest::new(10)
        };
        assert!(idx.search(only_negated).await.unwrap().hits.is_empty());
    }

    #[tokio::test]
    async fn flush_without_pending_ops_completes() {
        let idx = build();
        idx.flush().await;
    }

    fn issue_doc(i: usize, title: &str) -> SearchDoc {
        let uri = at(&format!("at://did:plc:nel/sh.tangled.repo.issue/r{i}"));
        doc(uri, nsid("sh.tangled.repo.issue"), title, "")
    }

    #[tokio::test]
    async fn writer_releases_after_idle_and_flush_and_reopens_for_remove() {
        let idx = build();
        let entry = issue_doc(1, "auto");
        let uri = entry.uri.clone();
        let writer_is_open = || {
            idx.inner
                .reader
                .searcher()
                .index()
                .directory()
                .exists(&tantivy::directory::INDEX_WRITER_LOCK.filepath)
                .unwrap()
        };
        assert!(!writer_is_open());
        idx.upsert(entry).await;
        idx.committed().await;
        assert!(writer_is_open());
        tokio::time::timeout(WRITER_IDLE_RELEASE + Duration::from_secs(2), async {
            while writer_is_open() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(idx.space_usage().num_docs, 1);

        idx.remove(&uri).await;
        idx.flush().await;
        assert_eq!(idx.space_usage().num_docs, 0);
        assert!(!writer_is_open());
    }

    #[tokio::test]
    async fn failed_commit_releases_writer_lock_at_deadline_and_on_flush() {
        let dir = tempfile::tempdir().unwrap();
        let template = build();
        let index = Index::create_in_dir(
            dir.path(),
            template.inner.reader.searcher().index().schema(),
        )
        .unwrap();
        let reader: IndexReader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()
            .unwrap();
        let (tx, rx) = mpsc::channel(1);
        let clock = Stopped::new();
        let task = tokio::spawn(writer_loop(
            index.clone(),
            DEFAULT_WRITER_HEAP_BYTES,
            template.inner.engine.fields,
            reader.clone(),
            rx,
            clock.clone(),
            Arc::new(Notify::new()),
        ));
        let op = || WriteOp::Edit(Edit::Upsert(Box::new(issue_doc(1, "abalone"))));
        let meta = dir.path().join("meta.json");
        let good_meta = std::fs::read(&meta).unwrap();
        let writer_lock = &tantivy::directory::INDEX_WRITER_LOCK;
        for flush in [false, true] {
            tx.send(op()).await.unwrap();
            let (started, _) = oneshot::channel();
            tx.send(WriteOp::Committed(started)).await.unwrap();
            // the queue has one slot. reserving it again means the writer handled the edit
            drop(tx.reserve().await.unwrap());
            assert!(index.directory().acquire_lock(writer_lock).is_err());

            // tantivy can't rename a new meta.json over a directory
            std::fs::remove_file(&meta).unwrap();
            std::fs::create_dir(&meta).unwrap();
            let (done, wait) = oneshot::channel();
            let message = if flush {
                WriteOp::Flush(done)
            } else {
                *clock.ahead.lock().unwrap() += BATCH_INTERVAL;
                WriteOp::Committed(done)
            };
            tx.send(message).await.unwrap();
            wait.await.unwrap();
            assert!(index.directory().acquire_lock(writer_lock).is_ok());
            std::fs::remove_dir(&meta).unwrap();
            std::fs::write(&meta, &good_meta).unwrap();
        }

        tx.send(op()).await.unwrap();
        let (done, wait) = oneshot::channel();
        tx.send(WriteOp::Flush(done)).await.unwrap();
        wait.await.unwrap();
        assert_eq!(reader.searcher().num_docs(), 1);
        drop(tx);
        task.await.unwrap();
    }

    struct Stopped {
        start: tokio::time::Instant,
        ahead: std::sync::Mutex<Duration>,
    }

    impl Stopped {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                start: Instant::now(),
                ahead: Default::default(),
            })
        }
    }

    impl Clock for Stopped {
        fn now_unix_micros(&self) -> bobbin_runtime::UnixMicros {
            bobbin_runtime::UnixMicros::new(0)
        }
        fn now_instant(&self) -> tokio::time::Instant {
            self.start + *self.ahead.lock().unwrap()
        }
        fn sleep(&self, _: Duration) -> bobbin_runtime::SleepFuture {
            Box::pin(std::future::pending())
        }
        fn sleep_until(&self, _: tokio::time::Instant) -> bobbin_runtime::SleepFuture {
            Box::pin(std::future::pending())
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_burst_of_writes_lands_in_one_commit() {
        let clock = Stopped::new();
        let idx = SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, clock.clone()).unwrap();
        for i in 0..1_000 {
            idx.upsert(issue_doc(i, "periwinkle")).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let early = idx
            .search(SearchRequest::words("periwinkle", 10))
            .await
            .unwrap();
        assert!(
            early.hits.is_empty(),
            "the burst committed before its interval was up"
        );

        *clock.ahead.lock().unwrap() += BATCH_INTERVAL;
        idx.upsert(issue_doc(1_000, "periwinkle")).await;
        idx.committed().await;
        let page = idx
            .search(SearchRequest::words("periwinkle", 10))
            .await
            .unwrap();
        assert_eq!(page.hits.len(), 10);
    }

    #[tokio::test]
    async fn a_waiter_can_finish_a_bulk_batch_before_its_deadline() {
        let clock = Stopped::new();
        let idx = SearchIndex::new(DEFAULT_WRITER_HEAP_BYTES, clock.clone()).unwrap();
        for i in 0..BULK_BATCH_MIN_OPS {
            idx.upsert(issue_doc(i, "kelp")).await;
        }
        while idx.inner.tx.capacity() < WRITE_QUEUE_CAPACITY {
            tokio::task::yield_now().await;
        }
        *clock.ahead.lock().unwrap() += BATCH_INTERVAL;
        idx.upsert(issue_doc(BULK_BATCH_MIN_OPS, "kelp")).await;
        while idx.inner.tx.capacity() < WRITE_QUEUE_CAPACITY {
            tokio::task::yield_now().await;
        }
        assert_eq!(idx.space_usage().num_docs, 0);

        tokio::time::timeout(Duration::from_secs(2), idx.committed())
            .await
            .unwrap();
        assert_eq!(idx.space_usage().num_docs as usize, BULK_BATCH_MIN_OPS + 1);
    }

    #[tokio::test]
    async fn reader_picks_up_merges_without_another_write() {
        let idx = build();
        for i in 0..8 {
            idx.upsert(issue_doc(i, "kelp")).await;
            idx.flush().await;
        }
        tokio::time::timeout(Duration::from_secs(2), async {
            while idx.inner.reader.searcher().segment_readers().len() > 1 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(idx.space_usage().num_docs, 8);
    }

    #[tokio::test]
    async fn writer_auto_commits_on_idle_interval() {
        let idx = build();
        idx.upsert(doc(
            at("at://did:plc:nel/sh.tangled.repo.issue/r1"),
            nsid("sh.tangled.repo.issue"),
            "auto",
            "",
        ))
        .await;
        tokio::time::sleep(BATCH_INTERVAL * 3).await;
        let page = idx.search(SearchRequest::words("auto", 10)).await.unwrap();
        assert_eq!(page.hits.len(), 1);
    }

    #[test]
    fn next_cursor_advances_by_limit_when_more_results() {
        assert_eq!(next_cursor(0, 10, true), Some(SearchOffset::new(10)));
        assert_eq!(next_cursor(10, 25, true), Some(SearchOffset::new(35)));
    }

    #[test]
    fn next_cursor_is_none_when_no_more_results() {
        assert_eq!(next_cursor(0, 10, false), None);
        assert_eq!(next_cursor(99, 50, false), None);
    }

    #[test]
    fn next_cursor_returns_none_on_u32_overflow_rather_than_wrapping() {
        let max = u32::MAX as usize;
        assert_eq!(next_cursor(max, 1, true), None);
        assert_eq!(next_cursor(max - 5, 10, true), None);
        assert_eq!(
            next_cursor(max - 10, 10, true),
            Some(SearchOffset::new(u32::MAX))
        );
    }
}
