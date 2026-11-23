use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

pub(crate) fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t");
    cmd
}

pub(crate) fn stdout(cmd: &mut Command, input: &[u8]) -> Vec<u8> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{cmd:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

pub(crate) fn text(cmd: &mut Command, input: &[u8]) -> String {
    String::from_utf8(stdout(cmd, input))
        .unwrap()
        .trim()
        .to_owned()
}

pub(crate) fn git_stdin(dir: &Path, args: &[&str], input: &[u8]) -> String {
    text(&mut command(dir, args), input)
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
    git_stdin(dir, args, b"")
}

pub(crate) fn write_commit_graph(work: &Path) -> gix::Repository {
    git(
        work,
        &[
            "-c",
            "commitGraph.changedPathsVersion=2",
            "commit-graph",
            "write",
            "--reachable",
            "--changed-paths",
        ],
    );
    let repo = gix::open(work).unwrap();
    assert!(
        repo.commit_graph()
            .unwrap()
            .bloom_filter_settings()
            .is_some()
    );
    repo
}

pub(crate) fn count_loose_objects(objects: &Path) -> usize {
    let mut n = 0;
    for shard in std::fs::read_dir(objects).unwrap() {
        let shard = shard.unwrap();
        let name = shard.file_name();
        if name == "info" || name == "pack" || !shard.file_type().unwrap().is_dir() {
            continue;
        }
        n += std::fs::read_dir(shard.path()).unwrap().count();
    }
    n
}
