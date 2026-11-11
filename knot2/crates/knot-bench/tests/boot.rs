use knot_bench::{RepoCount, build_repos};
use knot_index::Resolved;

#[test]
fn the_repos_fixture_boots_without_materializing_collaborators() {
    let repos = build_repos(RepoCount::new(8));
    let index = repos.index();
    index.rebuild().unwrap();

    repos.dids().iter().for_each(|repo| {
        assert_eq!(
            index.effective_collaborator(repo, &knot_types::AccountDid::new("did:plc:nel").unwrap()),
            Resolved::Warming,
            "rebuild mustn't materialize any collaborator COB, so every repo reads warming until first access"
        );
    });

    let first = &repos.dids()[0];
    index.ensure_collaborators(first).unwrap();
    assert!(
        !index
            .effective_collaborator(first, &knot_types::AccountDid::new("did:plc:nel").unwrap())
            .is_warming(),
        "a repo materializes on first access"
    );
    assert_eq!(
        index.effective_collaborators(first),
        Resolved::Ready(vec![
            knot_types::AccountDid::new("did:plc:acct000000000002").unwrap()
        ]),
        "the collaborator seeded on the chain reads back from its tip tree"
    );
}
