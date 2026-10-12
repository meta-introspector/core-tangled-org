use knot_bench::{RepoCount, build_registry};
use knot_index::Resolved;

#[test]
fn the_registry_fixture_boots_without_materializing_collaborators() {
    let registry = build_registry(RepoCount::new(8));
    let index = registry.index();
    index.rebuild().unwrap();

    registry.dids().iter().for_each(|repo| {
        assert_eq!(
            index.effective_collaborator(repo, &knot_types::AccountDid::new("did:plc:nel").unwrap()),
            Resolved::Warming,
            "rebuild mustn't materialize any collaborator COB, so every repo reads warming until first access"
        );
    });

    let first = &registry.dids()[0];
    index.ensure_collaborators(first).unwrap();
    assert!(
        !index
            .effective_collaborator(first, &knot_types::AccountDid::new("did:plc:nel").unwrap())
            .is_warming(),
        "a repo materializes on first access"
    );
}
