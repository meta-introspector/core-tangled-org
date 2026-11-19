#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoPath {
    Named { owner: String, name: String },
    Did(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteUrl {
    pub host: String,
    pub path: RepoPath,
    pub ssh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("`{0}` is not a git remote url")]
    NotAUrl(String),
    #[error("`{0}` has no repository path")]
    NoPath(String),
    #[error("`{0}` does not name a repository as owner/name or a repo did")]
    BadPath(String),
}

pub fn parse_remote_url(raw: &str) -> Result<RemoteUrl, ParseError> {
    let raw = raw.trim();
    let url =
        gix_url::parse(raw.as_bytes().into()).map_err(|_| ParseError::NotAUrl(raw.to_owned()))?;
    let ssh = match url.scheme {
        gix_url::Scheme::Ssh => true,
        gix_url::Scheme::Http | gix_url::Scheme::Https | gix_url::Scheme::Git => false,
        gix_url::Scheme::File | gix_url::Scheme::Ext(_) => {
            return Err(ParseError::NotAUrl(raw.to_owned()));
        }
    };
    let host = url
        .host()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| ParseError::NotAUrl(raw.to_owned()))?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    let path = String::from_utf8_lossy(&url.path);
    let path = repo_path(raw, &path)?;
    Ok(RemoteUrl { host, path, ssh })
}

fn repo_path(raw: &str, path: &str) -> Result<RepoPath, ParseError> {
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let clean = |segment: &str| segment.strip_suffix(".git").unwrap_or(segment).to_owned();
    match segments.as_slice() {
        [] => Err(ParseError::NoPath(raw.to_owned())),
        [only] if only.starts_with("did:") => Ok(RepoPath::Did(clean(only))),
        [owner, name] => {
            let owner = owner.strip_prefix('@').unwrap_or(owner);
            let name = clean(name);
            if owner.is_empty() || name.is_empty() {
                return Err(ParseError::BadPath(raw.to_owned()));
            }
            Ok(RepoPath::Named {
                owner: owner.to_owned(),
                name,
            })
        }
        _ => Err(ParseError::BadPath(raw.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(host: &str, owner: &str, name: &str) -> RemoteUrl {
        RemoteUrl {
            ssh: false,
            host: host.into(),
            path: RepoPath::Named {
                owner: owner.into(),
                name: name.into(),
            },
        }
    }

    #[test]
    fn scp_like() {
        assert_eq!(
            parse_remote_url("git@tangled.org:tangled.org/core").unwrap(),
            RemoteUrl {
                ssh: true,
                ..named("tangled.org", "tangled.org", "core")
            }
        );
        assert_eq!(
            parse_remote_url("git@tangled.org:oppi.li/jacquard.git").unwrap(),
            RemoteUrl {
                ssh: true,
                ..named("tangled.org", "oppi.li", "jacquard")
            }
        );
    }

    #[test]
    fn https_and_ssh() {
        assert_eq!(
            parse_remote_url("https://tangled.org/tomantas.tngl.sh/tangled-core").unwrap(),
            named("tangled.org", "tomantas.tngl.sh", "tangled-core")
        );
        assert_eq!(
            parse_remote_url("https://Tangled.org/@willdot.net/core/").unwrap(),
            named("tangled.org", "willdot.net", "core")
        );
        assert_eq!(
            parse_remote_url("ssh://git@tangled.org:2222/did:plc:abc/core.git").unwrap(),
            RemoteUrl {
                ssh: true,
                ..named("tangled.org", "did:plc:abc", "core")
            }
        );
    }

    #[test]
    fn knot_did_path() {
        assert_eq!(
            parse_remote_url("https://knot.example.com/did:plc:repo123").unwrap(),
            RemoteUrl {
                host: "knot.example.com".into(),
                path: RepoPath::Did("did:plc:repo123".into()),
                ssh: false,
            }
        );
    }

    #[test]
    fn rejects() {
        assert!(parse_remote_url("/local/path/repo").is_err());
        assert!(parse_remote_url("https://tangled.org/").is_err());
        assert!(parse_remote_url("https://tangled.org/a/b/c").is_err());
        assert!(parse_remote_url("file:///tmp/repo").is_err());
        assert!(parse_remote_url("../sibling").is_err());
    }

    #[test]
    fn edge_forms() {
        assert_eq!(
            parse_remote_url("ssh://git@[::1]:22/alice.tngl.sh/core")
                .unwrap()
                .host,
            "::1"
        );
        assert_eq!(
            parse_remote_url("git@tangled.org:did:plc:abc")
                .unwrap()
                .path,
            RepoPath::Did("did:plc:abc".into())
        );
        assert_eq!(
            parse_remote_url("https://user:secret@tangled.org:8443/a.tngl.sh/b").unwrap(),
            named("tangled.org", "a.tngl.sh", "b")
        );
    }
}
