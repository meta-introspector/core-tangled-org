use std::path::{Path, PathBuf};

use knot_types::Oid;

use crate::error::GitError;
use crate::objects::{Haves, Wants};
use crate::repo::Repo;

mod bitset;
mod count;
mod ewah;
mod midx;
mod reach;
mod reader;
mod revindex;
mod writer;

use bitset::Bitset;
use revindex::{Positions, RevIndex};

knot_types::scalar_newtype! {
    pub(crate) struct BitPosition(u32);
    pub(crate) struct IndexPosition(u32) => ordered;
    pub(crate) struct BitmapEntryOffset(u64);
}

pub fn write_bitmap(
    repo: &Repo,
    pack_idx: &Path,
    previous: Option<&BitmapIndex>,
) -> Result<bool, GitError> {
    writer::write(repo, pack_idx, previous)
}

pub fn write_midx_bitmap(repo: &Repo, previous: Option<&BitmapIndex>) -> Result<bool, GitError> {
    midx::write(repo, previous)
}

pub fn open_bitmap_index(repo: &Repo) -> Result<Option<BitmapIndex>, GitError> {
    match single_pack(repo)? {
        Some(loaded) => Ok(Some(loaded)),
        None => midx::open(repo),
    }
}

pub fn reachable_via_bitmap(
    repo: &Repo,
    wants: Wants<'_>,
    haves: Haves<'_>,
) -> Result<Option<Vec<Oid>>, GitError> {
    let Some(loaded) = open_bitmap_index(repo)? else {
        return Ok(None);
    };
    Ok(loaded.resolve(repo, wants, haves)?.map(|mut resolved| {
        resolved.in_bitmap.extend(resolved.outside);
        resolved.in_bitmap
    }))
}

pub fn unreachable_via_bitmap(
    repo: &Repo,
    roots: &[Oid],
    candidates: &[Oid],
) -> Result<Option<Vec<Oid>>, GitError> {
    let Some(loaded) = open_bitmap_index(repo)? else {
        return Ok(None);
    };
    let maps = reader::parse(&loaded.bytes, repo.object_format().kind(), loaded.rev.len())?;
    let reached = reach::reach(repo, &loaded.rev, &maps, roots, None)?;
    let mut unreachable = Vec::new();
    for &candidate in candidates {
        let bit = loaded.rev.locate(candidate)?.map(|(_, bit)| bit);
        if !reached.has(bit, candidate) {
            unreachable.push(candidate);
        }
    }
    Ok(Some(unreachable))
}

/// Commits reachable from `tip` (which must be a commit), or `None` if `deadline` passes first.
pub fn count_commits(
    repo: &Repo,
    tip: Oid,
    deadline: std::time::Instant,
) -> Result<Option<u64>, GitError> {
    let Some(loaded) = open_bitmap_index(repo)? else {
        return count::count(repo, tip, deadline, None);
    };
    let maps = reader::parse(&loaded.bytes, repo.object_format().kind(), loaded.rev.len())?;
    let indexed = count::Indexed {
        rev: &loaded.rev,
        maps: &maps,
    };
    count::count(repo, tip, deadline, Some(indexed))
}

pub struct BitmapIndex {
    rev: RevIndex,
    bytes: memmap2::Mmap,
}

impl BitmapIndex {
    fn resolve(
        &self,
        repo: &Repo,
        wants: Wants<'_>,
        haves: Haves<'_>,
    ) -> Result<Option<reach::Resolved>, GitError> {
        if !wants.as_slice().iter().all(|want| repo.contains(*want)) {
            return Ok(None);
        }
        let maps = reader::parse(&self.bytes, repo.object_format().kind(), self.rev.len())?;
        let haves: Vec<Oid> = haves
            .as_slice()
            .iter()
            .copied()
            .filter(|have| repo.contains(*have))
            .collect();
        let have = reach::reach(repo, &self.rev, &maps, &haves, None)?;
        let want = reach::reach(repo, &self.rev, &maps, wants.as_slice(), Some(&have))?;
        want.minus(&have, &self.rev).map(Some)
    }
}

fn single_pack(repo: &Repo) -> Result<Option<BitmapIndex>, GitError> {
    let kind = repo.object_format().kind();
    let Some(pack_idx) = bitmapped_pack(&repo.objects_dir()) else {
        return Ok(None);
    };
    let Some(bytes) = map_file(&pack_idx.with_extension("bitmap")) else {
        return Ok(None);
    };
    let index = gix_pack::index::File::at(&pack_idx, kind)
        .map_err(|error| GitError::Backend(format!("open pack index: {error}")))?;
    let checksum = index.pack_checksum();
    Ok(RevIndex::open(
        &pack_idx.with_extension("rev"),
        Positions::Pack(index),
        kind,
        &checksum,
    )?
    .map(|rev| BitmapIndex { rev, bytes }))
}

fn map_file(path: &Path) -> Option<memmap2::Mmap> {
    let file = std::fs::File::open(path).ok()?;
    unsafe { memmap2::Mmap::map(&file) }.ok()
}

pub fn verbatim_clone_pack(
    repo: &Repo,
    wants: Wants<'_>,
) -> Result<Option<std::fs::File>, GitError> {
    let Some(pack_idx) = bitmapped_pack(&repo.objects_dir()) else {
        return Ok(None);
    };
    let Some(loaded) = single_pack(repo)? else {
        return Ok(None);
    };
    let Some(resolved) = loaded.resolve(repo, wants, Haves::new(&[]))? else {
        return Ok(None);
    };
    if !resolved.outside.is_empty() || resolved.in_bitmap.len() != loaded.rev.len() {
        return Ok(None);
    }
    Ok(std::fs::File::open(pack_idx.with_extension("pack")).ok())
}

fn bitmapped_pack(objects_dir: &Path) -> Option<PathBuf> {
    let pack_dir = objects_dir.join("pack");
    let mut idxs: Vec<PathBuf> = std::fs::read_dir(&pack_dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "idx"))
        .collect();
    idxs.sort();
    idxs.into_iter()
        .find(|idx| idx.with_extension("bitmap").exists())
}
