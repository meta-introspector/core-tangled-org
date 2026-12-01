use crate::parse::{RemoteUrl, RepoPath, parse_remote_url};

pub const PRIORITY: [&str; 3] = ["upstream", "tangled", "origin"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub fetch: Option<String>,
    pub push: Option<String>,
    pub resolved: Option<Resolved>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    Base,
    Repo(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hosts {
    pub appviews: Vec<String>,
    pub knots: Vec<String>,
}

impl Default for Hosts {
    fn default() -> Self {
        Self {
            appviews: vec!["tangled.org".into(), "tangled.sh".into()],
            knots: Vec::new(),
        }
    }
}

impl Hosts {
    fn accepts(&self, url: &RemoteUrl) -> bool {
        let known = |list: &[String]| list.iter().any(|host| host.eq_ignore_ascii_case(&url.host));
        match url.path {
            RepoPath::Did(_) => true,
            RepoPath::Named { .. } => known(&self.appviews) || known(&self.knots),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub remote: String,
    pub url: RemoteUrl,
    pub resolved: Option<Resolved>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    None,
    One(Candidate),
    Ambiguous {
        chosen: Candidate,
        others: Vec<Candidate>,
    },
}

pub fn parse_git_remote_v(output: &str) -> Vec<Remote> {
    let mut remotes: Vec<Remote> = Vec::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let (Some(name), Some(url)) = (parts.next(), parts.next()) else {
            continue;
        };
        let kind = parts.next().unwrap_or("(fetch)");
        let index = match remotes.iter().position(|remote| remote.name == name) {
            Some(index) => index,
            None => {
                remotes.push(Remote {
                    name: name.to_owned(),
                    ..Remote::default()
                });
                remotes.len() - 1
            }
        };
        let remote = &mut remotes[index];
        match kind {
            "(push)" => remote.push = Some(url.to_owned()),
            _ => remote.fetch = Some(url.to_owned()),
        }
    }
    remotes
}

pub fn parse_jj_remote_list(output: &str) -> Vec<Remote> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            let url = parts.next()?;
            Some(Remote {
                name: name.to_owned(),
                fetch: Some(url.to_owned()),
                push: None,
                resolved: None,
            })
        })
        .collect()
}

pub fn parse_git_config_resolved(output: &str, remotes: &mut [Remote]) {
    for line in output.lines() {
        let Some((key, value)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let Some(name) = key
            .strip_prefix("remote.")
            .and_then(|rest| rest.strip_suffix(".tangled-resolved"))
        else {
            continue;
        };
        let value = value.trim();
        let resolved = match value {
            "" => continue,
            "base" => Resolved::Base,
            repo => Resolved::Repo(repo.to_owned()),
        };
        if let Some(remote) = remotes.iter_mut().find(|remote| remote.name == name) {
            remote.resolved = Some(resolved);
        }
    }
}

fn rank(name: &str) -> usize {
    PRIORITY
        .iter()
        .position(|preferred| *preferred == name)
        .unwrap_or(PRIORITY.len())
}

pub fn candidates<F>(remotes: &[Remote], hosts: &Hosts, mut ssh_host: F) -> Vec<Candidate>
where
    F: FnMut(&str) -> Option<String>,
{
    let mut found: Vec<Candidate> = remotes
        .iter()
        .filter_map(|remote| {
            let raw = remote.fetch.as_deref().or(remote.push.as_deref())?;
            let mut url = parse_remote_url(raw).ok()?;
            if url.ssh
                && let Some(real) = ssh_host(&url.host)
            {
                url.host = real.to_ascii_lowercase();
            }
            hosts.accepts(&url).then(|| Candidate {
                remote: remote.name.clone(),
                url,
                resolved: remote.resolved.clone(),
            })
        })
        .collect();
    found.sort_by(|one, other| {
        rank(&one.remote)
            .cmp(&rank(&other.remote))
            .then_with(|| one.remote.cmp(&other.remote))
    });
    found
}

pub fn select(mut found: Vec<Candidate>) -> Selection {
    if let Some(index) = found
        .iter()
        .position(|candidate| candidate.resolved.is_some())
    {
        return Selection::One(found.swap_remove(index));
    }
    if found.is_empty() {
        return Selection::None;
    }
    let chosen = found.remove(0);
    let others: Vec<Candidate> = found
        .into_iter()
        .filter(|candidate| candidate.url.path != chosen.url.path)
        .collect();
    if others.is_empty() {
        Selection::One(chosen)
    } else {
        Selection::Ambiguous { chosen, others }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REMOTE_V: &str = "\
altalogy\thttps://tangled.org/tomantas.tngl.sh/tangled-core (fetch)
altalogy\thttps://tangled.org/tomantas.tngl.sh/tangled-core (push)
github\thttps://github.com/example/core (fetch)
github\thttps://github.com/example/core (push)
origin\tgit@tangled.org:tangled.org/core (fetch)
origin\tgit@tangled.org:tangled.org/core (push)
";

    #[test]
    fn parses_remote_v() {
        let remotes = parse_git_remote_v(REMOTE_V);
        assert_eq!(remotes.len(), 3);
        assert_eq!(remotes[2].name, "origin");
        assert_eq!(
            remotes[2].push.as_deref(),
            Some("git@tangled.org:tangled.org/core")
        );
    }

    #[test]
    fn origin_beats_others_and_github_is_dropped() {
        let remotes = parse_git_remote_v(REMOTE_V);
        let found = candidates(&remotes, &Hosts::default(), |_: &str| None);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].remote, "origin");
        match select(found) {
            Selection::Ambiguous { chosen, others } => {
                assert_eq!(chosen.remote, "origin");
                assert_eq!(others[0].remote, "altalogy");
            }
            other => panic!("expected ambiguity, got {other:?}"),
        }
    }

    #[test]
    fn resolved_remote_wins() {
        let mut remotes = parse_git_remote_v(REMOTE_V);
        parse_git_config_resolved("remote.altalogy.tangled-resolved base\n", &mut remotes);
        let found = candidates(&remotes, &Hosts::default(), |_: &str| None);
        assert!(
            matches!(select(found), Selection::One(candidate) if candidate.remote == "altalogy")
        );
    }

    #[test]
    fn ssh_alias_is_resolved_before_host_filter() {
        let remotes = parse_jj_remote_list("origin git@tngl:oppi.li/core\n");
        let found = candidates(&remotes, &Hosts::default(), |host: &str| {
            (host == "tngl").then(|| "Tangled.org".to_owned())
        });
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].url.host, "tangled.org");
    }

    #[test]
    fn https_hosts_are_not_ssh_resolved() {
        let remotes = parse_jj_remote_list("origin https://tngl/oppi.li/core\n");
        let found = candidates(&remotes, &Hosts::default(), |_: &str| {
            Some("tangled.org".to_owned())
        });
        assert!(found.is_empty());
    }

    #[test]
    fn same_repo_twice_is_not_ambiguous() {
        let remotes = parse_jj_remote_list(
            "origin git@tangled.org:tangled.org/core\nupstream https://tangled.org/tangled.org/core\n",
        );
        let found = candidates(&remotes, &Hosts::default(), |_: &str| None);
        assert!(
            matches!(select(found), Selection::One(candidate) if candidate.remote == "upstream")
        );
    }
}
