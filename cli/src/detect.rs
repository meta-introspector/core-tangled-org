use std::collections::HashMap;
use std::process::{Command, Stdio};

use crate::ui::Hint as _;
use anyhow::Context as _;
use anyhow::{anyhow, bail};
use tangled_remote::{
    candidates, parse_git_config_resolved, parse_git_remote_v, parse_jj_remote_list,
};

const RESOLVED_PATTERN: &str = r"^remote\..*\.tangled-resolved$";

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn commit_of(rev: &str) -> Option<String> {
    let spec = format!("{rev}^{{commit}}");
    run("git", &["rev-parse", "--verify", "--quiet", &spec])
        .or_else(|| {
            let jj_rev = if rev == "HEAD" { "@-" } else { rev };
            run(
                "jj",
                &["log", "--no-graph", "-r", jj_rev, "-T", "commit_id"],
            )
        })
        .map(|out| out.trim().to_owned())
        .filter(|commit| !commit.is_empty() && commit.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

pub fn commit(rev: &str) -> anyhow::Result<tangled::ObjectId> {
    let rev = rev.trim();
    let full = matches!(rev.len(), 40 | 64) && rev.bytes().all(|byte| byte.is_ascii_hexdigit());
    let hex = if full {
        rev.to_ascii_lowercase()
    } else {
        commit_of(rev).ok_or_else(|| {
            anyhow!("`{rev}` is not a commit in this checkout")
                .hint("for a commit that is not in this checkout, give its full hash")
        })?
    };
    tangled::ObjectId::from_hex(hex.as_bytes()).with_context(|| format!("reading the commit {hex}"))
}

fn remotes() -> Vec<tangled_remote::Remote> {
    if let Some(listing) = run("git", &["remote", "-v"]) {
        let mut remotes = parse_git_remote_v(&listing);
        if let Some(config) = run("git", &["config", "--get-regexp", RESOLVED_PATTERN]) {
            parse_git_config_resolved(&config, &mut remotes);
        }
        if !remotes.is_empty() {
            return remotes;
        }
    }
    run("jj", &["git", "remote", "list"])
        .map(|listing| parse_jj_remote_list(&listing))
        .unwrap_or_default()
}

fn hostname_from_ssh_g(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let (key, value) = line.split_once(' ')?;
        (key == "hostname" && !value.trim().is_empty()).then(|| value.trim().to_owned())
    })
}

fn ssh_g(host: &str) -> Option<String> {
    let output = Command::new("ssh")
        .args(["-G", host])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    hostname_from_ssh_g(&String::from_utf8_lossy(&output.stdout))
}

fn russh(host: &str) -> Option<String> {
    russh_config::parse_home(host)
        .ok()
        .map(|config| config.host().to_owned())
}

pub fn ssh_hostname(host: &str) -> Option<String> {
    if host.is_empty() || host.starts_with('-') {
        return None;
    }
    ssh_g(host).or_else(|| russh(host))
}

fn hosts(web: &str) -> tangled_remote::Hosts {
    let mut hosts = tangled_remote::Hosts::default();
    let mut add = |host: &str| {
        let host = host.trim().to_ascii_lowercase();
        if !host.is_empty() && !hosts.appviews.contains(&host) {
            hosts.appviews.push(host);
        }
    };
    if let Some(host) = url::Url::parse(web)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
    {
        add(&host);
    }
    if let Ok(extra) = std::env::var("TANGLED_HOSTS") {
        extra.split(',').for_each(&mut add);
    }
    hosts
}

pub fn find_candidates(web: &str) -> Vec<tangled_remote::Candidate> {
    let mut seen: HashMap<String, Option<String>> = HashMap::new();
    candidates(&remotes(), &hosts(web), |host: &str| {
        seen.entry(host.to_owned())
            .or_insert_with(|| ssh_hostname(host))
            .clone()
    })
}

pub fn set_default(remote: &str) -> anyhow::Result<()> {
    clear_default()?;
    let key = format!("remote.{remote}.tangled-resolved");
    let status = Command::new("git")
        .args(["config", "--local", &key, "base"])
        .status()
        .context("running git config")?;
    if !status.success() {
        bail!("git config could not store the default remote");
    }
    Ok(())
}

pub fn clear_default() -> anyhow::Result<()> {
    let Some(config) = run("git", &["config", "--get-regexp", RESOLVED_PATTERN]) else {
        return Ok(());
    };
    for key in config
        .lines()
        .filter_map(|line| line.split_whitespace().next())
    {
        Command::new("git")
            .args(["config", "--local", "--unset-all", key])
            .status()
            .with_context(|| format!("unsetting {key}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_commits_need_no_checkout() {
        let sha = "AE47ABD582BB137CFBD234AB33332E4064EFC98D";
        assert_eq!(commit(sha).unwrap().to_string(), sha.to_ascii_lowercase());
    }

    #[test]
    fn reads_hostname_from_ssh_g() {
        let output = "user git\nhostname tangled.org\nport 22\n";
        assert_eq!(hostname_from_ssh_g(output).as_deref(), Some("tangled.org"));
        assert_eq!(hostname_from_ssh_g("user git\n"), None);
    }

    #[test]
    fn refuses_option_like_hosts() {
        assert_eq!(ssh_hostname("-oProxyCommand=touch /tmp/x"), None);
        assert_eq!(ssh_hostname(""), None);
    }
}
