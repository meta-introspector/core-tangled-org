use divan::Bencher;
use divan::counter::ItemsCount;
use knot_bench::{ChangeCount, build_linear_cob};

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

const GRADES: &[u32] = &[64, 512, 4096];

fn main() {
    divan::main();
}

#[divan::bench(args = GRADES)]
fn replay(bencher: Bencher, changes: u32) {
    let cob = build_linear_cob(ChangeCount::new(changes));
    bencher
        .counter(ItemsCount::new(changes as usize))
        .bench_local(|| cob.replay());
}
