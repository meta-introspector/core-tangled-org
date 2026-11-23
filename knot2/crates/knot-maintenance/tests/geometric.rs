#![allow(clippy::print_stderr, reason = "tests can print stderr")]
use std::collections::BTreeSet;

use knot_git::Repo;
use knot_maintenance::{GeometricFactor, Options, PruneGrace, run_repo};
use knot_types::{ObjectFormat, Oid, RefName};

mod common;
use common::{
    EMPTY_TREE_SHA1, chain, create_repo, delete_ref, empty_tree, fsck_clean, git_available,
    has_cruft_pack, idx_stems, midx_verifies, now, options, reachable_objects, set_ref,
};

fn opts(factor: u64, grace: PruneGrace) -> Options {
    Options {
        geometric_factor: GeometricFactor::new(factor),
        prune_grace: grace,
        commit_graph: false,
        bitmap: false,
        ..options()
    }
}

fn main_ref(repo: &Repo) -> Option<Oid> {
    repo.find_ref(&RefName::new("refs/heads/main").unwrap())
        .unwrap()
}

fn no_reachable_loss(format: ObjectFormat) {
    if !git_available() {
        eprintln!("skipping geometric differential: git unavailable");
        return;
    }
    let scan = tempfile::tempdir().unwrap();
    let empty = empty_tree(format);
    let repo = create_repo(scan.path(), format, "did:plc:scallop");
    let opts = opts(2, PruneGrace::from_secs(86_400));

    (0..6).fold((None, BTreeSet::new()), |(tip, seen), round| {
        let next = chain(&repo, empty, round * 2..round * 2 + 2, tip);
        set_ref(&repo, "refs/heads/main", next);
        run_repo(&repo, now(), &opts).unwrap();

        let r = Repo::open(repo.git().git_dir()).unwrap();
        assert!(fsck_clean(&r), "{format:?} r{round}: not fsck-clean");
        if let Some((ok, stderr)) = midx_verifies(&r) {
            assert!(ok, "{format:?} r{round} midx: {stderr}");
        }
        assert_eq!(
            main_ref(&r),
            Some(next),
            "{format:?} r{round}: main lost its tip"
        );
        let present = reachable_objects(&r);
        assert!(
            seen.is_subset(&present),
            "{format:?} r{round}: a reachable object went missing"
        );
        (Some(next), present)
    });
}

#[test]
fn geometric_no_reachable_loss_sha1() {
    no_reachable_loss(ObjectFormat::SHA1);
}

#[test]
fn geometric_no_reachable_loss_sha256() {
    no_reachable_loss(ObjectFormat::SHA256);
}

#[test]
fn geometric_keeps_the_large_pack_while_rolling_up_then_crufting_small_packs() {
    if !git_available() {
        eprintln!("skipping geometric behavior test: git unavailable");
        return;
    }
    let scan = tempfile::tempdir().unwrap();
    let repo = create_repo(scan.path(), ObjectFormat::SHA1, "did:plc:conch");
    let opts = opts(2, PruneGrace::from_secs(86_400));

    let big = chain(&repo, EMPTY_TREE_SHA1, 0..10, None);
    set_ref(&repo, "refs/heads/main", big);
    run_repo(&repo, now(), &opts).unwrap();
    let large = idx_stems(&repo);
    assert_eq!(
        large.len(),
        1,
        "the initial repack settles to one large pack"
    );

    let advanced = chain(&repo, EMPTY_TREE_SHA1, 100..102, Some(big));
    set_ref(&repo, "refs/heads/main", advanced);
    run_repo(&repo, now(), &opts).unwrap();
    assert!(
        large.is_subset(&idx_stems(&repo)),
        "the large pack is kept verbatim"
    );
    assert_eq!(
        idx_stems(&repo).len(),
        2,
        "small additions roll into a second pack"
    );

    let feature = chain(&repo, EMPTY_TREE_SHA1, 200..202, Some(advanced));
    set_ref(&repo, "refs/heads/feature", feature);
    run_repo(&repo, now(), &opts).unwrap();
    delete_ref(&repo, "refs/heads/feature");

    let report = run_repo(&repo, now().saturating_add_secs(432_000), &opts).unwrap();
    assert!(
        report.prune.crufted.get() >= 1,
        "young rolled-up garbage is crufted"
    );
    assert!(
        large.is_subset(&idx_stems(&repo)) && has_cruft_pack(&repo),
        "large pack untouched, cruft written"
    );

    let reopened = Repo::open(repo.git().git_dir()).unwrap();
    assert!(
        fsck_clean(&reopened),
        "not fsck-clean after roll-up and cruft"
    );
    assert!(
        reopened.contains(advanced) && reopened.contains(feature),
        "reachable tip and young orphan both survive"
    );
}

#[test]
fn a_rollup_copies_in_pack_deltas_and_unreachable_objects_without_walking() {
    if !git_available() {
        eprintln!("skipping rollup delta test: git unavailable");
        return;
    }
    let scan = tempfile::tempdir().unwrap();
    let repo = create_repo(scan.path(), ObjectFormat::SHA1, "did:plc:nautilus");
    set_ref(
        &repo,
        "refs/heads/main",
        chain(&repo, EMPTY_TREE_SHA1, 0..2, None),
    );
    run_repo(&repo, now(), &options()).unwrap();

    let git_dir = repo.git().git_dir();
    let run_git = |args: &[&str], stdin: &str| {
        let mut child = knot_fixtures::command(git_dir)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let pack_dir = git_dir.join("objects/pack");
    let pack_prefix = pack_dir.join("pack");
    let pack_similar_blobs = |seed: usize| -> Vec<Oid> {
        let oids: Vec<String> = (0..4)
            .map(|variant| {
                let lines: String = (0..200)
                    .map(|line| format!("line {line} of a large blob, variant {variant}\n"))
                    .collect();
                run_git(
                    &["hash-object", "-w", "--stdin"],
                    &format!("{seed}\n{lines}"),
                )
                .trim()
                .to_string()
            })
            .collect();
        run_git(
            &[
                "pack-objects",
                "-q",
                "--delta-base-offset",
                pack_prefix.to_str().unwrap(),
            ],
            &oids.join("\n"),
        );
        run_git(&["prune-packed", "-q"], "");
        oids.iter().map(|oid| Oid::from_hex(oid).unwrap()).collect()
    };
    let unreachable: Vec<Oid> = pack_similar_blobs(1)
        .into_iter()
        .chain(pack_similar_blobs(2))
        .collect();
    let reachable = reachable_objects(&repo);
    assert_eq!(idx_stems(&repo).len(), 3);

    let report = run_repo(&repo, now(), &options()).unwrap();
    assert!(
        !report.prune.ran,
        "a rollup between full repacks never prunes"
    );
    let stems = idx_stems(&repo);
    assert_eq!(stems.len(), 1, "every pack rolls into one");

    let idx = pack_dir.join(format!("{}.idx", stems.first().unwrap()));
    let listing = run_git(&["verify-pack", "-v", idx.to_str().unwrap()], "");
    let deltas = listing
        .lines()
        .filter(|line| line.split_whitespace().count() == 7)
        .count();
    assert!(deltas >= 4, "in-pack deltas are copied, not inflated");

    let reopened = Repo::open(git_dir).unwrap();
    assert!(
        unreachable.iter().all(|oid| reopened.contains(*oid)),
        "unreachable objects ride along until the next full repack"
    );
    assert!(reachable.is_subset(&reachable_objects(&reopened)));
}
