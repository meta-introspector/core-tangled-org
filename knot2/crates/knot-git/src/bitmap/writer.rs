use std::collections::{HashMap, HashSet};
use std::path::Path;

use gix_bitmap::ewah::Vec as Ewah;
use knot_types::{Oid, UnixSeconds};

use super::Bitset;
use super::revindex::{Order, OrderTable};
use super::{BitPosition, BitmapEntryOffset, IndexPosition};
use crate::error::GitError;
use crate::objects::MAX_TREE_DEPTH;
use crate::repo::Repo;

const OPT_FULL_DAG: u16 = 0x1;
const OPT_LOOKUP_TABLE: u16 = 0x10;

const CAT_COMMIT: u8 = 0;
const CAT_TREE: u8 = 1;
const CAT_BLOB: u8 = 2;
const CAT_TAG: u8 = 3;

pub(super) struct TypeBits {
    commits: Ewah,
    trees: Ewah,
    blobs: Ewah,
    tags: Ewah,
}

pub(super) struct Selected {
    commit_pos: IndexPosition,
    bits: Ewah,
}

pub(crate) fn write(repo: &Repo, pack_idx: &Path) -> Result<bool, GitError> {
    let kind = repo.object_format().kind();
    let index = gix_pack::index::File::at(pack_idx, kind)
        .map_err(|error| GitError::Backend(format!("open pack index: {error}")))?;
    let rev = OrderTable::from_index(&index);
    if rev.len() == 0 {
        return Ok(false);
    }

    let _boost = knot_resource::saturate();
    let types = type_index_bits(repo, &rev)?;
    let selected = selected_entries(repo, &rev)?;
    if selected.is_empty() {
        return Ok(false);
    }

    let pack_path = pack_idx.with_extension("pack");
    let checksum = gix_pack::data::File::at(&pack_path, kind)
        .map_err(|error| GitError::Backend(format!("open pack data: {error}")))?
        .checksum();

    let bytes = assemble(kind, &checksum, &types, &selected)?;
    install(&pack_idx.with_extension("bitmap"), &bytes)?;
    Ok(true)
}

pub(super) fn type_index_bits<R: Order + Sync>(repo: &Repo, rev: &R) -> Result<TypeBits, GitError> {
    let categories = categories_in_bit_order(repo, rev)?;
    let select = |target: u8| {
        ewah(
            &categories
                .iter()
                .map(|value| *value == target)
                .collect::<Vec<bool>>(),
        )
    };
    Ok(TypeBits {
        commits: select(CAT_COMMIT)?,
        trees: select(CAT_TREE)?,
        blobs: select(CAT_BLOB)?,
        tags: select(CAT_TAG)?,
    })
}

fn categories_in_bit_order<R: Order + Sync>(repo: &Repo, rev: &R) -> Result<Vec<u8>, GitError> {
    let path = repo.path().to_owned();
    knot_resource::map_spans(rev.len(), |start, end| {
        let local = Repo::open(&path)?;
        (start..end)
            .map(|bit| object_category(&local, rev.oid_at_bit(BitPosition(bit as u32))))
            .collect::<Result<Vec<u8>, GitError>>()
    })
}

fn object_category(repo: &Repo, oid: Oid) -> Result<u8, GitError> {
    match repo.git().try_find_header(oid.object_id()) {
        Ok(Some(header)) => Ok(match header.kind() {
            gix::object::Kind::Commit => CAT_COMMIT,
            gix::object::Kind::Tree => CAT_TREE,
            gix::object::Kind::Blob => CAT_BLOB,
            gix::object::Kind::Tag => CAT_TAG,
        }),
        Ok(None) => Err(GitError::ObjectNotFound(oid)),
        Err(error) => Err(GitError::Corrupt {
            oid,
            message: error.to_string(),
        }),
    }
}

pub(super) fn selected_entries<R: Order>(repo: &Repo, rev: &R) -> Result<Vec<Selected>, GitError> {
    let mut seen: HashSet<Oid> = HashSet::new();
    let mut tips: Vec<(UnixSeconds, IndexPosition, Oid)> = repo
        .references()?
        .into_iter()
        .filter_map(|record| peel_to_commit(repo, record.target))
        .filter_map(|commit| rev.index_of(commit).map(|position| (position, commit)))
        .filter(|(_, commit)| seen.insert(*commit))
        .map(|(position, commit)| Ok((repo.commit_time(commit.object_id())?, position, commit)))
        .collect::<Result<_, GitError>>()?;
    tips.sort_by_key(|(time, _, _)| *time);

    let mut built: HashMap<Oid, Selected> = HashMap::new();
    for (_, commit_pos, commit) in tips {
        let bits = ewah(&closure_bits(repo, rev, commit, &built)?.to_bools(rev.len()))?;
        built.insert(commit, Selected { commit_pos, bits });
    }
    let mut entries: Vec<Selected> = built.into_values().collect();
    entries.sort_by_key(|entry| entry.commit_pos);
    Ok(entries)
}

fn peel_to_commit(repo: &Repo, oid: Oid) -> Option<Oid> {
    let object = repo.git().find_object(oid.object_id()).ok()?;
    match object.kind {
        gix::object::Kind::Commit => Some(oid),
        gix::object::Kind::Tag => {
            let target = object.try_into_tag().ok()?.target_id().ok()?.detach();
            peel_to_commit(repo, Oid::from(target))
        }
        _ => None,
    }
}

fn closure_bits<R: Order>(
    repo: &Repo,
    rev: &R,
    tip: Oid,
    built: &HashMap<Oid, Selected>,
) -> Result<Bitset, GitError> {
    let mut bits = Bitset::zeros(rev.len());
    let mut commits = vec![tip];
    let mut trees = Vec::new();
    while let Some(commit) = commits.pop() {
        let bit = bit_of(rev, commit)?;
        if bits.get(bit) {
            continue;
        }
        if let Some(ancestor) = built.get(&commit) {
            bits.union_ewah(&ancestor.bits)?;
            continue;
        }
        bits.set(bit);
        let (tree, parents) = repo.commit_tree_and_parents(commit)?;
        trees.push(tree);
        commits.extend(parents.into_iter().map(Oid::from));
    }
    trees
        .into_iter()
        .try_for_each(|tree| fill_tree(repo, rev, tree, &mut bits, MAX_TREE_DEPTH))?;
    Ok(bits)
}

fn fill_tree<R: Order>(
    repo: &Repo,
    rev: &R,
    tree: gix::ObjectId,
    bits: &mut Bitset,
    nesting: usize,
) -> Result<(), GitError> {
    if nesting == 0 {
        return Err(GitError::DepthExceeded("tree nesting"));
    }
    let oid = Oid::from(tree);
    if tree == gix::ObjectId::empty_tree(tree.kind()) && rev.index_of(oid).is_none() {
        return Ok(());
    }
    let bit = bit_of(rev, oid)?;
    if bits.get(bit) {
        return Ok(());
    }
    bits.set(bit);
    let object = repo
        .git()
        .find_tree(tree)
        .map_err(|error| GitError::Corrupt {
            oid,
            message: error.to_string(),
        })?;
    object.iter().try_for_each(|entry| {
        let entry = entry.map_err(|error| GitError::Decode(error.to_string()))?;
        match entry.mode().kind() {
            gix::objs::tree::EntryKind::Tree => {
                fill_tree(repo, rev, entry.object_id(), bits, nesting - 1)
            }
            gix::objs::tree::EntryKind::Commit => Ok(()),
            _ => {
                bits.set(bit_of(rev, Oid::from(entry.object_id()))?);
                Ok(())
            }
        }
    })
}

fn bit_of(rev: &impl Order, oid: Oid) -> Result<BitPosition, GitError> {
    rev.index_of(oid)
        .map(|position| rev.bit_at_index(position))
        .ok_or_else(|| {
            GitError::Backend(format!(
                "closure object {oid} is absent from the pack bitmap"
            ))
        })
}

pub(super) fn assemble(
    kind: gix::hash::Kind,
    checksum: &gix_hash::ObjectId,
    types: &TypeBits,
    selected: &[Selected],
) -> Result<Vec<u8>, GitError> {
    let flags: u16 = OPT_FULL_DAG | OPT_LOOKUP_TABLE;
    let mut out = Vec::new();
    out.extend_from_slice(b"BITM");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&(selected.len() as u32).to_be_bytes());
    out.extend_from_slice(checksum.as_slice());

    write_ewah(&mut out, &types.commits)?;
    write_ewah(&mut out, &types.trees)?;
    write_ewah(&mut out, &types.blobs)?;
    write_ewah(&mut out, &types.tags)?;

    let offsets: Vec<(IndexPosition, BitmapEntryOffset)> = selected
        .iter()
        .map(|entry| {
            let at = BitmapEntryOffset::new(out.len() as u64);
            out.extend_from_slice(&entry.commit_pos.get().to_be_bytes());
            out.push(0);
            out.push(0);
            write_ewah(&mut out, &entry.bits)?;
            Ok::<_, GitError>((entry.commit_pos, at))
        })
        .collect::<Result<_, _>>()?;

    offsets.iter().for_each(|(commit_pos, offset)| {
        out.extend_from_slice(&commit_pos.get().to_be_bytes());
        out.extend_from_slice(&offset.get().to_be_bytes());
        out.extend_from_slice(&0xffff_ffffu32.to_be_bytes());
    });

    let mut hasher = gix_hash::hasher(kind);
    hasher.update(&out);
    let digest = hasher
        .try_finalize()
        .map_err(|error| GitError::Backend(format!("bitmap checksum: {error}")))?;
    out.extend_from_slice(digest.as_slice());
    Ok(out)
}

fn ewah(bits: &[bool]) -> Result<Ewah, GitError> {
    Ewah::from_bits(bits).ok_or_else(|| GitError::Backend("ewah bit count exceeds u32".to_string()))
}

fn write_ewah(out: &mut Vec<u8>, vector: &Ewah) -> Result<(), GitError> {
    vector
        .write_to(out)
        .map_err(|error| GitError::Backend(format!("ewah write: {error}")))
}

pub(super) fn install(path: &Path, bytes: &[u8]) -> Result<(), GitError> {
    knot_resource::atomic_write_bytes(path, bytes, knot_resource::FileMode::Inherited).map_err(
        |error| GitError::Maintenance(format!("write bitmap {}: {}", path.display(), error.source)),
    )
}
