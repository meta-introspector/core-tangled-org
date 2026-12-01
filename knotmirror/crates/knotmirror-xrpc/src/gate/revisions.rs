use std::sync::OnceLock;

use gix::ObjectId;
use gix::revision::plumbing::Spec;
use knot_git::CommitOid;
use knot_types::Oid;

use super::Source;
use crate::error::XrpcError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CheckedCommit(ObjectId);

impl CheckedCommit {
    pub(crate) fn id(self) -> ObjectId {
        self.0
    }
}

pub(crate) type CheckedRange = (Option<CheckedCommit>, CheckedCommit);

struct PrivateTips {
    repo: knot_git::Repo,
    tips: OnceLock<Vec<Oid>>,
}

impl PrivateTips {
    // a public ref the request named proves its own tip, so most reads never list the refs
    fn visible(&self, commit: CommitOid, named: Option<&str>) -> Result<bool, XrpcError> {
        let named_tip = named
            .and_then(|spec| self.repo.public_ref_target(spec))
            .and_then(|target| self.repo.peel_to_commit(target).ok());
        if named_tip == Some(commit) {
            return Ok(true);
        }
        self.repo
            .reads()
            .reachable_from_public(self.tips()?, commit)
            .map_err(internal)
    }

    fn tips(&self) -> Result<&[Oid], XrpcError> {
        if let Some(tips) = self.tips.get() {
            return Ok(tips);
        }
        // read the tips from disk, an advert from before a fetch is stale
        let tips = self
            .repo
            .public_refs()
            .map_err(internal)?
            .into_iter()
            .map(|reference| reference.target)
            .collect();
        Ok(self.tips.get_or_init(|| tips))
    }
}

pub(crate) struct Revisions<'repo> {
    git: &'repo gix::Repository,
    private: Option<PrivateTips>,
}

impl<'repo> Revisions<'repo> {
    pub(super) fn new(source: &Source, git: &'repo gix::Repository) -> Result<Self, XrpcError> {
        let private = match source {
            Source::Public(_) => None,
            Source::Private(source) => {
                let repo =
                    knot_git::Repo::open(source.layout_for(&source.repo)?.repo_path(&source.repo))
                        .map_err(super::not_found)?;
                Some(PrivateTips {
                    repo,
                    tips: OnceLock::new(),
                })
            }
        };
        Ok(Self { git, private })
    }

    #[cfg(test)]
    pub(crate) fn unrestricted(git: &'repo gix::Repository) -> Self {
        Self { git, private: None }
    }

    #[cfg(test)]
    pub(crate) fn listed_tips(&self) -> usize {
        self.private
            .as_ref()
            .and_then(|private| private.tips.get())
            .map_or(0, Vec::len)
    }

    /// `named` is the spec the request resolved `id` from, if it named one
    fn check(
        &self,
        id: ObjectId,
        named: Option<&str>,
        missing: impl FnOnce() -> XrpcError,
    ) -> Result<CheckedCommit, XrpcError> {
        if let Some(private) = &self.private {
            let Ok(commit) = private.repo.peel_to_commit(Oid::from(id)) else {
                return Err(missing());
            };
            if commit.object_id() != id || !private.visible(commit, named)? {
                return Err(missing());
            }
        }
        Ok(CheckedCommit(id))
    }

    pub(crate) fn git(&self) -> &'repo gix::Repository {
        self.git
    }

    pub(crate) fn rev(&self, rev: &str) -> Result<CheckedCommit, XrpcError> {
        if rev.is_empty() || rev.contains('\0') || rev.starts_with('-') {
            return Err(XrpcError::InvalidRequest(format!(
                "invalid ref spec {rev:?}"
            )));
        }
        let missing = |detail| self.ref_missing(rev, detail);
        let id = match self.git.rev_parse_single(rev.as_bytes()) {
            Ok(id) => id.detach(),
            Err(gix::revision::spec::parse::single::Error::RangedRev { spec })
                if self.private.is_none() =>
            {
                return Err(XrpcError::InvalidRequest(format!(
                    "ref must resolve to a single revision, got a range: {spec}"
                )));
            }
            Err(error) => return Err(missing(error.to_string())),
        };
        self.peel(id, rev)
    }

    fn peel(&self, id: ObjectId, rev: &str) -> Result<CheckedCommit, XrpcError> {
        let missing = |detail| self.ref_missing(rev, detail);
        let commit = self
            .git
            .find_object(id)
            .and_then(|object| object.peel_tags_to_end())
            .map_err(|error| missing(error.to_string()))?
            .try_into_commit()
            .map_err(|_| missing("revision does not point at a commit".to_owned()))?;
        self.named_tip(commit.id, rev)
    }

    pub(crate) fn named_tip(&self, id: ObjectId, rev: &str) -> Result<CheckedCommit, XrpcError> {
        self.check(id, Some(rev), || {
            self.ref_missing(rev, "the mirror holds no such reference".to_owned())
        })
    }

    pub(crate) fn sha(&self, sha: &str) -> Result<CheckedCommit, XrpcError> {
        self.commit_oid(parse_sha(sha)?, sha)
    }

    pub(crate) fn diff_base(&self, sha: &str) -> Result<Option<CheckedCommit>, XrpcError> {
        let id = parse_sha(sha)?;
        if id == ObjectId::empty_tree(self.git.object_hash()) {
            return Ok(None);
        }
        self.commit_oid(id, sha).map(Some)
    }

    pub(crate) fn interdiff(&self, id: ObjectId) -> Result<CheckedCommit, XrpcError> {
        self.check(id, None, || XrpcError::RevisionNotFound {
            rev: id.to_string(),
        })
    }

    fn commit_oid(&self, id: ObjectId, sha: &str) -> Result<CheckedCommit, XrpcError> {
        let missing = || XrpcError::RevisionNotFound {
            rev: sha.to_owned(),
        };
        self.git.find_commit(id).map_err(|_| missing())?;
        self.check(id, None, missing)
    }

    pub(crate) fn range(&self, input: &str) -> Result<CheckedRange, XrpcError> {
        match input.split_once("..") {
            Some((from, to)) => Ok((Some(self.sha(from)?), self.sha(to)?)),
            None => Ok((None, self.sha(input)?)),
        }
    }

    fn ref_missing(&self, rev: &str, detail: String) -> XrpcError {
        XrpcError::RefNotFound {
            rev: rev.to_owned(),
            detail: if self.private.is_some() {
                "the mirror holds no such reference".to_owned()
            } else {
                detail
            },
        }
    }

    pub(crate) fn ref_range(&self, input: &str) -> Result<CheckedRange, XrpcError> {
        let spec = self
            .git
            .rev_parse(input.as_bytes())
            .map_err(|error| self.ref_missing(input, error.to_string()))?;
        match spec.detach() {
            Spec::Include(id) => Ok((None, self.peel(id, input)?)),
            Spec::Range { from, to } => Ok((Some(self.peel(from, input)?), self.peel(to, input)?)),
            spec => Err(self.ref_missing(
                input,
                format!("The spec isn't currently supported: {spec:?}"),
            )),
        }
    }
}

fn parse_sha(sha: &str) -> Result<ObjectId, XrpcError> {
    ObjectId::from_hex(sha.as_bytes())
        .map_err(|error| XrpcError::InvalidRequest(format!("bad commit sha {sha:?}: {error}")))
}

fn internal(error: impl ToString) -> XrpcError {
    XrpcError::Internal(error.to_string())
}
