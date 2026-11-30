use std::io::{Seek, SeekFrom, Write};
use std::sync::atomic::AtomicBool;

use gix::bstr::BString;
use knot_types::{Oid, ParseError};

use crate::error::{GitError, backend};
use crate::objects::{MAX_TREE_DEPTH, TreeOid};
use crate::repo::Repo;

const TAR_BLOCK: u64 = 512;

knot_types::scalar_newtype! {
    pub struct ArchiveLimit(u64);
}

impl Default for ArchiveLimit {
    fn default() -> Self {
        Self::new(1024 * 1024 * 1024)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Tar,
    TarGz,
    Zip,
}

impl ArchiveFormat {
    fn gix(self) -> gix_archive::Format {
        match self {
            ArchiveFormat::Tar => gix_archive::Format::Tar,
            ArchiveFormat::TarGz => gix_archive::Format::TarGz {
                compression_level: None,
            },
            ArchiveFormat::Zip => gix_archive::Format::Zip {
                compression_level: None,
            },
        }
    }
}

fn inside_root(value: String, kind: &'static str, limit: usize) -> Result<String, ParseError> {
    let safe = value.len() <= limit
        && !value.contains('\0')
        && !value.starts_with(['/', '\\'])
        && value.split(['/', '\\']).all(|component| component != "..");
    match safe {
        true => Ok(value),
        false => Err(ParseError::Invalid { kind, value }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivePrefix(String);

impl ArchivePrefix {
    pub const MAX_BYTES: usize = 255;

    pub fn new(value: impl Into<String>) -> Result<Self, ParseError> {
        inside_root(value.into(), "archive prefix", Self::MAX_BYTES).map(Self)
    }

    pub fn stem(repo_name: &str, safe_ref: &str) -> Self {
        let joined = format!("{repo_name}-{safe_ref}").replace(['/', '\\', '\0'], "-");
        Self(
            joined
                .char_indices()
                .take_while(|(offset, character)| offset + character.len_utf8() <= Self::MAX_BYTES)
                .map(|(_, character)| character)
                .collect(),
        )
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_tree_prefix(self) -> TreePrefix {
        TreePrefix(format!("{}/", self.0))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreePrefix(String);

impl TreePrefix {
    pub const MAX_BYTES: usize = ArchivePrefix::MAX_BYTES + 1;

    pub fn new(value: impl Into<String>) -> Result<Self, ParseError> {
        inside_root(value.into(), "archive tree prefix", Self::MAX_BYTES).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

reads_delegates! {
    peel_to_tree(oid: Oid) -> TreeOid,
}
impl Repo {
    pub fn write_archive(
        &self,
        tree: TreeOid,
        format: ArchiveFormat,
        prefix: Option<&TreePrefix>,
        limit: ArchiveLimit,
        out: impl std::io::Write + std::io::Seek,
    ) -> Result<(), GitError> {
        let mut out = BoundedSpool::new(out, limit);
        let result = self.write_archive_at(tree.object_id(), format, prefix, 0, &mut out);
        out.finish()
            .map_err(|limit| GitError::ArchiveTooLarge { limit })?;
        result
    }

    pub fn write_archive_at<W: Write + Seek>(
        &self,
        tree: gix::ObjectId,
        format: ArchiveFormat,
        prefix: Option<&TreePrefix>,
        modification_time: i64,
        out: &mut BoundedSpool<W>,
    ) -> Result<(), GitError> {
        self.bound_archive_source(tree, out.limit, MAX_TREE_DEPTH, &mut out.limit.get())?;
        let (stream, _index) = self.git().worktree_stream(tree).map_err(backend)?;
        self.git()
            .worktree_archive(
                stream,
                out,
                gix::progress::Discard,
                &AtomicBool::new(false),
                gix_archive::Options {
                    format: format.gix(),
                    tree_prefix: prefix.map(|prefix| BString::from(prefix.as_str())),
                    modification_time,
                },
            )
            .map_err(backend)
    }

    fn bound_archive_source(
        &self,
        tree: gix::ObjectId,
        limit: ArchiveLimit,
        nesting: usize,
        remaining: &mut u64,
    ) -> Result<(), GitError> {
        if nesting == 0 {
            return Err(GitError::DepthExceeded("tree nesting"));
        }
        if tree == gix::ObjectId::empty_tree(self.git().object_hash()) {
            return Ok(());
        }
        let too_large = || GitError::ArchiveTooLarge { limit };
        if self.git().find_header(tree).map_err(backend)?.size() > limit.get() {
            return Err(too_large());
        }
        let tree = self.git().find_tree(tree).map_err(backend)?;
        for entry in tree.iter() {
            let entry = entry.map_err(|e| GitError::Decode(e.to_string()))?;
            *remaining = remaining.checked_sub(TAR_BLOCK).ok_or_else(too_large)?;
            let oid = entry.object_id();
            match entry.kind() {
                gix::objs::tree::EntryKind::Commit => {}
                gix::objs::tree::EntryKind::Tree => {
                    self.bound_archive_source(oid, limit, nesting - 1, remaining)?
                }
                _ => {
                    let bytes = self
                        .blob_size(Oid::from(oid))?
                        .checked_next_multiple_of(TAR_BLOCK)
                        .ok_or_else(too_large)?;
                    *remaining = remaining.checked_sub(bytes).ok_or_else(too_large)?;
                }
            }
        }
        Ok(())
    }
}

pub struct BoundedSpool<W> {
    inner: W,
    position: u64,
    limit: ArchiveLimit,
    overflowed: bool,
}

impl<W> BoundedSpool<W> {
    pub fn new(inner: W, limit: ArchiveLimit) -> Self {
        Self {
            inner,
            limit,
            position: 0,
            overflowed: false,
        }
    }

    pub fn finish(self) -> Result<W, ArchiveLimit> {
        if self.overflowed {
            Err(self.limit)
        } else {
            Ok(self.inner)
        }
    }
}

impl<W: Write> Write for BoundedSpool<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let remaining = self.limit.get().saturating_sub(self.position);
        if data.len() as u64 > remaining {
            self.overflowed = true;
            return Err(std::io::Error::from(std::io::ErrorKind::WriteZero));
        }
        let written = self.inner.write(data)?;
        self.position = self.position.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<W: Seek> Seek for BoundedSpool<W> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let position = self.inner.seek(pos)?;
        self.position = position;
        Ok(position)
    }
}

#[cfg(test)]
mod tests {
    use super::{ArchiveLimit, ArchivePrefix, BoundedSpool, TreePrefix};
    use std::io::{Seek, SeekFrom, Write};

    fn spool(limit: u64) -> BoundedSpool<std::io::Cursor<Vec<u8>>> {
        BoundedSpool::new(std::io::Cursor::new(Vec::new()), ArchiveLimit::new(limit))
    }

    #[test]
    fn the_spool_refuses_the_write_that_would_pass_the_limit() {
        let mut spool = spool(8);
        assert!(spool.write_all(b"12345678").is_ok());
        assert!(!spool.overflowed);
        assert!(spool.write_all(b"9").is_err());
        assert!(spool.overflowed);
        assert_eq!(
            spool.inner.into_inner(),
            b"12345678",
            "the refused write never reaches the inner writer"
        );
    }

    #[test]
    fn a_seek_backwards_re_credits_the_budget_the_zip_writer_rewinds_over() {
        let mut spool = spool(8);
        spool.write_all(b"12345678").unwrap();
        spool.seek(SeekFrom::Start(4)).unwrap();
        assert_eq!(spool.position, 4);
        spool
            .write_all(b"abcd")
            .expect("rewriting bytes already counted stays within the limit");
        assert!(!spool.overflowed);
    }

    #[test]
    fn a_write_whose_length_would_overflow_the_position_is_refused() {
        let mut spool = spool(u64::MAX);
        spool.position = u64::MAX;
        assert!(
            spool.write_all(b"1").is_err(),
            "the position saturates at u64::MAX, so the spool must refuse the write"
        );
        assert!(spool.overflowed);
    }

    #[test]
    fn a_plain_nested_prefix_is_accepted() {
        assert!(ArchivePrefix::new("squid-main").is_ok());
        assert!(ArchivePrefix::new("nested/path").is_ok());
    }

    #[test]
    fn traversal_is_rejected_across_both_separators() {
        assert!(ArchivePrefix::new("../escape").is_err());
        assert!(ArchivePrefix::new("nested/../escape").is_err());
        assert!(ArchivePrefix::new("..\\escape").is_err());
        assert!(ArchivePrefix::new("nested\\..\\escape").is_err());
        assert!(
            ArchivePrefix::new("dotted-..-name/").is_ok(),
            "a component that merely contains dot-dot is not a traversal"
        );
        assert!(
            TreePrefix::new("dotted-..-name//").is_ok(),
            "TreePrefix accepts the empty final component that a trailing separator adds"
        );
    }

    #[test]
    fn absolute_and_null_bearing_prefixes_are_rejected() {
        assert!(ArchivePrefix::new("/etc").is_err());
        assert!(ArchivePrefix::new("\\windows").is_err());
        assert!(ArchivePrefix::new("good\0bad").is_err());
    }

    #[test]
    fn a_prefix_is_bounded_and_a_stem_always_parses() {
        let longest = "u".repeat(ArchivePrefix::MAX_BYTES);
        assert!(ArchivePrefix::new(format!("{longest}u")).is_err());

        let tree = ArchivePrefix::new(longest).unwrap().into_tree_prefix();
        assert_eq!(tree.as_str().len(), TreePrefix::MAX_BYTES);
        assert!(TreePrefix::new(tree.as_str()).is_ok());
        assert!(TreePrefix::new("u".repeat(TreePrefix::MAX_BYTES + 1)).is_err());

        let (long_name, truncated) = ("ü".repeat(400), "ü".repeat(127));
        for (repo_name, safe_ref, want) in [
            ("squid", "main", "squid-main"),
            ("did:plc:limpet", "feat/uni", "did:plc:limpet-feat-uni"),
            ("kelp/../conch", "..", "kelp-..-conch-.."),
            ("/etc", "\0", "-etc--"),
            ("", "", "-"),
            (long_name.as_str(), "main", truncated.as_str()),
        ] {
            let stem = ArchivePrefix::stem(repo_name, safe_ref);
            assert_eq!(stem.as_str(), want);
            assert!(
                ArchivePrefix::new(stem.as_str()).is_ok(),
                "a stem passes the check that its own constructor skips, within {} bytes and on a char boundary",
                ArchivePrefix::MAX_BYTES
            );
            assert_eq!(
                stem.into_tree_prefix().as_str(),
                format!("{want}/"),
                "into_tree_prefix appends the separator that puts a stem at the archive root"
            );
        }
    }
}
