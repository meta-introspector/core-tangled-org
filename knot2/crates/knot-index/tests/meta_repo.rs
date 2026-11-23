use knot_index::Resolved;
use knot_types::RepoDid;

mod common;
use common::{World, acc, own, rkey};

#[test]
fn the_meta_repo_round_trips_every_projection_from_git() {
    let world = World::new();
    world.seed_members();

    let repo = RepoDid::new("did:plc:squid").unwrap();
    world.seed_manifest(&repo, "nel", "anemone");
    world.set_collaborator(&repo, "lyna", true);
    let boot = || {
        let index = world.index();
        index.rebuild().unwrap();
        index.warm_collaborators();
        index.warm_declarations();
        index
    };

    let first = boot();
    assert_eq!(first.effective_member(&acc("nel")), Resolved::Ready(true));
    assert_eq!(first.hosted_repos().unwrap(), vec![repo.clone()]);
    assert_eq!(
        first.effective_member(&acc("olaren")),
        Resolved::Ready(true)
    );
    assert_eq!(
        first.lookup_repo(&own("nel"), &rkey("anemone")),
        Some(repo.clone())
    );
    assert_eq!(
        first.effective_collaborator(&repo, &acc("lyna")),
        Resolved::Ready(true)
    );

    let second = boot();
    ["nel", "olaren", "lyna", "stranger"]
        .into_iter()
        .for_each(|who| {
            assert_eq!(
                first.effective_member(&acc(who)),
                second.effective_member(&acc(who))
            );
            assert_eq!(
                first.effective_collaborator(&repo, &acc(who)),
                second.effective_collaborator(&repo, &acc(who)),
            );
        });
    assert_eq!(
        first.lookup_repo(&own("nel"), &rkey("anemone")),
        second.lookup_repo(&own("nel"), &rkey("anemone")),
    );
}
