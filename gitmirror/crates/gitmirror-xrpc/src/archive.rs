//! ported from `knot2/crates/knot-git/src/archive.rs`

use std::io::{Seek, SeekFrom, Write};

use gix::ObjectId;
use gix::bstr::BString;
use gix::error::ResultExt as _;
use gix::objs::tree::EntryKind;

use crate::error::XrpcError;

const TAR_BLOCK: u64 = 512;
const MAX_TREE_DEPTH: usize = 1024;
const MAX_PREFIX_BYTES: usize = 255;

pub(crate) fn validate_prefix(value: &str) -> Result<(), XrpcError> {
    let safe = !value.is_empty()
        && value.len() <= MAX_PREFIX_BYTES
        && !value.contains('\0')
        && !value.starts_with(['/', '\\'])
        && value.split(['/', '\\']).all(|component| component != "..");
    match safe {
        true => Ok(()),
        false => Err(XrpcError::InvalidRequest(format!(
            "invalid archive prefix {value:?}"
        ))),
    }
}

pub(crate) fn bound_source(
    repo: &gix::Repository,
    tree: ObjectId,
    limit: u64,
) -> Result<(), XrpcError> {
    bound_tree(repo, tree, limit, MAX_TREE_DEPTH, &mut 0)
}

fn bound_tree(
    repo: &gix::Repository,
    tree: ObjectId,
    limit: u64,
    nesting: usize,
    spooled: &mut u64,
) -> Result<(), XrpcError> {
    if nesting == 0 {
        return Err(XrpcError::InvalidRequest(
            "tree nesting is too deep to archive".to_owned(),
        ));
    }
    if tree == ObjectId::empty_tree(repo.object_hash()) {
        return Ok(());
    }
    let internal = |e: &dyn std::fmt::Display| XrpcError::Internal(e.to_string());
    let object = repo.find_tree(tree).map_err(|e| internal(&e))?;
    let decoded = object.decode().map_err(|e| internal(&e))?;
    decoded.entries.iter().try_for_each(|entry| {
        let oid = entry.oid.to_owned();
        *spooled = spooled.saturating_add(TAR_BLOCK);
        match entry.mode.kind() {
            _ if *spooled > limit => Err(XrpcError::ArchiveTooLarge { limit }),
            EntryKind::Commit => Ok(()),
            EntryKind::Tree => bound_tree(repo, oid, limit, nesting - 1, spooled),
            _ => {
                let content = repo.find_header(oid).map_err(|e| internal(&e))?.size();
                *spooled = spooled.saturating_add(content.next_multiple_of(TAR_BLOCK));
                match *spooled > limit {
                    true => Err(XrpcError::ArchiveTooLarge { limit }),
                    false => Ok(()),
                }
            }
        }
    })
}

pub(crate) fn write_tar_gz(
    repo: &gix::Repository,
    tree: ObjectId,
    prefix: &str,
    modification_time: i64,
    limit: u64,
    out: impl Write,
) -> anyhow::Result<()> {
    let (mut stream, _index) = repo.worktree_stream(tree)?;
    let out = Bounded {
        inner: out,
        written: 0,
        limit,
    };
    gix_archive::write_stream(
        &mut stream,
        |stream| stream.next_entry().or_erased(),
        out,
        gix_archive::Options {
            format: gix_archive::Format::TarGz {
                compression_level: None,
            },
            tree_prefix: Some(BString::from(format!("{prefix}/"))),
            modification_time,
        },
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

pub(crate) fn write_zip(
    repo: &gix::Repository,
    tree: ObjectId,
    prefix: &str,
    modification_time: i64,
    limit: u64,
    mut out: impl Write,
) -> anyhow::Result<()> {
    let (mut stream, _index) = repo.worktree_stream(tree)?;
    let mut spool = Bounded {
        inner: tempfile::tempfile()?,
        written: 0,
        limit,
    };
    gix_archive::write_stream_seek(
        &mut stream,
        |stream| stream.next_entry().or_erased(),
        &mut spool,
        gix_archive::Options {
            format: gix_archive::Format::Zip {
                compression_level: None,
            },
            tree_prefix: Some(BString::from(format!("{prefix}/"))),
            modification_time,
        },
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut file = spool.inner;
    file.rewind()?;
    std::io::copy(&mut file, &mut out)?;
    out.flush()?;
    Ok(())
}

struct Bounded<W> {
    inner: W,
    written: u64,
    limit: u64,
}

impl<W: Write> Write for Bounded<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let remaining = self.limit.saturating_sub(self.written);
        if data.len() as u64 > remaining {
            return Err(std::io::Error::other(format!(
                "archive exceeds {} bytes",
                self.limit
            )));
        }
        let written = self.inner.write(data)?;
        self.written = self.written.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<W: Seek> Seek for Bounded<W> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let position = self.inner.seek(pos)?;
        self.written = position;
        Ok(position)
    }
}
