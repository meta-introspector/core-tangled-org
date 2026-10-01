pub use error::Error;

mod error;

#[derive(Clone)]
pub(crate) struct TreeEntry {
    pub id: gix_hash::ObjectId,
    pub crc32: u32,
}

/// Information gathered while executing [`write_data_iter_to_stream()`][crate::index::write_data_iter_to_stream]
#[derive(PartialEq, Eq, Debug, Hash, Ord, PartialOrd, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Outcome {
    /// The version of the verified index
    pub index_version: crate::index::Version,
    /// The verified checksum of the verified index
    pub index_hash: gix_hash::ObjectId,

    /// The hash of the '.pack' file, also found in its trailing bytes
    pub data_hash: gix_hash::ObjectId,
    /// The amount of objects that were verified, always the amount of objects in the pack.
    pub num_objects: u32,
}

/// The bases a [thin pack completion](crate::index::write_data_iter_to_stream()) appended to the pack.
pub struct AppendedBases {
    /// The id, pack offset and CRC32 of each appended base. Requested bases that couldn't be found are left out.
    pub entries: Vec<(gix_hash::ObjectId, crate::data::Offset, u32)>,
    /// The offset one past the last appended entry.
    pub pack_entries_end: u64,
    /// The trailing hash of the rewritten pack.
    pub pack_hash: gix_hash::ObjectId,
}

/// Appends the given base objects to the pack and rewrites its header and trailer, as `git index-pack --fix-thin` does.
/// Each call replaces the bases appended by the previous one.
pub type CompleteThinPack<'a> =
    &'a mut dyn FnMut(
        &[gix_hash::ObjectId],
    )
        -> Result<AppendedBases, Box<dyn std::error::Error + Send + Sync + 'static>>;

/// The progress ids used in [`write_data_iter_to_stream()`][crate::index::write_data_iter_to_stream()].
///
/// Use this information to selectively extract the progress of interest in case the parent application has custom visualization.
#[derive(Debug, Copy, Clone)]
pub enum ProgressId {
    /// Counts the amount of objects that were index thus far.
    IndexObjects,
    /// The amount of bytes that were decompressed while decoding pack entries.
    ///
    /// This is done to determine entry boundaries.
    DecompressedBytes,
    /// The amount of objects whose hashes were computed.
    ///
    /// This is done by decoding them, which typically involves decoding delta objects.
    ResolveObjects,
    /// The amount of bytes that were decoded in total, as the sum of all bytes to represent all resolved objects.
    DecodedBytes,
    /// The amount of bytes written to the index file.
    IndexBytesWritten,
}

impl From<ProgressId> for gix_features::progress::Id {
    fn from(v: ProgressId) -> Self {
        match v {
            ProgressId::IndexObjects => *b"IWIO",
            ProgressId::DecompressedBytes => *b"IWDB",
            ProgressId::ResolveObjects => *b"IWRO",
            ProgressId::DecodedBytes => *b"IWDB",
            ProgressId::IndexBytesWritten => *b"IWBW",
        }
    }
}

pub(super) mod function {
    use std::{io, sync::atomic::AtomicBool};

    use gix_features::progress::{self, Count, Progress, prodash::DynNestedProgress};

    use crate::cache::delta::{Item, Tree, traverse};

    use super::{
        AppendedBases, CompleteThinPack, Error, Outcome, ProgressId, TreeEntry, modify_base,
    };

    /// Write information about `entries` as obtained from a pack data file into a pack index file via the `out` stream.
    /// The resolver produced by `make_resolver` must resolve pack entries from the same pack data file that produced the
    /// `entries` iterator.
    ///
    /// * `kind` is the version of pack index to produce, use [`crate::index::Version::default()`] if in doubt.
    /// * `tread_limit` is used for a parallel tree traversal for obtaining object hashes with optimal performance.
    /// * `root_progress` is the top-level progress to stay informed about the progress of this potentially long-running
    ///   computation.
    /// * `object_hash` defines what kind of object hash we write into the index file.
    /// * `pack_version` is the version of the underlying pack for which `entries` are read. It's used in case none of these objects are provided
    ///   to compute a pack-hash.
    /// * `complete_thin_pack` is called with the ids of the bases of ref-deltas that aren't in the pack. Without it, such
    ///   ref-deltas fail the write.
    ///
    /// # Remarks
    ///
    /// * `make_resolver()` will only be called after the iterator stopped returning elements and produces a function that
    ///   provides all bytes belonging to a pack entry writing them to the given mutable output `Vec`.
    ///   It should return `None` if the entry cannot be resolved from the pack that produced the `entries` iterator, causing
    ///   the write operation to fail. It's called again after `complete_thin_pack` changed the pack.
    #[allow(clippy::too_many_arguments)]
    pub fn write_data_iter_to_stream<F, F2, R>(
        version: crate::index::Version,
        make_resolver: F,
        entries: &mut dyn Iterator<
            Item = Result<crate::data::input::Entry, crate::data::input::Error>,
        >,
        thread_limit: Option<usize>,
        root_progress: &mut dyn DynNestedProgress,
        out: &mut dyn io::Write,
        should_interrupt: &AtomicBool,
        object_hash: gix_hash::Kind,
        pack_version: crate::data::Version,
        complete_thin_pack: Option<CompleteThinPack<'_>>,
    ) -> Result<Outcome, Error>
    where
        F: Fn() -> io::Result<(F2, R)>,
        R: Send + Sync,
        F2: Fn(crate::data::EntryRange, &R, &mut Vec<u8>) -> bool + Send + Clone,
    {
        if version != crate::index::Version::default() {
            return Err(Error::Unsupported(version));
        }
        let mut num_objects: usize = 0;
        let mut last_seen_trailer = None;
        let (anticipated_num_objects, upper_bound) = entries.size_hint();
        let worst_case_num_objects_after_thin_pack_resolution =
            upper_bound.unwrap_or(anticipated_num_objects);
        let mut tree = Tree::with_capacity(worst_case_num_objects_after_thin_pack_resolution)?;
        let indexing_start = std::time::Instant::now();

        root_progress.init(Some(4), progress::steps());
        let mut objects_progress =
            root_progress.add_child_with_id("indexing".into(), ProgressId::IndexObjects.into());
        objects_progress.init(Some(anticipated_num_objects), progress::count("objects"));
        let mut decompressed_progress = root_progress
            .add_child_with_id("decompressing".into(), ProgressId::DecompressedBytes.into());
        decompressed_progress.init(None, progress::bytes());
        let mut pack_entries_end: u64 = 0;

        for entry in entries {
            let crate::data::input::Entry {
                header,
                pack_offset,
                crc32,
                header_size,
                compressed: _,
                compressed_size,
                decompressed_size,
                trailer,
            } = entry?;

            decompressed_progress.inc_by(decompressed_size as usize);

            let entry_len = u64::from(header_size) + compressed_size;
            pack_entries_end = pack_offset + entry_len;

            let crc32 = crc32.expect(
                "crc32 to be computed by the iterator. Caller assures correct configuration.",
            );

            use crate::data::entry::Header::*;
            match header {
                Tree | Blob | Commit | Tag => {
                    tree.add_root(
                        pack_offset,
                        TreeEntry {
                            id: object_hash.null(),
                            crc32,
                        },
                    )?;
                }
                RefDelta { base_id } => {
                    tree.add_ref_child(
                        base_id,
                        pack_offset,
                        TreeEntry {
                            id: object_hash.null(),
                            crc32,
                        },
                    )?;
                }
                OfsDelta { base_distance } => {
                    let base_pack_offset = crate::data::entry::Header::verified_base_pack_offset(
                        pack_offset,
                        base_distance,
                    )
                    .ok_or(Error::IteratorInvariantBaseOffset {
                        pack_offset,
                        distance: base_distance,
                    })?;
                    tree.add_child(
                        base_pack_offset,
                        pack_offset,
                        TreeEntry {
                            id: object_hash.null(),
                            crc32,
                        },
                    )?;
                }
            }
            last_seen_trailer = trailer;
            num_objects += 1;
            objects_progress.inc();
        }
        let mut num_objects: u32 = num_objects
            .try_into()
            .map_err(|_| Error::IteratorInvariantTooManyObjects(num_objects))?;

        objects_progress.show_throughput(indexing_start);
        decompressed_progress.show_throughput(indexing_start);
        drop(objects_progress);
        drop(decompressed_progress);

        root_progress.inc();

        let mut traverse =
            |tree: Tree<TreeEntry>, pack_entries_end: u64| {
                let (resolver, pack) = make_resolver().map_err(gix_hash::io::Error::from)?;
                tree.traverse(
                    resolver,
                    &pack,
                    pack_entries_end,
                    |data,
                     _progress,
                     traverse::Context {
                         decompressed: bytes,
                         object_kind,
                         ..
                     }| { modify_base(data, bytes, object_kind, object_hash) },
                    traverse::Options {
                        object_progress: Box::new(root_progress.add_child_with_id(
                            "Resolving".into(),
                            ProgressId::ResolveObjects.into(),
                        )),
                        size_progress: &mut root_progress
                            .add_child_with_id("Decoding".into(), ProgressId::DecodedBytes.into()),
                        thread_limit,
                        should_interrupt,
                        object_hash,
                        base_spill: None,
                        collect_items: true,
                        max_object_bytes: None,
                    },
                )
                .map_err(Error::from)
            };
        let sorted_pack_offsets_by_oid = {
            let traverse::Outcome {
                mut items,
                unresolved,
            } = traverse(tree, pack_entries_end)?;
            if let Some(unresolved) = unresolved {
                let appended = resolve_thin_pack(
                    unresolved,
                    &mut items,
                    complete_thin_pack,
                    pack_entries_end,
                    object_hash,
                    traverse,
                )?;
                num_objects = u32::try_from(appended.entries.len())
                    .ok()
                    .and_then(|appended| num_objects.checked_add(appended))
                    .ok_or(Error::IteratorInvariantTooManyObjects(
                        num_objects as usize + appended.entries.len(),
                    ))?;
                last_seen_trailer = Some(appended.pack_hash);
            }
            root_progress.inc();

            {
                let _progress = root_progress
                    .add_child_with_id("sorting by id".into(), gix_features::progress::UNKNOWN);
                items.sort_by_key(|e| e.data.id);
            }

            root_progress.inc();
            items
        };

        let pack_hash = match last_seen_trailer {
            Some(ph) => ph,
            None if num_objects == 0 => {
                let header = crate::data::header::encode(pack_version, 0);
                let mut hasher = gix_hash::hasher(object_hash);
                hasher.update(&header);
                hasher.try_finalize().map_err(gix_hash::io::Error::from)?
            }
            None => return Err(Error::IteratorInvariantTrailer),
        };
        let index_hash = crate::index::encode::write_to(
            out,
            sorted_pack_offsets_by_oid,
            &pack_hash,
            version,
            object_hash,
            &mut root_progress.add_child_with_id(
                "writing index file".into(),
                ProgressId::IndexBytesWritten.into(),
            ),
        )?;
        root_progress.show_throughput_with(
            indexing_start,
            num_objects as usize,
            progress::count("objects").expect("unit always set"),
            progress::MessageLevel::Success,
        );
        Ok(Outcome {
            index_version: version,
            index_hash,
            data_hash: pack_hash,
            num_objects,
        })
    }

    fn resolve_thin_pack(
        unresolved: Tree<TreeEntry>,
        items: &mut Vec<Item<TreeEntry>>,
        complete_thin_pack: Option<CompleteThinPack<'_>>,
        pack_entries_end: u64,
        object_hash: gix_hash::Kind,
        mut traverse: impl FnMut(Tree<TreeEntry>, u64) -> Result<traverse::Outcome<TreeEntry>, Error>,
    ) -> Result<AppendedBases, Error> {
        let Some(complete_thin_pack) = complete_thin_pack else {
            return Err(Error::UnresolvedRefDeltas(unresolved.num_items()));
        };
        let mut with_bases = |ids: &[gix_hash::ObjectId]| {
            let appended = complete_thin_pack(ids).map_err(Error::CompleteThinPack)?;
            let mut tree = unresolved.clone();
            for &(_, offset, crc32) in &appended.entries {
                tree.add_root(
                    offset,
                    TreeEntry {
                        id: object_hash.null(),
                        crc32,
                    },
                )?;
            }
            Ok::<_, Error>((tree, appended))
        };
        let (tree, mut appended) = with_bases(&unresolved.ref_bases())?;
        let mut outcome = traverse(tree, appended.pack_entries_end)?;
        let in_pack: std::collections::HashSet<_> = outcome
            .items
            .iter()
            .filter(|item| item.offset < pack_entries_end)
            .map(|item| item.data.id)
            .collect();
        if appended.entries.iter().any(|(id, ..)| in_pack.contains(id)) {
            let missing: Vec<_> = appended
                .entries
                .iter()
                .map(|(id, ..)| *id)
                .filter(|id| !in_pack.contains(id))
                .collect();
            let tree;
            (tree, appended) = with_bases(&missing)?;
            outcome = traverse(tree, appended.pack_entries_end)?;
        }
        if let Some(unresolved) = outcome.unresolved {
            return Err(Error::UnresolvedRefDeltas(unresolved.num_items()));
        }
        items.extend(outcome.items);
        Ok(appended)
    }
}

fn modify_base(
    entry: &mut TreeEntry,
    decompressed: &[u8],
    object_kind: gix_object::Kind,
    hash: gix_hash::Kind,
) -> Result<(), gix_hash::hasher::Error> {
    let id = gix_object::compute_hash(hash, object_kind, decompressed)?;
    entry.id = id;
    Ok(())
}
