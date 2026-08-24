use std::path::Path;

use knot_git::{Layout, RefUpdate, Repo};
use knot_postreceive::{Actor, Ci, OwnerLabel, PullLink, post_receive};
use knot_types::{
    AccountDid, AppviewEndpoint, BranchName, CiLogsAddr, Handle, Oid, OriginUrl, RefName, RepoDid,
    RepoRkey,
};

const DID: &str = "did:plc:limpet";
const COMMITTER: &str = "did:plc:nel";

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = knot_fixtures::command(cwd)
        .args(args)
        .output()
        .expect("git is available");
    assert!(
        output.status.success(),
        "git {args:?} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn commit_file(work: &Path, file: &str, contents: &str, message: &str) {
    let path = work.join(file);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, contents).unwrap();
    git(work, &["add", "-A"]);
    git(work, &["commit", "-q", "-m", message]);
}

struct World {
    _scan: tempfile::TempDir,
    _work: tempfile::TempDir,
    repo: Repo,
    work: std::path::PathBuf,
    bare: std::path::PathBuf,
}

fn world() -> World {
    let scan = tempfile::tempdir().unwrap();
    let layout = Layout::new(scan.path()).with_default_branch(BranchName::new("main").unwrap());
    let did = RepoDid::new(DID).unwrap();
    layout.create(&did).unwrap();
    let bare = layout.repo_path(&did).unwrap();

    let work_dir = tempfile::tempdir().unwrap();
    let work = work_dir.path().to_path_buf();
    git(&work, &["init", "-q", "-b", "main"]);
    let repo = layout.open(&did).unwrap();
    World {
        _scan: scan,
        _work: work_dir,
        repo,
        work,
        bare,
    }
}

fn push(world: &World, branch: &str) {
    git(
        &world.work,
        &["push", "-q", world.bare.to_str().unwrap(), branch],
    );
}

fn oid(world: &World, rev: &str) -> Oid {
    Oid::from_hex(&git(&world.work, &["rev-parse", rev])).unwrap()
}

fn actor() -> Actor {
    Actor {
        committer: AccountDid::new(COMMITTER).unwrap(),
        repo: RepoDid::new(DID).unwrap(),
    }
}

fn refname(name: &str) -> RefName {
    RefName::new(name).unwrap()
}

fn pull() -> PullLink {
    PullLink {
        appview: AppviewEndpoint::new("https://tangled.test").unwrap(),
        owner: OwnerLabel::Handle(Handle::new_owned("nel.pet").unwrap()),
        rkey: RepoRkey::new("anemone").unwrap(),
    }
}

fn compile(verbose: bool) -> Ci {
    Ci::Compile {
        logs: None,
        verbose,
    }
}

fn compile_with_logs(addr: &str) -> Ci {
    Ci::Compile {
        logs: Some(CiLogsAddr::new(addr).unwrap()),
        verbose: false,
    }
}

fn run(world: &World, applied: &[RefUpdate], ci: &Ci, pull: Option<&PullLink>) -> Vec<String> {
    let repo = Repo::open(&world.bare).unwrap();
    post_receive(
        &repo,
        &actor(),
        applied,
        ci,
        pull,
        &knot_messages::default_catalog().push,
    )
}

fn created(branch: &str, head: Oid) -> [RefUpdate; 1] {
    [RefUpdate::Create {
        name: refname(&format!("refs/heads/{branch}")),
        new: head,
    }]
}

fn create(world: &World, branch: &str) -> [RefUpdate; 1] {
    commit_file(&world.work, "a.txt", "one\n", "first");
    push(world, branch);
    created(branch, oid(world, "HEAD"))
}

fn create_feature(world: &World) -> Oid {
    commit_file(&world.work, "a.txt", "one\n", "first");
    push(world, "main");
    git(&world.work, &["checkout", "-q", "-b", "feature"]);
    commit_file(&world.work, "c.txt", "three\n", "feature work");
    push(world, "feature");
    oid(world, "HEAD")
}

#[test]
fn a_configured_logs_address_yields_an_ssh_command_for_compiled_workflows() {
    let world = world();
    commit_file(
        &world.work,
        ".tangled/workflows/ci.yml",
        "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: ['**']\n",
        "add ci",
    );
    push(&world, "main");
    let head = oid(&world, "HEAD");

    let applied = created("main", head);
    let messages = run(
        &world,
        &applied,
        &compile_with_logs("logs.oyster.cafe:3333"),
        None,
    );

    assert!(
        messages
            .iter()
            .any(|line| line.contains(&format!("ssh -t -p 3333 logs.oyster.cafe {DID} {head}"))),
        "{messages:?}"
    );
}

#[test]
fn a_push_without_workflows_yields_no_ssh_command_and_verbose_says_so() {
    let world = world();
    let applied = create(&world, "main");
    let messages = run(
        &world,
        &applied,
        &compile_with_logs("logs.oyster.cafe:3333"),
        None,
    );
    assert!(
        messages.iter().all(|line| !line.contains("ssh -t")),
        "{messages:?}"
    );

    let messages = run(&world, &applied, &compile(true), None);
    assert!(
        messages
            .iter()
            .any(|line| line == "no pipelines to compile"),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .all(|line| line != "pipeline compiled with no diagnostics"),
        "{messages:?}"
    );
}

#[test]
fn verbose_keeps_the_warning_that_explains_why_nothing_compiled() {
    let world = world();
    commit_file(
        &world.work,
        ".tangled/workflows/ci.yml",
        "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: [release]\n",
        "add ci",
    );
    push(&world, "main");
    let head = oid(&world, "HEAD");

    let messages = run(&world, &created("main", head), &compile(true), None);

    assert!(
        messages
            .iter()
            .any(|line| line.contains("workflow skipped")),
        "a workflow that misses the trigger still reports why: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|line| line == "no pipelines to compile"),
        "{messages:?}"
    );
}

fn ci_yaml(paths: &str) -> String {
    format!(
        "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: ['**']\n    paths: ['{paths}']\n"
    )
}

#[test]
fn a_push_wider_than_the_record_prints_the_ssh_command_only_on_a_listed_glob_hit() {
    let world = world();
    commit_file(
        &world.work,
        ".tangled/workflows/ci.yml",
        &ci_yaml("never/**"),
        "add ci",
    );
    (0..20_000).for_each(|index| {
        std::fs::write(world.work.join(format!("f{index}.txt")), "x\n").unwrap();
    });
    git(&world.work, &["add", "-A"]);
    git(&world.work, &["commit", "-q", "-m", "many"]);
    push(&world, "main");
    let unmatched = oid(&world, "HEAD");
    commit_file(
        &world.work,
        ".tangled/workflows/ci.yml",
        &ci_yaml("f1.txt"),
        "aim ci",
    );
    push(&world, "main");
    let matched = oid(&world, "HEAD");

    let messages = run(
        &world,
        &created("main", unmatched),
        &compile_with_logs("logs.oyster.cafe:3333"),
        None,
    );
    assert!(
        messages.iter().all(|line| !line.contains("ssh -t")),
        "spindle reads the same truncated listing, rules the globs out, \
         and skips this run: {messages:?}"
    );

    let messages = run(
        &world,
        &created("main", matched),
        &compile_with_logs("logs.oyster.cafe:3333"),
        None,
    );
    assert!(
        messages.iter().any(|line| line.contains("ssh -t -p 3333")),
        "spindle sees the same listed path and runs this workflow: {messages:?}"
    );
}

#[test]
fn a_new_non_default_branch_yields_a_pull_request_link() {
    let world = world();
    let head = create_feature(&world);

    let applied = created("feature", head);
    let messages = run(&world, &applied, &Ci::Skip, Some(&pull()));

    let link = messages
        .iter()
        .find(|line| line.contains("/pulls/new"))
        .expect("pull-request link is offered for new non-default branch");
    assert!(
        link.contains("https://tangled.test/nel.pet/anemone/pulls/new"),
        "{link}"
    );
    assert!(link.contains("sourceBranch=feature"), "{link}");
    assert!(link.contains("targetBranch=main"), "{link}");
    assert!(link.contains("source=branch"), "{link}");
}

#[test]
fn a_new_branch_with_an_origin_remote_yields_a_pull_request_link() {
    let world = world();
    world
        .repo
        .set_origin_url(&OriginUrl::new("https://oyster.cafe/did:plc:squid/anemone"))
        .unwrap();
    let head = create_feature(&world);

    let applied = created("feature", head);
    let messages = run(&world, &applied, &Ci::Skip, Some(&pull()));

    let link = messages
        .iter()
        .find(|line| line.contains("/pulls/new"))
        .expect("pull-request link is offered for a new branch on a fork with origin remote");

    assert!(
        link.contains("https://tangled.test/did:plc:squid/anemone/pulls/new"),
        "{link}"
    );
    assert!(link.contains("sourceBranch=feature"), "{link}");
    assert!(link.contains("targetBranch=main"), "{link}");
    assert!(link.contains("source=fork"), "{link}");
    assert!(link.contains("fork=did%3Aplc%3Alimpet"), "{link}");
}

#[test]
fn no_pull_request_link_for_default_existing_forked_or_rootless_branches() {
    type Case = (&'static str, fn(&World) -> [RefUpdate; 1]);
    let cases: &[Case] = &[
        ("push to the default branch", |w| create(w, "main")),
        ("update to an existing branch", |w| {
            commit_file(&w.work, "a.txt", "one\n", "first");
            push(w, "main");
            git(&w.work, &["checkout", "-q", "-b", "feature"]);
            commit_file(&w.work, "c.txt", "three\n", "feature");
            push(w, "feature");
            let old = oid(w, "HEAD");
            commit_file(&w.work, "d.txt", "four\n", "more feature");
            push(w, "feature");
            [RefUpdate::Update {
                name: refname("refs/heads/feature"),
                old,
                new: oid(w, "HEAD"),
            }]
        }),
        ("new branch with a file origin remote", |w| {
            let head = create_feature(w);
            w.repo
                .set_origin_url(&OriginUrl::new(
                    "file://git/repos/oyster.cafe/did:plc:squid/anemone",
                ))
                .unwrap();
            created("feature", head)
        }),
        ("new branch while the default branch is absent", |w| {
            commit_file(&w.work, "a.txt", "one\n", "first");
            git(&w.work, &["checkout", "-q", "-b", "feature"]);
            commit_file(&w.work, "c.txt", "three\n", "feature work");
            push(w, "feature");
            created("feature", oid(w, "HEAD"))
        }),
    ];
    cases.iter().for_each(|(label, build)| {
        let world = world();
        let applied = build(&world);
        let messages = run(&world, &applied, &Ci::Skip, Some(&pull()));
        assert!(
            messages.iter().all(|line| !line.contains("/pulls/new")),
            "{label} must offer no pull-request link: {messages:?}"
        );
    });
}

#[test]
fn verbose_ci_reports_a_clean_pipeline_and_quiet_ci_stays_silent() {
    let world = world();
    commit_file(
        &world.work,
        ".tangled/workflows/ci.yml",
        "engine: nixery.dev/x\nwhen:\n  - event: push\n    branch: ['**']\n",
        "add ci",
    );
    push(&world, "main");
    let head = oid(&world, "HEAD");
    let applied = created("main", head);

    let verbose = run(&world, &applied, &compile(true), None);
    assert!(
        verbose.iter().any(|line| line.contains("no diagnostics")),
        "verbose ci announces clean compile: {verbose:?}"
    );

    let quiet = run(&world, &applied, &compile(false), None);
    assert!(
        quiet.iter().all(|line| !line.contains("no diagnostics")),
        "quiet push says nothing about clean compile: {quiet:?}"
    );
}

#[test]
fn a_pipeline_compile_error_reaches_the_pusher_even_when_quiet() {
    let world = world();
    commit_file(
        &world.work,
        ".tangled/workflows/broken.yml",
        "engine: : not valid : yaml :\n  - [\n",
        "add broken ci",
    );
    push(&world, "main");
    let head = oid(&world, "HEAD");
    let applied = created("main", head);

    let messages = run(&world, &applied, &compile(false), None);
    assert!(
        messages.iter().any(|line| line.starts_with("error:")),
        "malformed workflow surfaces compile error to pusher: {messages:?}"
    );
}
