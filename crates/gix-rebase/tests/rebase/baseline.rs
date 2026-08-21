use gix_rebase::replay::{self, EmptyBehavior, Pick};

use crate::{Case, complete, conflict, fixture};

/// `git rebase` throws every extra commit header away, which is the one thing this crate exists not
/// to do. Those cases get their own assertions below instead of an oid comparison.
const DIVERGES_FROM_GIT: &[&str] = &["extra-headers"];

#[test]
fn every_case_matches_git() -> crate::Result {
    let cases = std::fs::read_to_string(fixture().join("baseline.cases"))?;
    let mut seen = 0;
    for line in cases.lines().filter(|line| !line.trim().is_empty()) {
        let (name, conflicted) = line
            .split_once(' ')
            .expect("`<name> <conflicted>` per line");
        let conflicted = conflicted.trim() == "1";
        seen += 1;

        let case = Case::open(name);
        let outcome = case.replay(case.git_default_options())?;

        if conflicted {
            let stopped = conflict(outcome);
            assert!(
                case.expected().is_empty(),
                "{name}: git conflicted, so it cannot have recorded a result"
            );
            assert!(
                stopped
                    .unresolved_paths(replay::Options::default().treat_as_unresolved)
                    .next()
                    .is_some(),
                "{name}: a conflict must name at least one path"
            );
            continue;
        }

        let ours = complete(outcome);
        let theirs = case.expected();

        if DIVERGES_FROM_GIT.contains(&name) {
            assert_eq!(
                ours.rewritten().count(),
                theirs.len(),
                "{name}: we must replay the same commits as git, even where the objects differ"
            );
            continue;
        }

        assert_eq!(
            ours.rewritten().collect::<Vec<_>>(),
            theirs,
            "{name}: the replayed commits must be byte-identical to git's"
        );
        assert_eq!(
            ours.tip,
            theirs.last().copied().unwrap_or(case.onto),
            "{name}: the tip must be git's tip"
        );
    }
    assert_eq!(seen, 8, "all fixture cases ran; adjust when adding one");
    Ok(())
}

#[test]
fn extra_headers_survive_even_though_git_drops_them() -> crate::Result {
    let case = Case::open("extra-headers");
    let ours = complete(case.replay(case.git_default_options())?);
    let theirs = case.expected();
    let picks = case.picks();

    let (ours_first, theirs_first) = (ours.rewritten().next().expect("a commit"), theirs[0]);
    assert_ne!(
        ours_first, theirs_first,
        "keeping the headers necessarily changes the object id"
    );

    assert_eq!(
        case.header(ours_first, "change-id").as_deref(),
        Some("zzzzkzkzkzkzkzkzkzkzkzkzkzkz"),
        "the `change-id` is carried over verbatim"
    );
    assert_eq!(
        case.header(ours_first, "x-custom").as_deref(),
        Some("just because"),
        "headers we know nothing about are carried over too"
    );
    assert_eq!(
        case.header(theirs_first, "change-id"),
        None,
        "git, for comparison, drops them"
    );

    // Everything else has to be exactly what git produced.
    let (mine, gits, original) = (
        case.commit(ours_first),
        case.commit(theirs_first),
        case.commit(picks[0]),
    );
    assert_eq!(mine.tree, gits.tree, "same merge result");
    assert_eq!(mine.parents, gits.parents, "same new parent");
    assert_eq!(mine.author, original.author, "the author is preserved");
    assert_eq!(mine.author, gits.author, "git preserves it the same way");
    assert_eq!(mine.committer, gits.committer, "same fresh committer");
    assert_eq!(mine.message, gits.message, "same message");

    // The follow-up commit carries no headers of its own, so everything about it matches git's --
    // except its parent, and therefore its id, because our first commit is a different object.
    let (plain, gits_plain) = (
        case.commit(ours.rewritten().nth(1).expect("a second commit")),
        case.commit(theirs[1]),
    );
    assert_eq!(plain.tree, gits_plain.tree);
    assert_eq!(plain.author, gits_plain.author);
    assert_eq!(plain.committer, gits_plain.committer);
    assert_eq!(plain.message, gits_plain.message);
    assert!(plain.extra_headers.is_empty());
    assert_eq!(
        plain.parents.as_slice(),
        [ours_first],
        "it follows our commit, which is why its own id differs from git's"
    );
    Ok(())
}

#[test]
fn a_stale_signature_is_stripped() -> crate::Result {
    let case = Case::open("stale-signature");
    let ours = complete(case.replay(case.git_default_options())?);
    let rewritten = ours.rewritten().next().expect("a commit");

    assert_eq!(
        case.commit(rewritten).extra_headers,
        Vec::new(),
        "a signature and a mergetag cannot survive a rewrite, so they go"
    );
    assert_eq!(
        vec![rewritten],
        case.expected(),
        "which makes the commit byte-identical to git's"
    );
    Ok(())
}

#[test]
fn a_commit_that_becomes_empty_is_dropped_but_can_be_kept() -> crate::Result {
    let case = Case::open("becomes-empty");
    let picks = case.picks();
    assert_eq!(picks.len(), 2, "the fixture replays two commits");

    let dropped = complete(case.replay(case.git_default_options())?);
    assert_eq!(
        dropped.picks[0],
        Pick::Dropped,
        "the commit whose changes are already upstream goes, as `--empty=drop` is git's default"
    );
    assert_eq!(dropped.dropped(), 1);
    assert_eq!(
        dropped.rewritten().collect::<Vec<_>>(),
        case.expected(),
        "leaving exactly what git left"
    );

    let kept = complete(case.replay(replay::Options {
        empty: EmptyBehavior::Keep,
        ..case.git_default_options()
    })?);
    assert_eq!(kept.dropped(), 0, "`--empty=keep` keeps it");
    assert_eq!(kept.rewritten().count(), 2);
    Ok(())
}

#[test]
fn a_commit_that_started_empty_is_kept_but_can_be_dropped() -> crate::Result {
    let case = Case::open("starts-empty");
    let kept = complete(case.replay(case.git_default_options())?);
    assert_eq!(
        kept.rewritten().collect::<Vec<_>>(),
        case.expected(),
        "an intentionally empty commit is kept, byte-identical to git's"
    );
    assert_eq!(kept.dropped(), 0);

    let dropped = complete(case.replay(replay::Options {
        empty: EmptyBehavior::AbandonWasEmpty,
        ..case.git_default_options()
    })?);
    assert_eq!(dropped.dropped(), 1, "`--no-keep-empty` drops it");
    Ok(())
}

/// The four variants are the four combinations of git's `--empty` and `--keep-empty`, so pin every
/// one of them against both shapes of empty commit. `becomes-empty` replays a commit whose changes
/// are already upstream alongside one that isn't; `starts-empty` replays a deliberately empty commit
/// alongside one that isn't. Each fixture therefore has exactly one droppable commit, and which
/// variants drop it is the whole behaviour.
#[test]
fn each_empty_behaviour_is_one_pair_of_git_flags() -> crate::Result {
    let grid = [
        // (behaviour, dropped in `becomes-empty`, dropped in `starts-empty`)
        (EmptyBehavior::Keep, 0, 0),
        (EmptyBehavior::AbandonWasEmpty, 0, 1),
        (EmptyBehavior::AbandonNewlyEmpty, 1, 0),
        (EmptyBehavior::AbandonAllEmpty, 1, 1),
    ];
    for (empty, becomes_empty, starts_empty) in grid {
        for (name, want) in [
            ("becomes-empty", becomes_empty),
            ("starts-empty", starts_empty),
        ] {
            let case = Case::open(name);
            let ours = complete(case.replay(replay::Options {
                empty,
                ..case.git_default_options()
            })?);
            assert_eq!(ours.dropped(), want, "{name} under {empty:?}");
            assert_eq!(
                ours.rewritten().count() + ours.dropped(),
                case.picks().len(),
                "{name} under {empty:?}: every pick has to be accounted for"
            );
        }
    }

    assert_eq!(
        EmptyBehavior::default(),
        EmptyBehavior::AbandonNewlyEmpty,
        "our default is git's: keep a deliberately empty commit, drop a redundant one"
    );
    Ok(())
}

#[test]
fn renames_are_detected_like_git_does() -> crate::Result {
    let case = Case::open("rename-and-edit");
    let ours = complete(case.replay(case.git_default_options())?);
    assert_eq!(
        ours.rewritten().collect::<Vec<_>>(),
        case.expected(),
        "the edit has to follow the rename, or the trees won't match git's"
    );

    // Guard the guard: with rename tracking off this is a modify/delete conflict, so a regression in
    // how the options are wired up cannot pass silently.
    let without_rewrites = conflict(case.replay(replay::Options {
        tree_merge: gix_merge::tree::Options {
            rewrites: None,
            ..case.git_default_options().tree_merge
        },
        ..case.git_default_options()
    })?);
    assert_eq!(
        without_rewrites
            .unresolved_paths(replay::Options::default().treat_as_unresolved)
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        vec!["old-name.txt".to_string()],
        "without rename tracking the edit has nowhere to go"
    );
    Ok(())
}

#[test]
fn a_source_already_based_on_the_tip_is_only_reparented() -> crate::Result {
    let case = Case::open("already-based");
    let ours = complete(case.replay(case.git_default_options())?);
    assert_eq!(
        ours.rewritten().collect::<Vec<_>>(),
        case.expected(),
        "git rewrites them too, because the committer changes"
    );

    let picks = case.picks();
    for (original, rewritten) in picks.iter().zip(ours.rewritten()) {
        let (before, after) = (case.commit(*original), case.commit(rewritten));
        assert_eq!(
            after.tree, before.tree,
            "no merge happened, so the tree is untouched"
        );
        assert_eq!(after.author, before.author);
        assert_eq!(
            after.committer,
            crate::rebase_committer(),
            "only the committer moved"
        );
    }
    Ok(())
}

#[test]
fn a_conflict_reports_the_offending_path_and_writes_no_commit() -> crate::Result {
    let case = Case::open("conflict");
    let picks = case.picks();
    let stopped = conflict(case.replay(case.git_default_options())?);

    assert_eq!(
        stopped.at, picks[0],
        "it stops at the commit that conflicted"
    );
    assert_eq!(stopped.onto, case.onto, "having written nothing before it");
    assert!(stopped.picks.is_empty());
    assert_eq!(
        stopped
            .unresolved_paths(replay::Options::default().treat_as_unresolved)
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        vec!["file.txt".to_string()],
    );
    Ok(())
}

#[test]
fn a_merge_commit_cannot_be_replayed() -> crate::Result {
    // Build a merge commit out of the two diverged sides the `conflict` fixture already has.
    let case = Case::open("conflict");
    let merge = {
        let mut commit = case.commit(case.source);
        commit.parents.push(case.onto);
        gix_object::Write::write(&case.repo, &commit).expect("the merge commit can be written")
    };

    let err = case
        .replay_onto(case.onto, &[merge], case.git_default_options())
        .expect_err("a merge commit is refused");
    assert!(
        matches!(err, replay::Error::MergeCommit { parents: 2, .. }),
        "got {err:?}"
    );
    Ok(())
}

#[test]
fn a_root_commit_is_replayed_against_the_empty_tree() -> crate::Result {
    // `linear`'s first commit has no parent; replaying it onto `onto` is what `git rebase --root`
    // would do, and its changes are already there, so it drops.
    let case = Case::open("linear");
    let root = {
        let mut ids: Vec<_> = case
            .repo
            .rev_walk([case.onto])
            .all()?
            .map(|info| info.expect("commit is present").id)
            .collect();
        ids.pop().expect("a root commit")
    };
    let ours = complete(case.replay_onto(case.onto, &[root], case.git_default_options())?);
    assert_eq!(ours.picks, vec![Pick::Dropped]);
    assert_eq!(ours.tip, case.onto, "nothing was written");
    Ok(())
}
