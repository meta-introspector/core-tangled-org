use std::sync::Arc;

use itertools::Itertools as _;
use knot_types::RepoPath;

use crate::error::XrpcError;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CanonicalPath(Option<Arc<RepoPath>>);

impl CanonicalPath {
    pub(crate) fn new(path: &str) -> Result<Self, XrpcError> {
        let path = path
            .split('/')
            .filter(|part| !matches!(*part, "" | "."))
            .join("/");
        if path.is_empty() {
            return Ok(Self(None));
        }
        RepoPath::new(path)
            .map(|path| Self(Some(Arc::new(path))))
            .map_err(|_| XrpcError::InvalidRequest("path is not allowed in a repository".into()))
    }

    pub(crate) fn parent(&self) -> Self {
        Self(self.0.as_deref().and_then(RepoPath::parent).map(Arc::new))
    }

    pub(crate) fn as_str(&self) -> &str {
        self.0.as_deref().map_or("", RepoPath::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_relative_to_the_git_tree() {
        assert_eq!(CanonicalPath::new("//./").unwrap().as_str(), "");
        assert_eq!(CanonicalPath::new("/a//./..b/").unwrap().as_str(), "a/..b");
        assert!(CanonicalPath::new("a/../b").is_err());
        assert!(CanonicalPath::new("a\0b").is_err());
    }

    #[test]
    fn parents_stop_at_the_root() {
        let parent = |path: &str| CanonicalPath::new(path).unwrap().parent();
        assert_eq!(parent("a/b/c"), CanonicalPath::new("a/b").unwrap());
        assert_eq!(parent("a/b"), CanonicalPath::new("a").unwrap());
        assert_eq!(parent("a"), CanonicalPath::new("").unwrap());
        assert_eq!(parent(""), CanonicalPath::new("").unwrap());
    }
}
