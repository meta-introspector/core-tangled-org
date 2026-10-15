use divan::Bencher;
use divan::counter::ItemsCount;
use knot_bench::{
    GrantListCount, IssueCount, RepoCount, RepoIndex, build_collaborator_grant_list,
    build_issue_tracker, build_registry,
};
use knot_cob::checkpoint_ref_name;
use knot_types::TypeName;

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

const GRANT_LIST_GRADES: &[u32] = &[64, 512, 4096];
const REGISTRY_GRADES: &[u64] = &[64, 4096];
const TRACKER_GRADES: &[u32] = &[100, 1000];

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

#[divan::bench(args = REGISTRY_GRADES)]
fn resolve(bencher: Bencher, repos: u64) {
    let registry = build_registry(RepoCount::new(repos));
    let index = registry.index();
    index.rebuild().expect("rebuild");
    let (owner, rkey) = registry.alias(RepoIndex::new(repos / 2));
    bencher
        .counter(ItemsCount::new(1usize))
        .bench_local(|| index.resolve_repo(&owner, &rkey));
}

#[divan::bench(args = TRACKER_GRADES)]
fn social_boot(bencher: Bencher, issues: u32) {
    let built = build_issue_tracker(IssueCount::new(issues));
    assert!(
        built.checkpoints().is_empty(),
        "a one-change object should never write a checkpoint"
    );
    let edited = built.edit_first_issue_past_stride();
    assert_eq!(
        built.checkpoints(),
        vec![
            checkpoint_ref_name(
                &TypeName::new(knot_record::ticket::TICKET_COLLECTION).expect("ticket type name"),
                edited
            )
            .expect("checkpoint ref name")
        ],
        "the checkpoint path oughtta apply per object: the one edited past the stride, and no other"
    );
    let (index, social) = built.index().split_social();
    index.rebuild().expect("rebuild");
    bencher
        .counter(ItemsCount::new(2 * issues as usize))
        .bench_local(|| {
            social
                .for_repo(built.repo())
                .refresh()
                .expect("cold social rebuild")
        });
}
