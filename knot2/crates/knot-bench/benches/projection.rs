use divan::Bencher;
use divan::counter::ItemsCount;
use knot_bench::{GrantListCount, build_collaborator_grant_list};

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

const GRANT_LIST_GRADES: &[u32] = &[64, 512, 4096];

fn main() {
    divan::main();
}

#[divan::bench(args = GRANT_LIST_GRADES)]
fn collaborator_refresh(bencher: Bencher, collaborators: u32) {
    let built = build_collaborator_grant_list(GrantListCount::new(collaborators));
    let index = built.index();
    index.rebuild().expect("rebuild");
    index
        .ensure_collaborators(built.repo())
        .expect("first materialize");
    bencher
        .counter(ItemsCount::new(collaborators as usize))
        .bench_local(|| index.refresh_collaborators(built.repo()).expect("refresh"));
}
