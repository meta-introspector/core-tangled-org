use bobbin_edge_index::{EdgeStore, PageCursor, PageLimit, SortDir};
use bobbin_runtime::RuntimeHasher;
use bobbin_types::edges::Edge;
use bobbin_types::ids::{EdgeKey, SubjectRef, nsid_static};
use divan::Bencher;
use divan::counter::ItemsCount;
use jacquard_common::{DefaultStr, types::did::Did, types::string::AtUri};

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

const EDGE_COUNT: usize = 100_000;
const GLOBAL_ACTOR_COUNT: usize = 250_000;
const PAGE_SIZE: u32 = 1_000;
const RECENT_COUNT: usize = 1_000;
const KINDS: [(&str, &str); 3] = [
    ("org.tangled.repo.manifest", "org.tangled.repo.manifest"),
    ("sh.tangled.repo.issue.by", "sh.tangled.repo.issue"),
    ("sh.tangled.repo.pull.by", "sh.tangled.repo.pull"),
];

fn did(value: &str) -> Did<DefaultStr> {
    Did::new_owned(value).expect("valid did")
}

fn populated_store() -> (EdgeStore, Vec<EdgeKey>) {
    let store = EdgeStore::new(RuntimeHasher::default());
    let actor = did("did:plc:profileactor");
    let keys = KINDS
        .iter()
        .map(|(kind, _)| EdgeKey::new(nsid_static(kind), SubjectRef::Did(actor.clone())))
        .collect();
    for index in 0..EDGE_COUNT {
        let (kind, collection) = KINDS[index % KINDS.len()];
        let source = AtUri::new_owned(format!(
            "at://did:plc:owner{}/{collection}/item{index}",
            index % 1_000,
        ))
        .expect("valid at-uri");
        store.add(Edge {
            kind: nsid_static(kind),
            subject: SubjectRef::Did(actor.clone()),
            source,
            sort_micros: index as u64,
        });
    }
    (store, keys)
}

fn globally_populated_store() -> (EdgeStore, Vec<EdgeKey>) {
    let store = EdgeStore::new(RuntimeHasher::default());
    for index in 0..GLOBAL_ACTOR_COUNT {
        let actor = did(&format!("did:plc:actor{index}"));
        store.add(Edge {
            kind: nsid_static("org.tangled.repo.manifest"),
            subject: SubjectRef::Did(actor.clone()),
            source: AtUri::new_owned(format!(
                "at://{}/org.tangled.repo.manifest/self",
                actor.as_ref(),
            ))
            .expect("valid at-uri"),
            sort_micros: index as u64,
        });
    }
    let target = did("did:plc:targetactor");
    let keys = KINDS
        .iter()
        .map(|(kind, collection)| {
            store.add(Edge {
                kind: nsid_static(kind),
                subject: SubjectRef::Did(target.clone()),
                source: AtUri::new_owned(format!("at://did:plc:targetactor/{collection}/item",))
                    .expect("valid at-uri"),
                sort_micros: GLOBAL_ACTOR_COUNT as u64,
            });
            EdgeKey::new(nsid_static(kind), SubjectRef::Did(target.clone()))
        })
        .collect();
    (store, keys)
}

fn collect_recent(store: &EdgeStore, keys: &[EdgeKey], cutoff: u64) -> usize {
    let limit = PageLimit::new(PAGE_SIZE).expect("valid page size");
    let mut cursor = PageCursor::Start;
    let mut count = 0;
    loop {
        let page = store.list_multi(keys, cursor, limit, SortDir::Desc);
        let mut reached_cutoff = false;
        for item in page.items {
            if item.sort_micros < cutoff {
                reached_cutoff = true;
                break;
            }
            count += 1;
        }
        if reached_cutoff {
            break;
        }
        let Some(next) = page.next else {
            break;
        };
        cursor = PageCursor::After(next);
    }
    count
}

fn main() {
    divan::main();
}

#[divan::bench]
fn profile_activity_skeleton_page(bencher: Bencher) {
    let (store, keys) = populated_store();
    let limit = PageLimit::new(PAGE_SIZE).expect("valid page size");
    bencher
        .counter(ItemsCount::new(PAGE_SIZE))
        .bench_local(|| store.list_multi(&keys, PageCursor::Start, limit, SortDir::Desc));
}

#[divan::bench]
fn profile_activity_skeleton_window(bencher: Bencher) {
    let (store, keys) = populated_store();
    let cutoff = (EDGE_COUNT - RECENT_COUNT) as u64;
    bencher
        .counter(ItemsCount::new(RECENT_COUNT))
        .bench_local(|| collect_recent(&store, &keys, cutoff));
}

#[divan::bench]
fn profile_activity_among_users(bencher: Bencher) {
    let (store, keys) = globally_populated_store();
    let limit = PageLimit::new(PAGE_SIZE).expect("valid page size");
    bencher
        .counter(ItemsCount::new(keys.len()))
        .bench_local(|| store.list_multi(&keys, PageCursor::Start, limit, SortDir::Desc));
}
