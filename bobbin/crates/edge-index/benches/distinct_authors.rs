use bobbin_edge_index::{EdgeStore, PageCursor, PageLimit, PageOffset, SortDir};
use bobbin_runtime::RuntimeHasher;
use bobbin_types::edges::Edge;
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static};
use divan::Bencher;
use divan::counter::ItemsCount;
use jacquard_common::{DefaultStr, types::did::Did, types::string::AtUri};

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

const PAGE_SIZE: u32 = 100;

fn edge_counts() -> Vec<usize> {
    std::env::var("BOBBIN_DISTINCT_BENCH_EDGES")
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(|entry| entry.parse().expect("edge count"))
                .collect()
        })
        .unwrap_or_else(|_| vec![1_000, 10_000])
}

fn did(value: &str) -> Did<DefaultStr> {
    Did::new_owned(value).expect("valid did")
}

fn populated_store(edges: usize, author_for: impl Fn(usize) -> usize) -> (EdgeStore, EdgeKey) {
    let store = EdgeStore::new(RuntimeHasher::default());
    let subject = did("did:plc:subject");
    let kind = nsid_static("org.tangled.feed.star");
    let key = EdgeKey::new(kind.clone(), SubjectRef::Did(subject.clone()));

    (0..edges).for_each(|index| {
        let author = author_for(index);
        let source = AtUri::new_owned(format!(
            "at://did:plc:author{author}/org.tangled.feed.star/r{index}",
        ))
        .expect("valid at-uri");
        store.add(Edge {
            kind: kind.clone(),
            subject: SubjectRef::Did(subject.clone()),
            source,
            sort_micros: index as u64,
        });
    });

    (store, key)
}

fn unique_store(edges: usize) -> (EdgeStore, EdgeKey) {
    populated_store(edges, |index| index)
}

fn paired_author_store(edges: usize) -> (EdgeStore, EdgeKey) {
    populated_store(edges, |index| index / 2)
}

fn hot_author_store(edges: usize) -> (EdgeStore, EdgeKey) {
    let authors = (edges / 10).max(PAGE_SIZE as usize + 1);
    populated_store(edges, |index| index.min(authors - 1))
}

fn page_limit() -> PageLimit {
    PageLimit::new(PAGE_SIZE).expect("valid page size")
}

fn walk(store: &EdgeStore, key: &EdgeKey) -> usize {
    std::iter::successors(
        Some(store.list_distinct_authors(key, PageCursor::Start, page_limit(), SortDir::Desc)),
        |page| {
            page.next.map(|token| {
                store.list_distinct_authors(
                    key,
                    PageCursor::After(token),
                    page_limit(),
                    SortDir::Desc,
                )
            })
        },
    )
    .map(|page| page.items.len())
    .sum()
}

fn main() {
    divan::main();
}

#[divan::bench(args = edge_counts())]
fn build_unique(bencher: Bencher, edges: usize) {
    bencher
        .counter(ItemsCount::new(edges))
        .bench_local(|| unique_store(edges));
}

#[divan::bench(args = edge_counts())]
fn build_paired_authors(bencher: Bencher, edges: usize) {
    bencher
        .counter(ItemsCount::new(edges))
        .bench_local(|| paired_author_store(edges));
}

#[divan::bench(args = edge_counts())]
fn build_hot_author(bencher: Bencher, edges: usize) {
    bencher
        .counter(ItemsCount::new(edges))
        .bench_local(|| hot_author_store(edges));
}

#[divan::bench(args = edge_counts())]
fn first_page_unique(bencher: Bencher, edges: usize) {
    let (store, key) = unique_store(edges);
    bencher.counter(ItemsCount::new(PAGE_SIZE)).bench_local(|| {
        store.list_distinct_authors(&key, PageCursor::Start, page_limit(), SortDir::Desc)
    });
}

#[divan::bench(args = edge_counts())]
fn first_page_hot_author(bencher: Bencher, edges: usize) {
    let (store, key) = hot_author_store(edges);
    bencher.counter(ItemsCount::new(PAGE_SIZE)).bench_local(|| {
        store.list_distinct_authors(&key, PageCursor::Start, page_limit(), SortDir::Desc)
    });
}

#[divan::bench(args = edge_counts())]
fn middle_cursor_unique(bencher: Bencher, edges: usize) {
    let (store, key) = unique_store(edges);
    let offset = edges / 2 - PAGE_SIZE as usize;
    let cursor = store
        .list_distinct_authors(
            &key,
            PageOffset::new(offset as u64),
            page_limit(),
            SortDir::Desc,
        )
        .next
        .expect("middle cursor");

    bencher.counter(ItemsCount::new(PAGE_SIZE)).bench_local(|| {
        store.list_distinct_authors(&key, PageCursor::After(cursor), page_limit(), SortDir::Desc)
    });
}

#[divan::bench(args = edge_counts())]
fn full_walk_unique(bencher: Bencher, edges: usize) {
    let (store, key) = unique_store(edges);
    bencher
        .counter(ItemsCount::new(edges))
        .bench_local(|| walk(&store, &key));
}
