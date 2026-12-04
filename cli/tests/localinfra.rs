//! End-to-end tests of the CLI against the localinfra stack.
//!
//! The tests run the `tangled` binary as four accounts of the stack, on the
//! seeded repository `alice/core`:
//!
//! | actor   | role on `core`                       |
//! |---------|--------------------------------------|
//! | alice   | owner                                |
//! | bob     | collaborator, so a maintainer        |
//! | charlie | third party, the author of new tickets |
//! | david   | third party                          |
//!
//! Start the stack (`nix run .#localinfra`), then run:
//!
//! ```sh
//! cargo test -p tangled --test localinfra -- --ignored
//! ```
//!
//! The secrets test also needs the spindle of `core`. The stack runs it with
//! `--profile spindle`. To use another spindle, set `TANGLED_SPINDLE_URL`.
//!
//! Each actor logs in once per run, with a password, into its own state
//! directory. Every ticket that a test opens is deleted by bob when the test
//! ends, also when it fails. The manifest test puts the old manifest back.
//!
//! Tests named `known_issue_*` assert what the stack should do but does not do
//! yet. They return early unless `TANGLED_E2E_KNOWN_ISSUES=1` is set.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use serde_json::Value;

const APPVIEW: &str = "https://bobbin.tngl.boltless.dev";
const WEB: &str = "https://web.tngl.boltless.dev";
const CORE: &str = "did:plc:2pt74ankjflp6tryyp7aloqe";
const BOB: &str = "did:plc:xbserj4jfuhzkbl3mszkvvrb";
const PASSWORD: &str = "password";
const BASE: &str = "654c8cfe28c36ed5ab49a6de9dee332d2e41a79c";
const HEAD: &str = "4a0de78658a52a12568619dc14c64f9556219fa8";
const NOT_A_COMMIT: &str = "0000000000000000000000000000000000000001";

struct Out {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Out {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", self.stdout))
    }

    fn rkey(&self) -> String {
        let uri = self.json()["uri"].as_str().unwrap().to_owned();
        uri.rsplit('/').next().unwrap().to_owned()
    }
}

struct Actor {
    name: &'static str,
    dir: PathBuf,
}

impl Actor {
    fn command_in(&self, repo: &str, args: &[&str]) -> Command {
        let cert = concat!(env!("CARGO_MANIFEST_DIR"), "/../localinfra/certs/root.crt");
        let mut command = Command::new(env!("CARGO_BIN_EXE_tangled"));
        command
            .args([
                "--appview",
                APPVIEW,
                "--web-url",
                WEB,
                "--no-pager",
                "--color",
                "never",
                "--config",
                "auth.storage=file",
                "-R",
                repo,
            ])
            .args(args)
            .env_remove("TANGLED_REPO")
            .env_remove("TANGLED_KNOT_URL")
            .env_remove("TANGLED_PDS_URL")
            .current_dir(&self.dir)
            .env("SSL_CERT_FILE", cert)
            .env("TANGLED_STATE_DIR", &self.dir)
            .env("TANGLED_CONFIG_DIR", &self.dir)
            .env("TANGLED_CACHE_DIR", &self.dir);
        command
    }

    /// Runs the CLI. The knot limits how fast one account writes, and the CLI
    /// does not retry by default, so a write that gets 429 runs again after a
    /// pause.
    fn run(&self, args: &[&str]) -> Out {
        self.run_in(CORE, args)
    }

    fn run_in(&self, repo: &str, args: &[&str]) -> Out {
        let mut attempt = 0;
        loop {
            let output = self.command_in(repo, args).output().unwrap();
            let out = Out {
                code: output.status.code(),
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            };
            attempt += 1;
            if attempt == 6 || !out.stderr.contains("429 Too Many Requests") {
                return out;
            }
            std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
        }
    }

    #[track_caller]
    fn ok(&self, args: &[&str]) -> Out {
        let out = self.run(args);
        assert_eq!(
            out.code,
            Some(0),
            "{} {args:?} failed:\n{}",
            self.name,
            out.stderr
        );
        out
    }

    #[track_caller]
    fn fails(&self, args: &[&str], expected: &[&str]) -> String {
        let out = self.run(args);
        assert_ne!(
            out.code,
            Some(0),
            "{} {args:?} should fail:\n{}",
            self.name,
            out.stdout
        );
        for part in expected {
            assert!(
                out.stderr.contains(part),
                "{} {args:?}: no {part:?} in:\n{}",
                self.name,
                out.stderr
            );
        }
        out.stderr
    }

    #[track_caller]
    fn forbidden(&self, args: &[&str]) -> String {
        self.fails(args, &["403 Forbidden"])
    }
}

struct Actors {
    alice: Actor,
    bob: Actor,
    charlie: Actor,
    david: Actor,
}

fn actors() -> &'static Actors {
    static ACTORS: OnceLock<Actors> = OnceLock::new();
    ACTORS.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let login = |name: &'static str| {
            let actor = Actor {
                name,
                dir: root.join(name),
            };
            std::fs::create_dir_all(&actor.dir).unwrap();
            let handle = format!("{name}.pds.tngl.boltless.dev");
            actor.ok(&[
                "auth",
                "login",
                "--password",
                PASSWORD,
                "--insecure-storage",
                &handle,
            ]);
            actor
        };
        Actors {
            alice: login("alice"),
            bob: login("bob"),
            charlie: login("charlie"),
            david: login("david"),
        }
    })
}

/// A ticket that bob deletes when the test ends.
struct Ticket {
    rkey: String,
    group: &'static str,
}

impl Ticket {
    fn issue(author: &Actor, title: &str) -> Self {
        let rkey = author
            .ok(&["issue", "create", "-t", title, "-b", "e2e", "--json"])
            .rkey();
        Self {
            rkey,
            group: "issue",
        }
    }

    fn pull(author: &Actor, title: &str) -> Self {
        let rkey = author
            .ok(&[
                "pull",
                "create",
                "-t",
                title,
                "--target",
                "master",
                "--base",
                BASE,
                "--head",
                HEAD,
                "--source-branch",
                "add-migrations",
                "--json",
            ])
            .rkey();
        Self {
            rkey,
            group: "pull",
        }
    }

    fn id(&self) -> &str {
        &self.rkey
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let _ = actors().bob.run(&[self.group, "delete", &self.rkey]);
    }
}

fn known_issues() -> bool {
    std::env::var_os("TANGLED_E2E_KNOWN_ISSUES").is_some()
}

fn ticket_json(actor: &Actor, group: &str, id: &str) -> Value {
    actor
        .ok(&[group, "view", id, "-F", "json", "--comments"])
        .json()
}

// The manifest of the repository.

struct Manifest(Value);

impl Drop for Manifest {
    fn drop(&mut self) {
        let field = |name: &str| self.0[name].as_str().map(str::to_owned);
        let mut args: Vec<String> = vec!["repo".into(), "edit".into()];
        match field("description") {
            Some(description) => args.extend(["--description".into(), description]),
            None => args.push("--no-description".into()),
        }
        match field("website") {
            Some(website) => args.extend(["--website".into(), website]),
            None => args.push("--no-website".into()),
        }
        match field("spindle") {
            Some(spindle) => args.extend(["--spindle".into(), spindle]),
            None => args.push("--no-spindle".into()),
        }
        let topics: Vec<String> = self.0["topics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|topic| topic.as_str().map(str::to_owned))
            .collect();
        if topics.is_empty() {
            args.push("--no-topics".into());
        }
        for topic in topics {
            args.extend(["--topic".into(), topic]);
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let _ = actors().alice.run(&args);
    }
}

fn manifest(actor: &Actor) -> Value {
    actor.ok(&["repo", "view", "-F", "json"]).json()
}

#[test]
#[ignore = "needs the localinfra stack"]
fn the_owner_edits_the_manifest_and_everyone_sees_it_at_once() {
    let Actors {
        alice,
        bob,
        charlie,
        ..
    } = actors();
    let _restore = Manifest(manifest(alice));
    let before = manifest(charlie);

    alice.ok(&[
        "repo",
        "edit",
        "--description",
        "e2e description",
        "--website",
        "https://e2e.example.test",
        "--topic",
        "e2e",
        "--topic",
        "cli",
    ]);

    for actor in [alice, charlie] {
        let after = manifest(actor);
        assert_eq!(after["description"], "e2e description", "{}", actor.name);
        assert_eq!(after["website"], "https://e2e.example.test/");
        assert_eq!(after["topics"], serde_json::json!(["e2e", "cli"]));
        assert_eq!(after["spindle"], before["spindle"]);
    }
    let text = charlie.ok(&["repo", "view"]).stdout;
    assert!(text.contains("e2e description"), "{text}");
    assert!(
        text.contains("website  https://e2e.example.test/"),
        "{text}"
    );
    assert!(text.contains("topics   e2e, cli"), "{text}");

    alice.ok(&[
        "repo",
        "edit",
        "--add-topic",
        "more",
        "--remove-topic",
        "cli",
    ]);
    assert_eq!(
        manifest(charlie)["topics"],
        serde_json::json!(["e2e", "more"])
    );

    alice.ok(&["repo", "edit", "--no-website", "--no-topics"]);
    let cleared = manifest(charlie);
    assert!(cleared["website"].is_null(), "{cleared}");
    assert_eq!(cleared["topics"], serde_json::json!([]));

    alice.fails(
        &["repo", "edit", "--description", "e2e description"],
        &["already has these settings"],
    );
    if let Some(spindle) = before["spindle"].as_str() {
        let host = spindle.trim_start_matches("did:web:");
        alice.fails(
            &["repo", "edit", "--spindle", &format!("https://{host}")],
            &["already has these settings"],
        );
        alice.ok(&["repo", "edit", "--no-spindle"]);
        assert!(manifest(charlie)["spindle"].is_null());
        alice.ok(&["repo", "edit", "--spindle", spindle]);
        assert_eq!(manifest(charlie)["spindle"], spindle);
    }

    for actor in [bob, charlie] {
        let stderr = actor.forbidden(&["repo", "edit", "--description", "not mine"]);
        assert!(stderr.contains("only the owner"), "{stderr}");
    }
    alice.fails(&["repo", "edit", "--website", "not a url"], &["unusable"]);
    alice.fails(
        &["repo", "edit", "--topic", "a", "--remove-topic", "b"],
        &["cannot be used with"],
    );
    assert_eq!(manifest(charlie)["description"], "e2e description");
}

#[test]
#[ignore = "needs the localinfra stack"]
fn the_owner_creates_and_deletes_a_repository() {
    let Actors { alice, charlie, .. } = actors();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let name = format!("e2e-{stamp}");

    let created = alice
        .ok(&[
            "repo",
            "create",
            &name,
            "--knot",
            "knot2.tngl.boltless.dev",
            "--description",
            "made by the cli",
            "--topic",
            "e2e",
            "--default-branch",
            "trunk",
            "--json",
        ])
        .json();
    assert_eq!(created["name"], name.as_str());
    let did = created["did"].as_str().unwrap().to_owned();
    alice.fails(
        &[
            "repo",
            "create",
            &name.to_uppercase(),
            "--knot",
            "knot2.tngl.boltless.dev",
        ],
        &["already exists"],
    );

    let mut view = alice.run_in(&did, &["repo", "view", "-F", "json"]);
    for _ in 0..30 {
        if view.code == Some(0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        view = alice.run_in(&did, &["repo", "view", "-F", "json"]);
    }
    assert_eq!(view.code, Some(0), "{}", view.stderr);
    let view = view.json();
    assert_eq!(view["name"], name.as_str());
    assert_eq!(view["description"], "made by the cli");
    assert_eq!(view["topics"], serde_json::json!(["e2e"]));

    let unconfirmed = alice.run_in(&did, &["repo", "delete"]);
    assert_ne!(unconfirmed.code, Some(0));
    assert!(
        unconfirmed.stderr.contains("pass --yes"),
        "{}",
        unconfirmed.stderr
    );
    let stranger = charlie.run_in(&did, &["repo", "delete", "--yes"]);
    assert_ne!(stranger.code, Some(0));
    assert!(
        stranger.stderr.contains("403 Forbidden"),
        "{}",
        stranger.stderr
    );

    let deleted = alice.run_in(&did, &["repo", "delete", "--yes", "--json"]);
    assert_eq!(deleted.code, Some(0), "{}", deleted.stderr);
    assert_eq!(deleted.json()["deleted"], true);
}

// Pushes over HTTPS.

const CERT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../localinfra/certs/root.crt");
const KNOT: &str = "knot2.tngl.boltless.dev";

struct Repo(String);

impl Drop for Repo {
    fn drop(&mut self) {
        actors().alice.run_in(&self.0, &["repo", "delete", "--yes"]);
    }
}

impl From<std::process::Output> for Out {
    fn from(output: std::process::Output) -> Self {
        Self {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

struct Checkout {
    dir: tempfile::TempDir,
    global: tempfile::NamedTempFile,
}

impl Checkout {
    fn new(remote: &str) -> Self {
        let checkout = Self {
            dir: tempfile::tempdir().unwrap(),
            global: tempfile::NamedTempFile::new().unwrap(),
        };
        let empty = tempfile::tempdir().unwrap();
        checkout.ok(empty.path(), &["init", "--object-format=sha256", "."]);
        checkout.ok(empty.path(), &["remote", "add", "origin", remote]);
        checkout
    }

    fn git(&self, state: &std::path::Path, args: &[&str]) -> Out {
        let bin = std::path::Path::new(env!("CARGO_BIN_EXE_tangled"))
            .parent()
            .unwrap();
        let path = std::env::join_paths(std::iter::once(bin.to_path_buf()).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))
        .unwrap();
        Command::new("git")
            .args(args)
            .current_dir(self.dir.path())
            .env("PATH", path)
            .env("GIT_CONFIG_GLOBAL", self.global.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_SSL_CAINFO", CERT)
            .env("SSL_CERT_FILE", CERT)
            .env("TANGLED_APPVIEW", APPVIEW)
            .env("TANGLED_WEB", WEB)
            .env("TANGLED_STATE_DIR", state)
            .env("TANGLED_CONFIG_DIR", state)
            .env("TANGLED_CACHE_DIR", state)
            .output()
            .unwrap()
            .into()
    }

    #[track_caller]
    fn ok(&self, state: &std::path::Path, args: &[&str]) -> Out {
        let out = self.git(state, args);
        assert_eq!(out.code, Some(0), "git {args:?} failed:\n{}", out.stderr);
        out
    }

    fn commit(&self) {
        let empty = tempfile::tempdir().unwrap();
        self.ok(
            empty.path(),
            &[
                "-c",
                "user.name=e2e",
                "-c",
                "user.email=e2e@tngl.boltless.dev",
                "commit",
                "--allow-empty",
                "-m",
                "push over https",
            ],
        );
    }

    fn helpers(&self) -> Vec<String> {
        let empty = tempfile::tempdir().unwrap();
        let key = format!("credential.https://{KNOT}.helper");
        self.ok(empty.path(), &["config", "--local", "--get-all", &key])
            .stdout
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn setup_git(&self, actor: &Actor, repo: &str) -> Out {
        actor
            .command_in(repo, &["auth", "setup-git"])
            .current_dir(self.dir.path())
            .env("GIT_CONFIG_GLOBAL", self.global.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
            .into()
    }
}

#[test]
#[ignore = "needs the localinfra stack"]
fn git_pushes_over_https_with_the_credential_helper() {
    let Actors { alice, charlie, .. } = actors();
    let name = format!("push-{}", stamp());
    let created = alice
        .ok(&["repo", "create", &name, "--knot", KNOT, "--json"])
        .json();
    let repo = Repo(created["did"].as_str().unwrap().to_owned());
    let web_url = format!("{WEB}/alice.pds.tngl.boltless.dev/{name}");

    let checkout = Checkout::new(&web_url);
    let nobody = tempfile::tempdir().unwrap();
    for _ in 0..60 {
        if checkout.git(nobody.path(), &["ls-remote", "origin"]).code == Some(0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }

    checkout.commit();
    let unset = checkout.git(&alice.dir, &["push", "origin", "HEAD:refs/heads/main"]);
    assert_ne!(unset.code, Some(0));
    assert!(
        unset.stderr.contains("could not read Username"),
        "{}",
        unset.stderr
    );

    let setup = checkout.setup_git(alice, &repo.0);
    assert_eq!(setup.code, Some(0), "{}", setup.stderr);
    assert!(setup.stdout.contains(KNOT), "{}", setup.stdout);
    let helpers = checkout.helpers();
    assert_eq!(helpers.len(), 2, "{helpers:?}");
    assert_eq!(helpers[0], "");
    assert_eq!(helpers[1], "!tangled git credential");
    checkout.setup_git(alice, &repo.0);
    assert_eq!(checkout.helpers(), helpers);
    let global = std::fs::read_to_string(checkout.global.path()).unwrap();
    assert!(!global.contains("credential"), "{global}");

    checkout.ok(&alice.dir, &["push", "origin", "HEAD:refs/heads/main"]);
    checkout.commit();
    let knot_url = format!("https://{KNOT}/{}", repo.0);
    checkout.ok(&alice.dir, &["push", &knot_url, "HEAD:refs/heads/main"]);

    checkout.commit();
    let stranger = checkout.git(&charlie.dir, &["push", "origin", "HEAD:refs/heads/main"]);
    assert_ne!(stranger.code, Some(0));
    assert!(stranger.stderr.contains("403"), "{}", stranger.stderr);

    let logged_out = checkout.git(nobody.path(), &["push", "origin", "HEAD:refs/heads/main"]);
    assert_ne!(logged_out.code, Some(0));
    for part in ["not logged in", "told us to quit"] {
        assert!(logged_out.stderr.contains(part), "{}", logged_out.stderr);
    }

    let ci = Actor {
        name: "ci",
        dir: tempfile::tempdir().unwrap().keep(),
    };
    ci.ok(&[
        "auth",
        "login",
        "--password",
        PASSWORD,
        "--insecure-storage",
        "alice.pds.tngl.boltless.dev",
    ]);
    checkout.ok(&ci.dir, &["push", "origin", "HEAD:refs/heads/main"]);

    let head = checkout.ok(nobody.path(), &["rev-parse", "HEAD"]).stdout;
    let remote = checkout.ok(nobody.path(), &["ls-remote", "origin", "refs/heads/main"]);
    assert!(remote.stdout.starts_with(head.trim()), "{}", remote.stdout);
}

fn collaborators(actor: &Actor, repo: &str) -> Vec<String> {
    let listed = actor
        .run_in(repo, &["repo", "collaborator", "list", "-F", "json"])
        .json();
    listed
        .as_array()
        .unwrap()
        .iter()
        .map(|collaborator| collaborator["subject"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[ignore = "needs the localinfra stack"]
fn bob_is_listed_as_a_collaborator_of_core() {
    let Actors { david, .. } = actors();
    assert!(collaborators(david, CORE).contains(&BOB.to_owned()));
    let rows = david.ok(&["repo", "collab", "ls"]).stdout;
    assert!(rows.contains("bob.pds.tngl.boltless.dev"), "{rows}");
}

#[test]
#[ignore = "needs the localinfra stack"]
fn the_owner_adds_and_removes_a_collaborator_who_can_push_in_between() {
    let Actors { alice, charlie, .. } = actors();
    let charlie_handle = "charlie.pds.tngl.boltless.dev";
    let name = format!("collab-{}", stamp());
    let created = alice
        .ok(&["repo", "create", &name, "--knot", KNOT, "--json"])
        .json();
    let repo = Repo(created["did"].as_str().unwrap().to_owned());
    let checkout = Checkout::new(&format!("https://{KNOT}/{}", repo.0));
    let nobody = tempfile::tempdir().unwrap();
    for _ in 0..60 {
        if checkout.git(nobody.path(), &["ls-remote", "origin"]).code == Some(0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    for _ in 0..60 {
        if alice.run_in(&repo.0, &["repo", "view", "-F", "json"]).code == Some(0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let setup = checkout.setup_git(alice, &repo.0);
    assert_eq!(setup.code, Some(0), "{}", setup.stderr);
    checkout.commit();
    checkout.ok(&alice.dir, &["push", "origin", "HEAD:refs/heads/main"]);

    checkout.commit();
    let stranger = checkout.git(&charlie.dir, &["push", "origin", "HEAD:refs/heads/main"]);
    assert!(stranger.stderr.contains("403"), "{}", stranger.stderr);
    assert!(collaborators(alice, &repo.0).is_empty());
    let empty = alice.run_in(&repo.0, &["repo", "collaborator", "list"]);
    assert!(
        empty.stderr.contains("has no collaborators"),
        "{}",
        empty.stderr
    );

    let refused = charlie.run_in(&repo.0, &["repo", "collaborator", "add", charlie_handle]);
    assert_ne!(refused.code, Some(0));
    assert!(
        refused.stderr.contains("only the owner"),
        "{}",
        refused.stderr
    );
    let owner = alice.run_in(
        &repo.0,
        &["repo", "collaborator", "add", "alice.pds.tngl.boltless.dev"],
    );
    assert_ne!(owner.code, Some(0));
    assert!(
        owner.stderr.contains("can push already"),
        "{}",
        owner.stderr
    );

    let added = alice.run_in(
        &repo.0,
        &["repo", "collaborator", "add", charlie_handle, "--json"],
    );
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    assert_eq!(added.json()["added"], true);
    let charlie_did = added.json()["did"].as_str().unwrap().to_owned();
    assert_eq!(
        collaborators(alice, &repo.0),
        std::slice::from_ref(&charlie_did)
    );
    checkout.ok(&charlie.dir, &["push", "origin", "HEAD:refs/heads/main"]);

    let refused = charlie.run_in(&repo.0, &["repo", "collaborator", "rm", charlie_handle]);
    assert!(
        refused.stderr.contains("only the owner"),
        "{}",
        refused.stderr
    );
    let removed = alice.run_in(
        &repo.0,
        &["repo", "collaborator", "remove", &charlie_did, "--json"],
    );
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    assert_eq!(removed.json()["removed"], true);
    assert!(collaborators(alice, &repo.0).is_empty());
    checkout.commit();
    let gone = checkout.git(&charlie.dir, &["push", "origin", "HEAD:refs/heads/main"]);
    assert!(gone.stderr.contains("403"), "{}", gone.stderr);
    let again = alice.run_in(&repo.0, &["repo", "collaborator", "rm", charlie_handle]);
    assert!(
        again.stderr.contains("is not a collaborator"),
        "{}",
        again.stderr
    );
}

// Artifacts.

const TAG: &str = "v1.16.0-alpha";
const TAG_COMMIT: &str = "c5406c96b38abf3be5e4e515124d7492ede2e8ce";

struct Artifact(String);

impl Drop for Artifact {
    fn drop(&mut self) {
        let _ = actors().alice.run(&["artifact", "delete", &self.0]);
    }
}

fn tag_artifacts(actor: &Actor) -> Vec<Value> {
    actor
        .ok(&["artifact", "list", "--tag", TAG, "-F", "json", "-L", "100"])
        .json()
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn names(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| item["value"]["name"].as_str().map(str::to_owned))
        .collect()
}

#[track_caller]
fn settled(actor: &Actor, ready: impl Fn(&[String]) -> bool) -> Vec<Value> {
    let mut items = tag_artifacts(actor);
    for _ in 0..40 {
        if ready(&names(&items)) {
            return items;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        items = tag_artifacts(actor);
    }
    panic!("the artifacts of {TAG} did not settle: {:?}", names(&items));
}

fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

#[test]
#[ignore = "needs the localinfra stack"]
fn artifact_commands_refuse_bad_input() {
    let Actors { alice, david, .. } = actors();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("refused.txt");
    std::fs::write(&file, "never uploaded\n").unwrap();
    let file = file.to_string_lossy().into_owned();
    let missing = dir
        .path()
        .join("missing.txt")
        .to_string_lossy()
        .into_owned();

    let out = alice.run(&["artifact", "upload", &file]);
    assert_eq!(out.code, Some(2), "{}", out.stderr);
    assert!(out.stderr.contains("--tag <TAG>"), "{}", out.stderr);
    alice.fails(
        &["artifact", "upload", "--tag", "no-such-tag", &file],
        &["`no-such-tag` is not a tag of"],
    );
    alice.fails(
        &[
            "artifact", "upload", "--tag", TAG, &file, &file, "--name", "x",
        ],
        &["--name works with one file only"],
    );
    alice.fails(
        &["artifact", "upload", "--tag", TAG, &missing],
        &["reading", "missing.txt"],
    );
    david.fails(
        &["artifact", "list", "--tag", "no-such-tag"],
        &["`no-such-tag` is not a tag of"],
    );
    alice.fails(
        &["artifact", "delete", "--tag", TAG, "no-such-file"],
        &["has no artifact `no-such-file`"],
    );
    alice.fails(
        &["artifact", "delete", "--tag", "no-such-tag", "x"],
        &["`no-such-tag` is not a tag of"],
    );
    alice.fails(
        &["artifact", "delete", "a/b"],
        &["`a/b` is not the id of an artifact"],
    );
    alice.fails(
        &[
            "artifact",
            "delete",
            &format!("at://{CORE}/org.tangled.track.ticket/3mzcmrxt3wqeh"),
        ],
        &["is not the AT URI of an artifact"],
    );
    alice.fails(
        &[
            "artifact",
            "delete",
            "https://tangled.org/alice/core/issues/1",
        ],
        &["is not an artifact; give its record key"],
    );
}

#[test]
#[ignore = "needs the localinfra stack"]
fn artifacts_are_uploaded_listed_and_deleted_on_a_tag() {
    let Actors {
        alice,
        charlie,
        david,
        ..
    } = actors();
    let stamp = stamp();
    let dir = tempfile::tempdir().unwrap();
    let notes = format!("e2e-{stamp}-notes.txt");
    let build = format!("e2e-{stamp}-build.bin");
    let renamed = format!("e2e-{stamp}-renamed.txt");
    std::fs::write(dir.path().join(&notes), "release notes\n").unwrap();
    std::fs::write(dir.path().join(&build), vec![7_u8; 3000]).unwrap();
    let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();

    charlie.forbidden(&["artifact", "upload", "--tag", TAG, &path(&notes)]);

    let both = alice.ok(&[
        "artifact",
        "upload",
        "--tag",
        TAG,
        &path(&notes),
        &path(&build),
    ]);
    let uris: Vec<String> = both
        .stdout
        .lines()
        .filter_map(|line| line.strip_prefix("uploaded "))
        .map(str::to_owned)
        .collect();
    assert_eq!(uris.len(), 2, "{}", both.stdout);
    let rkey = |uri: &str| uri.rsplit('/').next().unwrap().to_owned();
    let _notes_guard = Artifact(rkey(&uris[0]));
    let _build_guard = Artifact(rkey(&uris[1]));
    for name in [&notes, &build] {
        let link = format!("/core/tags/{TAG}/download/{name}");
        assert!(both.stdout.contains(&link), "{}", both.stdout);
    }

    let written = alice
        .ok(&[
            "artifact",
            "upload",
            "--tag",
            &format!("refs/tags/{TAG}"),
            &path(&notes),
            "--name",
            &renamed,
            "--json",
        ])
        .json();
    let renamed_guard = Artifact(rkey(written["uri"].as_str().unwrap()));
    assert_eq!(written["attestation"]["state"], "attested", "{written}");
    assert!(
        written["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/download/{renamed}")),
        "{written}"
    );

    let listed = settled(david, |names| {
        [&notes, &build, &renamed]
            .iter()
            .all(|name| names.contains(name))
    });
    for item in &listed {
        let name = item["value"]["name"].as_str().unwrap_or_default();
        if name.starts_with(&format!("e2e-{stamp}")) {
            assert_eq!(item["value"]["subject"]["oid"], TAG_COMMIT, "{item}");
        }
    }
    let sized = listed
        .iter()
        .find(|item| item["value"]["name"] == build.as_str())
        .unwrap();
    assert_eq!(sized["value"]["artifact"]["size"], 3000, "{sized}");

    let text = david.ok(&["artifact", "list", "--tag", TAG]).stdout;
    let row = text.lines().find(|line| line.contains(&build)).unwrap();
    assert!(row.contains(TAG) && row.contains("2.9 KiB"), "{text}");
    assert!(row.contains("alice.pds.tngl.boltless.dev"), "{text}");

    let markdown = david
        .ok(&["artifact", "list", "--tag", TAG, "-F", "markdown"])
        .stdout;
    assert!(
        markdown.starts_with("| id | name | tag | size | uploaded by | uploaded |"),
        "{markdown}"
    );
    assert!(
        markdown.contains(&format!("| {renamed} | {TAG} |")),
        "{markdown}"
    );

    let template = david
        .ok(&[
            "artifact",
            "list",
            "--tag",
            TAG,
            "-F",
            r#"name ++ " " ++ bytes ++ " " ++ commit.shortest(12) ++ "\n""#,
        ])
        .stdout;
    assert!(
        template.contains(&format!("{build} 3000 {}", &TAG_COMMIT[..12])),
        "{template}"
    );

    let newest = david
        .ok(&["artifact", "list", "--tag", TAG, "-L", "1", "-F", "json"])
        .json();
    assert_eq!(newest.as_array().unwrap().len(), 1, "{newest}");
    assert_eq!(newest[0]["value"]["name"], renamed.as_str(), "{newest}");
    let oldest = david
        .ok(&[
            "artifact", "list", "--tag", TAG, "--order", "oldest", "-F", "json",
        ])
        .json();
    let oldest = names(oldest.as_array().unwrap());
    let at = |name: &String| oldest.iter().position(|seen| seen == name).unwrap();
    assert!(at(&notes) < at(&renamed), "{oldest:?}");

    let all = david.ok(&["artifact", "list", "-L", "100"]).stdout;
    let row = all.lines().find(|line| line.contains(&renamed)).unwrap();
    assert!(row.contains(TAG), "{all}");

    let twin = Artifact(
        alice
            .ok(&[
                "artifact",
                "upload",
                "--tag",
                TAG,
                &path(&build),
                "--name",
                &renamed,
                "--json",
            ])
            .rkey(),
    );
    settled(david, |names| {
        names.iter().filter(|name| *name == &renamed).count() == 2
    });
    let ambiguous = alice.fails(
        &["artifact", "delete", "--tag", TAG, &renamed],
        &["has 2 artifacts named", "pass one of these"],
    );
    assert!(ambiguous.contains(&twin.0), "{ambiguous}");

    charlie.forbidden(&["artifact", "delete", &twin.0]);
    let deleted = alice
        .ok(&[
            "artifact",
            "delete",
            &format!("at://{CORE}/org.tangled.repo.artifact/{}", twin.0),
            "--json",
        ])
        .json();
    assert_eq!(deleted["deleted"], true, "{deleted}");
    alice.ok(&["artifact", "delete", "--tag", TAG, &renamed]);
    alice.ok(&["artifact", "delete", "--tag", TAG, &notes]);
    alice.ok(&["artifact", "delete", &rkey(&uris[1])]);
    alice.fails(
        &["artifact", "delete", &renamed_guard.0],
        &["was not found"],
    );
    settled(david, |names| {
        names
            .iter()
            .all(|name| !name.starts_with(&format!("e2e-{stamp}")))
    });
}

// Issues.

#[test]
#[ignore = "needs the localinfra stack"]
fn an_issue_is_edited_and_closed_by_its_author_and_the_maintainers() {
    let Actors {
        alice,
        bob,
        charlie,
        david,
    } = actors();
    let issue = Ticket::issue(charlie, "e2e issue lifecycle");
    let id = issue.id();

    let viewed = ticket_json(david, "issue", id);
    assert_eq!(viewed["value"]["title"]["text"], "e2e issue lifecycle");

    charlie.ok(&["issue", "edit", id, "-t", "edited by the author"]);
    bob.ok(&["issue", "edit", id, "-t", "edited by a collaborator"]);
    alice.ok(&["issue", "edit", id, "-b", "edited by the owner"]);
    david.forbidden(&["issue", "edit", id, "-t", "edited by a stranger"]);
    let edited = ticket_json(david, "issue", id);
    assert_eq!(edited["value"]["title"]["text"], "edited by a collaborator");
    assert_eq!(edited["value"]["body"]["text"], "edited by the owner");

    david.forbidden(&["issue", "close", id]);
    let closed = charlie.ok(&["issue", "close", id]);
    assert!(
        closed.stdout.starts_with("closed at://"),
        "{}",
        closed.stdout
    );
    charlie.fails(&["issue", "close", id], &["is already closed"]);
    david.forbidden(&["issue", "reopen", id]);
    let reopened = bob.ok(&["issue", "reopen", id]);
    assert!(
        reopened.stdout.starts_with("reopened at://"),
        "{}",
        reopened.stdout
    );
    alice.fails(&["issue", "reopen", id], &["is already open"]);
    alice.ok(&["issue", "close", id]);
    charlie.ok(&["issue", "reopen", id]);
    assert_eq!(ticket_json(david, "issue", id)["state"], "open");
}

#[test]
#[ignore = "needs the localinfra stack"]
fn only_a_collaborator_deletes_an_issue() {
    let Actors {
        alice,
        bob,
        charlie,
        david,
    } = actors();
    let first = Ticket::issue(charlie, "e2e issue to delete");
    let second = Ticket::issue(charlie, "e2e issue the owner deletes");

    for actor in [charlie, david] {
        let stderr = actor.forbidden(&["issue", "delete", first.id()]);
        assert!(stderr.contains("only a collaborator"), "{stderr}");
    }
    let deleted = bob.ok(&["issue", "delete", first.id()]);
    assert!(deleted.stdout.starts_with("deleted at://"));
    alice.ok(&["issue", "delete", second.id(), "--json"]);
    for id in [first.id(), second.id()] {
        david.fails(&["issue", "view", id], &["was not found"]);
        bob.fails(&["issue", "delete", id], &["was not found"]);
    }
}

#[test]
#[ignore = "needs the localinfra stack"]
fn issue_commands_refuse_bad_ids_and_pull_requests() {
    let Actors { alice, charlie, .. } = actors();
    let pull = Ticket::pull(charlie, "e2e pull request, not an issue");
    let id = pull.id();

    for args in [
        vec!["issue", "close", id],
        vec!["issue", "reopen", id],
        vec!["issue", "edit", id, "-t", "x"],
        vec!["issue", "delete", id],
    ] {
        alice.fails(&args, &["is a pull request, not an issue", "tangled pr"]);
    }
    let unchanged = ticket_json(alice, "pull", id);
    assert_eq!(
        unchanged["value"]["title"]["text"],
        "e2e pull request, not an issue"
    );
    assert_eq!(unchanged["state"], "open");
    let viewed = alice.ok(&["issue", "view", id]);
    assert!(
        viewed.stderr.contains("is a pull request"),
        "{}",
        viewed.stderr
    );

    alice.fails(&["issue", "view", "999999999"], &["was not found"]);
    alice.fails(&["issue", "close", "999999999"], &["was not found"]);
    alice.fails(&["issue", "view", "a/b"], &["is not the id of an issue"]);
    alice.fails(&["issue", "view", ".."], &["is not the id of an issue"]);
    alice.fails(
        &["issue", "view", "a-b_c.d:e~f"],
        &["org.tangled.track.ticket/a-b_c.d:e~f was not found"],
    );
    alice.fails(&["issue", "create", "-t", ""], &["title"]);
    alice.fails(&["issue", "create", "-t", "   "], &["title"]);
}

// Pull requests.

#[test]
#[ignore = "needs the localinfra stack"]
fn a_pull_request_is_opened_edited_closed_and_deleted() {
    let Actors {
        alice,
        bob,
        charlie,
        david,
    } = actors();
    let pull = Ticket::pull(charlie, "e2e pull lifecycle");
    let id = pull.id();

    let viewed = ticket_json(david, "pull", id);
    assert_eq!(viewed["value"]["targetBranch"], "master");
    let text = david.ok(&["pull", "view", id]).stdout;
    assert!(text.contains("target    master"), "{text}");
    assert!(text.contains("source    add-migrations"), "{text}");
    let listed = david.ok(&["pull", "list", "-F", "json", "-L", "50"]).json();
    assert!(
        listed.as_array().unwrap().iter().any(|item| item["uri"]
            .as_str()
            .is_some_and(|uri| uri.ends_with(&format!("/{id}")))),
        "{listed}"
    );

    charlie.ok(&["pull", "edit", id, "-b", "edited by the author"]);
    bob.ok(&["pull", "edit", id, "-t", "edited by a collaborator"]);
    alice.ok(&["pull", "edit", id, "-t", "edited by the owner"]);
    david.forbidden(&["pull", "edit", id, "-t", "edited by a stranger"]);

    david.forbidden(&["pull", "close", id]);
    charlie.ok(&["pull", "close", id]);
    charlie.fails(&["pull", "close", id], &["is already closed"]);
    let reopened = bob.ok(&["pull", "reopen", id]);
    assert!(reopened.stdout.starts_with("reopened at://"));

    david.forbidden(&["pull", "merge", id, "--manual"]);
    bob.ok(&["pull", "merge", id, "--manual"]);
    assert_eq!(ticket_json(david, "pull", id)["state"], "completed");
    alice.fails(&["pull", "merge", id, "--manual"], &["is already merged"]);
    alice.ok(&["pull", "reopen", id]);

    for actor in [charlie, david] {
        let stderr = actor.forbidden(&["pull", "delete", id]);
        assert!(stderr.contains("only a collaborator"), "{stderr}");
    }
    bob.ok(&["pull", "delete", id]);
    david.fails(&["pull", "view", id], &["was not found"]);
}

#[test]
#[ignore = "needs the localinfra stack"]
fn pull_request_commands_refuse_bad_input_and_issues() {
    let Actors {
        alice,
        bob,
        charlie,
        ..
    } = actors();
    let create = |title: &str, target: &str, base: &str, head: &str| {
        vec![
            "pull".to_owned(),
            "create".to_owned(),
            "-t".to_owned(),
            title.to_owned(),
            "--target".to_owned(),
            target.to_owned(),
            "--base".to_owned(),
            base.to_owned(),
            "--head".to_owned(),
            head.to_owned(),
        ]
    };

    charlie.fails(
        &strs(&create("e2e bad target", "no-such-branch", BASE, HEAD)),
        &["no-such-branch"],
    );
    charlie.fails(&strs(&create("", "master", BASE, HEAD)), &["title"]);
    charlie.fails(
        &strs(&create("e2e short sha", "master", "654c8cf", HEAD)),
        &["is not a commit in this checkout", "give its full hash"],
    );
    let mut labelled = create("e2e unknown label", "master", BASE, HEAD);
    labelled.extend(["--label".to_owned(), "no-such-label".to_owned()]);
    charlie.fails(&strs(&labelled), &["no-such-label"]);

    let title = "e2e head that is not a commit";
    charlie.fails(
        &strs(&create(title, "master", BASE, NOT_A_COMMIT)),
        &["isn't a commit in this repository"],
    );
    let left: Vec<Value> = alice
        .ok(&["pull", "list", "-s", "all", "-F", "json", "-L", "100"])
        .json()
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["value"]["title"]["text"] == title)
        .cloned()
        .collect();
    for item in &left {
        assert_ne!(
            item["state"], "open",
            "the failed pull request stays open: {item}"
        );
        let rkey = item["uri"].as_str().unwrap().rsplit('/').next().unwrap();
        bob.ok(&["pull", "delete", rkey]);
    }

    let issue = Ticket::issue(charlie, "e2e issue, not a pull request");
    for args in [
        vec!["pull", "close", issue.id()],
        vec!["pull", "edit", issue.id(), "-t", "x"],
        vec!["pull", "delete", issue.id()],
    ] {
        alice.fails(&args, &["is an issue, not a pull request", "tangled issue"]);
    }
    assert_eq!(ticket_json(alice, "issue", issue.id())["state"], "open");
}

fn strs(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

// Comments.

fn comment(actor: &Actor, args: &[&str]) -> String {
    let mut all = vec!["comment"];
    all.extend_from_slice(args);
    all.push("--json");
    actor.ok(&all).rkey()
}

fn comments_of(actor: &Actor, group: &str, id: &str) -> Vec<Value> {
    ticket_json(actor, group, id)["comments"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn find<'a>(comments: &'a [Value], rkey: &str) -> &'a Value {
    comments
        .iter()
        .find(|comment| {
            comment["uri"]
                .as_str()
                .is_some_and(|uri| uri.ends_with(&format!("/{rkey}")))
        })
        .unwrap_or_else(|| panic!("no comment {rkey} in {comments:?}"))
}

#[test]
#[ignore = "needs the localinfra stack"]
fn comments_are_pinned_unpinned_and_replied_to() {
    let Actors {
        alice,
        charlie,
        david,
        ..
    } = actors();
    let issue = Ticket::issue(charlie, "e2e comments on an issue");
    let pull = Ticket::pull(charlie, "e2e comments on a pull request");

    let top = comment(david, &["create", issue.id(), "-b", "top level"]);
    david.fails(
        &["comment", "create", issue.id(), "-b", "x", "--commit", HEAD],
        &["is an issue; --commit only works on a pull request"],
    );
    let pinned = comment(
        david,
        &["create", pull.id(), "-b", "pinned", "--commit", HEAD],
    );
    let reply = comment(charlie, &["reply", &top, "-b", "a reply"]);

    let on_issue = comments_of(alice, "issue", issue.id());
    assert!(find(&on_issue, &top).get("replyTo").is_none());
    assert!(
        find(&on_issue, &reply)["replyTo"]["uri"]
            .as_str()
            .unwrap()
            .ends_with(&top)
    );
    let on_pull = comments_of(alice, "pull", pull.id());
    assert_eq!(find(&on_pull, &pinned)["embed"]["commit"], HEAD);
    let text = alice.ok(&["issue", "view", issue.id(), "-c"]).stdout;
    assert!(
        text.contains("\n    charlie.pds.tngl.boltless.dev · "),
        "{text}"
    );
    assert!(text.contains(&reply), "{text}");
    let text = alice.ok(&["pull", "view", pull.id(), "-c"]).stdout;
    assert!(text.contains("pinned to 4a0de78"), "{text}");

    david.ok(&["comment", "edit", &pinned, "--commit", BASE]);
    assert_eq!(
        find(&comments_of(alice, "pull", pull.id()), &pinned)["embed"]["commit"],
        BASE
    );
    david.fails(
        &["comment", "edit", &pinned, "--reply-to", &top],
        &["take no replies", "pin the comment to the same commit"],
    );
    david.ok(&["comment", "edit", &pinned, "--unpin"]);
    assert!(
        find(&comments_of(alice, "pull", pull.id()), &pinned)
            .get("embed")
            .is_none()
    );
    david.fails(&["comment", "edit", &pinned, "--unpin"], &["is not pinned"]);

    david.fails(&["comment", "edit", &top, "--unpin"], &["is not pinned"]);
    david.fails(&["comment", "edit", &top, "--detach"], &["is not a reply"]);
    david.fails(
        &["comment", "edit", &top, "--commit", HEAD],
        &["is an issue; --commit only works on a pull request"],
    );
    charlie.fails(
        &["comment", "edit", &reply, "--commit", HEAD],
        &["is an issue; --commit only works on a pull request"],
    );
    david.fails(
        &["comment", "reply", &pinned, "-b", "a reply"],
        &["take no replies", "pin the comment to the same commit"],
    );
    charlie.fails(
        &["comment", "edit", &reply, "--reply-to", &reply],
        &["not a valid parent of the comment"],
    );
    let other = comment(david, &["create", issue.id(), "-b", "another top level"]);
    david.fails(
        &["comment", "edit", &top, "--reply-to", &other],
        &["because it has replies", "one level deep"],
    );
}

#[test]
#[ignore = "needs the localinfra stack"]
fn comment_commands_refuse_bad_ids() {
    let Actors { alice, charlie, .. } = actors();
    let issue = Ticket::issue(charlie, "e2e comment ids");
    let top = comment(charlie, &["create", issue.id(), "-b", "top level"]);
    let reply = comment(alice, &["reply", &top, "-b", "a reply"]);

    alice.fails(
        &["comment", "reply", &reply, "-b", "x"],
        &["because it is a reply", "replies are one level deep"],
    );
    alice.fails(
        &["comment", "reply", "3mzzzzzzzzzzz", "-b", "x"],
        &["no comment", "is a comment in this repository"],
    );
    alice.fails(
        &["comment", "reply", issue.id(), "-b", "x"],
        &["no comment", "is a comment in this repository"],
    );
    alice.fails(
        &["comment", "reply", "a/b", "-b", "x"],
        &["is not the id of a comment"],
    );
    alice.fails(
        &[
            "comment",
            "reply",
            &format!("at://{CORE}/org.tangled.track.ticket/{}", issue.id()),
            "-b",
            "x",
        ],
        &["is not the AT URI of a comment"],
    );
    alice.fails(
        &["comment", "edit", "3mzzzzzzzzzzz", "-b", "x"],
        &["was not found"],
    );
    alice.fails(
        &["comment", "create", &top, "-b", "x"],
        &["was not found", "tangled comment reply"],
    );
    alice.fails(
        &["comment", "create", issue.id(), "-b", "  "],
        &["comment body is empty"],
    );
    alice.fails(
        &["comment", "edit", &top],
        &["required arguments were not provided"],
    );
    alice.fails(
        &[
            "comment",
            "edit",
            &top,
            "--commit",
            HEAD,
            "--reply-to",
            &top,
        ],
        &["cannot be used with"],
    );

    let link = format!(
        "{WEB}/alice.pds.tngl.boltless.dev/core/issues/{}#comment-{top}",
        issue.id()
    );
    let replied = alice.ok(&["comment", "reply", &link, "-b", "by link"]);
    assert!(replied.stdout.contains("#comment-"), "{}", replied.stdout);
}

#[test]
#[ignore = "needs the localinfra stack"]
fn comments_are_edited_and_deleted_by_their_author_and_the_maintainers() {
    let Actors {
        alice,
        bob,
        charlie,
        david,
    } = actors();
    let issue = Ticket::issue(charlie, "e2e comment permissions");
    let theirs = comment(david, &["create", issue.id(), "-b", "by david"]);

    david.ok(&["comment", "edit", &theirs, "-b", "edited by the author"]);
    alice.ok(&["comment", "edit", &theirs, "-b", "edited by the owner"]);
    bob.ok(&["comment", "edit", &theirs, "-b", "edited by a collaborator"]);
    charlie.forbidden(&[
        "comment",
        "edit",
        &theirs,
        "-b",
        "edited by the ticket author",
    ]);
    assert_eq!(
        find(&comments_of(charlie, "issue", issue.id()), &theirs)["body"]["text"],
        "edited by a collaborator"
    );
    david.fails(
        &["comment", "edit", &theirs, "-b", "edited by a collaborator"],
        &["did not change"],
    );

    charlie.forbidden(&["comment", "delete", &theirs]);
    let deleted = bob.ok(&["comment", "delete", &theirs, "--json"]).json();
    assert_eq!(deleted["deleted"], true);
    assert!(comments_of(charlie, "issue", issue.id()).is_empty());
    bob.fails(&["comment", "delete", &theirs], &["was not found"]);
}

// Reactions.

#[test]
#[ignore = "needs the localinfra stack"]
fn reactions_on_tickets_and_comments() {
    let Actors {
        alice,
        charlie,
        david,
        ..
    } = actors();
    let issue = Ticket::issue(charlie, "e2e reactions");
    let pull = Ticket::pull(charlie, "e2e reactions on a pull request");
    let top = comment(charlie, &["create", issue.id(), "-b", "react to me"]);

    let rocket = david
        .ok(&["reaction", "create", "rocket", "--on", issue.id(), "--json"])
        .rkey();
    let again = david
        .ok(&["reaction", "create", "🚀", "--on", issue.id(), "--json"])
        .rkey();
    assert_eq!(rocket, again, "the same reaction twice is one record");
    let heart = david
        .ok(&["reaction", "create", "❤", "--on-comment", &top, "--json"])
        .rkey();
    let eyes = david
        .ok(&["reaction", "create", "eyes", "--on", pull.id(), "--json"])
        .rkey();
    let thumbs = charlie
        .ok(&[
            "reaction",
            "create",
            "thumbs_up",
            "--on",
            issue.id(),
            "--json",
        ])
        .rkey();
    assert_ne!(rocket, thumbs);

    david.fails(
        &["reaction", "create", "eyes", "--on", &top],
        &["was not found", "--on-comment"],
    );
    david.fails(
        &["reaction", "create", "eyes", "--on-comment", issue.id()],
        &["was not found", "--on"],
    );
    david.fails(
        &["reaction", "create", "🙂", "--on", issue.id()],
        &["use one of", "rocket"],
    );
    david.fails(&["reaction", "create", "rocket"], &["--on"]);

    charlie.forbidden(&["reaction", "delete", &rocket]);
    david.ok(&["reaction", "delete", &rocket]);
    david.fails(&["reaction", "delete", &rocket], &["was not found"]);
    alice.ok(&["reaction", "delete", &heart]);
    david.ok(&[
        "reaction",
        "delete",
        &format!("at://{CORE}/org.tangled.feed.reaction/{eyes}"),
    ]);
    charlie.ok(&["reaction", "delete", &thumbs, "--json"]);
    david.fails(
        &[
            "reaction",
            "delete",
            &format!("at://{CORE}/org.tangled.feed.comment/{top}"),
        ],
        &["is not the AT URI of a reaction"],
    );
    david.fails(
        &["reaction", "delete", "a/b"],
        &["is not the id of a reaction"],
    );
}

// Sessions.

#[test]
#[ignore = "needs the localinfra stack"]
fn writes_need_a_login() {
    let root = tempfile::tempdir().unwrap();
    let nobody = Actor {
        name: "nobody",
        dir: root.path().to_owned(),
    };
    for args in [
        vec!["issue", "create", "-t", "x"],
        vec!["comment", "create", "1", "-b", "x"],
        vec!["reaction", "create", "rocket", "--on", "1"],
        vec!["repo", "edit", "--description", "x"],
        vec![
            "artifact",
            "upload",
            "--tag",
            TAG,
            concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
        ],
        vec!["artifact", "delete", "3mzcmrxt3wqeh"],
    ] {
        nobody.fails(&args, &["not logged in", "tangled auth login"]);
    }
    let viewed = nobody.ok(&["repo", "view", "-F", "json"]).json();
    assert_eq!(viewed["did"], CORE);
    nobody.ok(&["artifact", "list", "--tag", TAG]);
}

// Secrets.

fn secret_keys(actor: &Actor) -> Vec<String> {
    let listed = actor.ok(&["secrets", "list", "-F", "json"]).json();
    listed
        .as_array()
        .unwrap()
        .iter()
        .map(|secret| secret["key"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[ignore = "needs the localinfra stack and its spindle"]
fn the_owner_and_the_collaborators_manage_the_secrets() {
    let Actors {
        alice,
        bob,
        charlie,
        ..
    } = actors();
    let key = format!("E2E_{}", std::process::id());
    let piped = alice
        .command_in(CORE, &["secrets", "add", &key])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write as _;
            child.stdin.take().unwrap().write_all(b"hunter2\n")?;
            child.wait()
        })
        .unwrap();
    assert!(piped.success());
    assert!(secret_keys(bob).contains(&key));

    alice.fails(
        &["secrets", "add", &key, "--value", "again"],
        &["SecretAlreadyExists", "delete it, then add it again"],
    );
    charlie.fails(&["secrets", "add", "E2E_CHARLIE", "--value", "x"], &[]);
    charlie.fails(&["secrets", "delete", &key], &[]);
    assert!(!secret_keys(bob).contains(&"E2E_CHARLIE".to_owned()));

    bob.ok(&["secrets", "delete", &key]);
    assert!(!secret_keys(alice).contains(&key));
    alice.fails(
        &["secrets", "delete", &key],
        &["SecretNotFound", "tangled secret list"],
    );
    alice.fails(
        &["secrets", "add", "1_BAD", "--value", "x"],
        &["not a digit first"],
    );
}

// Known issues of the stack: what should happen, but does not yet.

#[test]
#[ignore = "needs the localinfra stack"]
fn known_issue_the_author_of_a_pull_request_can_not_mark_it_merged() {
    if !known_issues() {
        return;
    }
    let charlie = &actors().charlie;
    let pull = Ticket::pull(charlie, "e2e author marks merged");
    charlie.forbidden(&["pull", "merge", pull.id(), "--manual"]);
}

#[test]
#[ignore = "needs the localinfra stack"]
fn known_issue_a_pin_must_name_a_commit_of_the_repository() {
    if !known_issues() {
        return;
    }
    let Actors { charlie, david, .. } = actors();
    let pull = Ticket::pull(charlie, "e2e pin to a foreign commit");
    david.fails(
        &[
            "comment",
            "create",
            pull.id(),
            "-b",
            "x",
            "--commit",
            NOT_A_COMMIT,
        ],
        &["commit"],
    );
}

#[test]
#[ignore = "needs the localinfra stack"]
fn known_issue_a_reply_can_be_detached() {
    if !known_issues() {
        return;
    }
    let Actors { alice, charlie, .. } = actors();
    let issue = Ticket::issue(charlie, "e2e detach a reply");
    let top = comment(charlie, &["create", issue.id(), "-b", "top"]);
    let reply = comment(alice, &["reply", &top, "-b", "reply"]);
    alice.ok(&["comment", "edit", &reply, "--detach"]);
    assert!(
        find(&comments_of(alice, "issue", issue.id()), &reply)
            .get("replyTo")
            .is_none()
    );
}

#[test]
#[ignore = "needs the localinfra stack"]
fn known_issue_the_author_of_an_issue_can_delete_it() {
    if !known_issues() {
        return;
    }
    let charlie = &actors().charlie;
    let issue = Ticket::issue(charlie, "e2e the author deletes");
    charlie.ok(&["issue", "delete", issue.id()]);
}

// Attachments.

fn files(actor: &Actor) {
    for (index, name) in ["a.png", "b.png", "c.png", "d.png", "e.png"]
        .iter()
        .enumerate()
    {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(format!("{name} {index} {:?}", std::time::SystemTime::now()).bytes());
        std::fs::write(actor.dir.join(name), png).unwrap();
    }
    std::fs::write(
        actor.dir.join("clip.mp4"),
        b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom",
    )
    .unwrap();
    std::fs::write(actor.dir.join("notes.txt"), "plain words").unwrap();
}

fn cids(written: &Out) -> Vec<String> {
    written.json()["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["cid"].as_str().unwrap().to_owned())
        .collect()
}

fn link(cid: &str) -> String {
    format!("https://tangled.org/blob/{CORE}/{cid}")
}

fn listed(body: &Value) -> Vec<String> {
    let mut all: Vec<String> = body["blobs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let blob = item.get("image").or_else(|| item.get("video")).unwrap();
            blob["ref"]["$link"].as_str().unwrap().to_owned()
        })
        .collect();
    all.sort();
    all
}

fn sorted(cids: &[&String]) -> Vec<String> {
    let mut all: Vec<String> = cids.iter().map(|cid| (*cid).clone()).collect();
    all.sort();
    all.dedup();
    all
}

fn comment_body(actor: &Actor, rkey: &str) -> Value {
    actor.ok(&["comment", "view", rkey, "-F", "json"]).json()["body"].clone()
}

#[test]
#[ignore = "needs the localinfra stack"]
fn attachments_go_where_the_body_shows_them_and_follow_edits() {
    let Actors { alice, david, .. } = actors();
    files(david);

    let body = "| state | shot |\n| --- | --- |\n| before | ![before](./a.png) |\n\n- step ![step](b.png)\n\n```\n![kept](a.png)\n```\n\n![clip](clip.mp4)";
    let created = david.ok(&[
        "issue",
        "create",
        "-t",
        "e2e attachments",
        "-b",
        body,
        "-a",
        "a.png",
        "-a",
        "b.png",
        "-a",
        "clip.mp4",
        "-a",
        "c.png",
        "--json",
    ]);
    let issue = Ticket {
        rkey: created.rkey(),
        group: "issue",
    };
    let [a, b, clip, c] = <[String; 4]>::try_from(cids(&created)).unwrap();
    let shown = &ticket_json(alice, "issue", issue.id())["value"]["body"];
    assert_eq!(
        shown["text"],
        format!(
            "| state | shot |\n| --- | --- |\n| before | ![before]({}) |\n\n- step ![step]({})\n\n```\n![kept](a.png)\n```\n\n<video src=\"{}\" controls></video>\n\n![c.png]({})",
            link(&a),
            link(&b),
            link(&clip),
            link(&c)
        )
    );
    assert_eq!(listed(shown), sorted(&[&a, &b, &clip, &c]));

    let text = shown["text"].as_str().unwrap();
    let edited = text
        .replace(&format!("![before]({})", link(&a)), "![before](d.png)")
        .replace(&format!("- step ![step]({})", link(&b)), "- step");
    let out = david.ok(&[
        "issue",
        "edit",
        issue.id(),
        "-b",
        &edited,
        "-a",
        "d.png",
        "--json",
    ]);
    let [d] = <[String; 1]>::try_from(cids(&out)).unwrap();
    let shown = &ticket_json(alice, "issue", issue.id())["value"]["body"];
    let text = shown["text"].as_str().unwrap();
    assert!(
        text.contains(&format!("| before | ![before]({}) |", link(&d))),
        "{text}"
    );
    assert!(
        !text.contains(&b) && !text.contains(&format!("({})", link(&a))),
        "{text}"
    );
    assert_eq!(listed(shown), sorted(&[&d, &clip, &c]));

    let out = david.ok(&["issue", "edit", issue.id(), "-a", "e.png", "--json"]);
    let [e] = <[String; 1]>::try_from(cids(&out)).unwrap();
    let shown = &ticket_json(alice, "issue", issue.id())["value"]["body"];
    assert!(
        shown["text"]
            .as_str()
            .unwrap()
            .ends_with(&format!("\n\n![e.png]({})", link(&e))),
        "{shown}"
    );
    assert_eq!(listed(shown), sorted(&[&d, &clip, &c, &e]));

    david.ok(&["issue", "edit", issue.id(), "-b", "no images"]);
    let shown = &ticket_json(alice, "issue", issue.id())["value"]["body"];
    assert_eq!(shown["text"], "no images");
    assert!(listed(shown).is_empty());

    david.fails(
        &[
            "comment",
            "create",
            issue.id(),
            "-b",
            "x",
            "-a",
            "a.png",
            "-a",
            "notes.txt",
        ],
        &["only images and mp4 videos can be attached"],
    );
    let top = comment(david, &["create", issue.id(), "-a", "a.png"]);
    assert_eq!(
        comment_body(alice, &top)["text"],
        format!("![a.png]({})", link(&a))
    );
    let reply = comment(
        david,
        &[
            "reply",
            &top,
            "-b",
            "1. first ![one](b.png)\n2. second",
            "-a",
            "b.png",
        ],
    );
    let shown = comment_body(alice, &reply);
    assert_eq!(
        shown["text"],
        format!("1. first ![one]({})\n2. second", link(&b))
    );
    assert_eq!(listed(&shown), std::slice::from_ref(&b));
    comment(david, &["edit", &reply, "-a", "c.png"]);
    let shown = comment_body(alice, &reply);
    assert!(
        shown["text"]
            .as_str()
            .unwrap()
            .ends_with(&format!("2. second\n\n![c.png]({})", link(&c))),
        "{shown}"
    );
    assert_eq!(listed(&shown), sorted(&[&b, &c]));
    comment(david, &["edit", &reply, "-b", "only text"]);
    assert!(listed(&comment_body(alice, &reply)).is_empty());

    let opened = david.ok(&[
        "pull",
        "create",
        "-t",
        "e2e attachments",
        "--target",
        "master",
        "--base",
        BASE,
        "--head",
        HEAD,
        "--source-branch",
        "add-migrations",
        "-b",
        "| before | after |\n| --- | --- |\n| ![](a.png) | ![](b.png) |",
        "-a",
        "a.png",
        "-a",
        "b.png",
        "--json",
    ]);
    let pull = Ticket {
        rkey: opened.rkey(),
        group: "pull",
    };
    let shown = &ticket_json(alice, "pull", pull.id())["value"]["body"];
    assert_eq!(
        shown["text"],
        format!(
            "| before | after |\n| --- | --- |\n| ![a.png]({}) | ![b.png]({}) |",
            link(&a),
            link(&b)
        )
    );
    let text = shown["text"].as_str().unwrap().replace(&link(&b), "e.png");
    david.ok(&["pull", "edit", pull.id(), "-b", &text, "-a", "e.png"]);
    let shown = &ticket_json(alice, "pull", pull.id())["value"]["body"];
    assert_eq!(
        shown["text"],
        format!(
            "| before | after |\n| --- | --- |\n| ![a.png]({}) | ![b.png]({}) |",
            link(&a),
            link(&e)
        )
    );
    assert_eq!(listed(shown), sorted(&[&a, &e]));
}
