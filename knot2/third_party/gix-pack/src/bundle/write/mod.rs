use std::{
    io,
    io::Write,
    marker::PhantomData,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use gix_features::{interrupt, progress, progress::Progress};
use gix_tempfile::{AutoRemove, ContainingDirectory};

use crate::data;

mod error;
pub use error::Error;
use gix_features::progress::prodash::DynNestedProgress;

mod types;
use types::PassThrough;
pub use types::{Options, Outcome};

use crate::bundle::write::types::SharedTempFile;

/// The progress ids used in [`write_to_directory()`][crate::Bundle::write_to_directory()].
///
/// Use this information to selectively extract the progress of interest in case the parent application has custom visualization.
#[derive(Debug, Copy, Clone)]
pub enum ProgressId {
    /// The amount of bytes read from the input pack data file.
    ReadPackBytes,
    /// A root progress counting logical steps towards an index file on disk.
    ///
    /// Underneath will be more progress information related to actually producing the index.
    IndexingSteps(PhantomData<crate::index::write::ProgressId>),
}

impl From<ProgressId> for gix_features::progress::Id {
    fn from(v: ProgressId) -> Self {
        match v {
            ProgressId::ReadPackBytes => *b"BWRB",
            ProgressId::IndexingSteps(_) => *b"BWCI",
        }
    }
}

impl crate::Bundle {
    /// Given a `pack` data stream, write it along with a generated index into the `directory` if `Some` or discard all output if `None`.
    ///
    /// In the latter case, the functionality provided here is more a kind of pack data stream validation.
    ///
    /// * `progress` provides detailed progress information which can be discarded with [`gix_features::progress::Discard`].
    /// * `should_interrupt` is checked regularly and when true, the whole operation will stop.
    /// * `thin_pack_base_object_lookup` If set, we expect to see a thin-pack with objects that reference their base object by object id which is
    ///   expected to exist in the object database the bundle is contained within.
    ///   `options` further configure how the task is performed.
    ///
    /// # Note
    ///
    /// * the resulting pack may be empty, that is, contains zero objects in some situations. This is a valid reply by a server and should
    ///   be accounted for.
    ///   - Empty packs always have the same name and not handling this case will result in at most one superfluous pack.
    pub fn write_to_directory(
        pack: &mut dyn io::BufRead,
        directory: Option<&Path>,
        progress: &mut dyn DynNestedProgress,
        should_interrupt: &AtomicBool,
        thin_pack_base_object_lookup: Option<impl gix_object::Find>,
        options: Options,
    ) -> Result<Outcome, Error> {
        let _span = gix_features::trace::coarse!("gix_pack::Bundle::write_to_directory()");
        let mut read_progress =
            progress.add_child_with_id("read pack".into(), ProgressId::ReadPackBytes.into());
        read_progress.init(None, progress::bytes());
        let pack = progress::Read {
            inner: pack,
            progress: progress::ThroughputOnDrop::new(read_progress),
        };

        let object_hash = options.object_hash;
        let data_file = Arc::new(parking_lot::Mutex::new(io::BufWriter::with_capacity(
            64 * 1024,
            match directory.as_ref() {
                Some(directory) => {
                    gix_tempfile::new(directory, ContainingDirectory::Exists, AutoRemove::Tempfile)?
                }
                None => gix_tempfile::new(
                    std::env::temp_dir(),
                    ContainingDirectory::Exists,
                    AutoRemove::Tempfile,
                )?,
            },
        )));
        let pack = PassThrough {
            reader: interrupt::Read {
                inner: pack,
                should_interrupt,
            },
            writer: Some(data_file.clone()),
        };
        // This buf-reader is required to assure we call 'read()' in order to fill the (extra) buffer. Otherwise all the counting
        // we do with the wrapped pack reader doesn't work as it does not expect anyone to call BufRead functions directly.
        // However, this is exactly what's happening in the ZipReader implementation that is eventually used.
        // The performance impact of this is probably negligible, compared to all the other work that is done anyway :D.
        let buffered_pack = io::BufReader::new(pack);
        let pack_entries_iter = data::input::BytesToEntriesIter::new_from_header(
            buffered_pack,
            options.iteration_mode,
            data::input::EntryDataMode::Crc32,
            object_hash,
        )?;
        let pack_version = pack_entries_iter.version();
        let WriteOutcome {
            outcome,
            data_path,
            index_path,
            keep_path,
        } = crate::Bundle::inner_write(
            directory,
            progress,
            options,
            data_file,
            Box::new(pack_entries_iter),
            should_interrupt,
            pack_version,
            thin_pack_base_object_lookup,
        )?;

        Ok(Outcome {
            index: outcome,
            object_hash,
            pack_version,
            data_path,
            index_path,
            keep_path,
        })
    }

    /// Equivalent to [`write_to_directory()`][crate::Bundle::write_to_directory()] but offloads reading of the pack into its own thread, hence the `Send + 'static'` bounds.
    ///
    /// # Note
    ///
    /// As it sends portions of the input to a thread it requires the 'static lifetime for the interrupt flags. This can only
    /// be satisfied by a static `AtomicBool` which is only suitable for programs that only run one of these operations at a time
    /// or don't mind that all of them abort when the flag is set.
    pub fn write_to_directory_eagerly(
        pack: Box<dyn io::Read + Send + 'static>,
        pack_size: Option<u64>,
        directory: Option<impl AsRef<Path>>,
        progress: &mut dyn DynNestedProgress,
        should_interrupt: &'static AtomicBool,
        thin_pack_base_object_lookup: Option<impl gix_object::Find + Send + 'static>,
        options: Options,
    ) -> Result<Outcome, Error> {
        let _span = gix_features::trace::coarse!("gix_pack::Bundle::write_to_directory_eagerly()");
        let mut read_progress =
            progress.add_child_with_id("read pack".into(), ProgressId::ReadPackBytes.into()); /* Bundle Write Read pack Bytes*/
        read_progress.init(pack_size.map(|s| s as usize), progress::bytes());
        let pack = progress::Read {
            inner: pack,
            progress: progress::ThroughputOnDrop::new(read_progress),
        };

        let data_file = Arc::new(parking_lot::Mutex::new(io::BufWriter::new(
            match directory.as_ref() {
                Some(directory) => {
                    gix_tempfile::new(directory, ContainingDirectory::Exists, AutoRemove::Tempfile)?
                }
                None => gix_tempfile::new(
                    std::env::temp_dir(),
                    ContainingDirectory::Exists,
                    AutoRemove::Tempfile,
                )?,
            },
        )));
        let object_hash = options.object_hash;
        let eight_pages = 4096 * 8;
        let pack = PassThrough {
            reader: interrupt::Read {
                inner: pack,
                should_interrupt,
            },
            writer: Some(data_file.clone()),
        };
        let buffered_pack = io::BufReader::with_capacity(eight_pages, pack);
        let pack_entries_iter = data::input::BytesToEntriesIter::new_from_header(
            buffered_pack,
            options.iteration_mode,
            data::input::EntryDataMode::Crc32,
            object_hash,
        )?;
        let pack_version = pack_entries_iter.version();
        let num_objects = pack_entries_iter.size_hint().0;
        let pack_entries_iter = gix_features::parallel::EagerIterIf::new(
            move || num_objects > 25_000,
            pack_entries_iter,
            5_000,
            5,
        );

        let WriteOutcome {
            outcome,
            data_path,
            index_path,
            keep_path,
        } = crate::Bundle::inner_write(
            directory,
            progress,
            options,
            data_file,
            Box::new(pack_entries_iter),
            should_interrupt,
            pack_version,
            thin_pack_base_object_lookup,
        )?;

        Ok(Outcome {
            index: outcome,
            object_hash,
            pack_version,
            data_path,
            index_path,
            keep_path,
        })
    }

    fn inner_write<'a>(
        directory: Option<impl AsRef<Path>>,
        progress: &mut dyn DynNestedProgress,
        Options {
            thread_limit,
            iteration_mode: _,
            index_version: index_kind,
            object_hash,
        }: Options,
        data_file: SharedTempFile,
        mut pack_entries_iter: Box<
            dyn Iterator<Item = Result<data::input::Entry, data::input::Error>> + 'a,
        >,
        should_interrupt: &AtomicBool,
        pack_version: data::Version,
        thin_pack_base_object_lookup: Option<impl gix_object::Find>,
    ) -> Result<WriteOutcome, Error> {
        let mut complete_thin_pack = thin_pack_base_object_lookup.map(|find| {
            let data_file = Arc::clone(&data_file);
            let mut thin = None;
            move |ids: &[gix_hash::ObjectId]| {
                append_bases(&data_file, &find, ids, object_hash, &mut thin)
            }
        });
        let mut indexing_progress = progress.add_child_with_id(
            "create index file".into(),
            ProgressId::IndexingSteps(Default::default()).into(),
        );
        Ok(match directory {
            Some(directory) => {
                let directory = directory.as_ref();
                let mut index_file = gix_tempfile::new(
                    directory,
                    ContainingDirectory::Exists,
                    AutoRemove::Tempfile,
                )?;

                let outcome = crate::index::write_data_iter_to_stream(
                    index_kind,
                    {
                        let data_file = Arc::clone(&data_file);
                        move || new_pack_file_resolver(&data_file, object_hash)
                    },
                    &mut pack_entries_iter,
                    thread_limit,
                    &mut indexing_progress,
                    &mut index_file,
                    should_interrupt,
                    object_hash,
                    pack_version,
                    complete_thin_pack
                        .as_mut()
                        .map(|f| f as crate::index::write::CompleteThinPack<'_>),
                )?;
                drop(pack_entries_iter);
                drop(complete_thin_pack);

                if outcome.num_objects == 0 {
                    WriteOutcome {
                        outcome,
                        data_path: None,
                        index_path: None,
                        keep_path: None,
                    }
                } else {
                    let data_path =
                        directory.join(format!("pack-{}.pack", outcome.data_hash.to_hex()));
                    let index_path = data_path.with_extension("idx");
                    let keep_path = if data_path.is_file() {
                        // avoid trying to overwrite existing files, we know they have the same content
                        // and this is likely to fail on Windows as negotiation opened the pack.
                        None
                    } else {
                        let keep_path = data_path.with_extension("keep");

                        std::fs::write(&keep_path, b"")?;
                        Arc::try_unwrap(data_file)
                            .expect("only one handle left after pack was consumed")
                            .into_inner()
                            .into_inner()
                            .map_err(|err| Error::from(err.into_error()))?
                            .persist(&data_path)?;
                        Some(keep_path)
                    };
                    if !index_path.is_file() {
                        index_file
                            .persist(&index_path)
                            .inspect_err(|_err| {
                                gix_features::trace::warn!("pack file at \"{}\" is retained despite failing to move the index file into place. You can use plumbing to make it usable.",data_path.display());
                            })?;
                    }
                    WriteOutcome {
                        outcome,
                        data_path: Some(data_path),
                        index_path: Some(index_path),
                        keep_path,
                    }
                }
            }
            None => WriteOutcome {
                outcome: crate::index::write_data_iter_to_stream(
                    index_kind,
                    move || new_pack_file_resolver(&data_file, object_hash),
                    &mut pack_entries_iter,
                    thread_limit,
                    &mut indexing_progress,
                    &mut io::sink(),
                    should_interrupt,
                    object_hash,
                    pack_version,
                    complete_thin_pack
                        .as_mut()
                        .map(|f| f as crate::index::write::CompleteThinPack<'_>),
                )?,
                data_path: None,
                index_path: None,
                keep_path: None,
            },
        })
    }
}

fn append_bases(
    data_file: &SharedTempFile,
    find: &impl gix_object::Find,
    ids: &[gix_hash::ObjectId],
    object_hash: gix_hash::Kind,
    thin: &mut Option<(u64, [u8; 12])>,
) -> Result<crate::index::write::AppendedBases, Box<dyn std::error::Error + Send + Sync + 'static>>
{
    use std::os::unix::fs::FileExt;

    let mut guard = data_file.lock();
    guard.flush()?;
    let file = guard.get_mut().with_mut(|f| f.as_file().try_clone())??;
    let (thin_end, header) = match *thin {
        Some(thin) => thin,
        None => {
            let end = file
                .metadata()?
                .len()
                .checked_sub(object_hash.len_in_bytes() as u64)
                .ok_or("pack is shorter than its trailer")?;
            let mut header = [0u8; 12];
            file.read_exact_at(&mut header, 0)?;
            *thin.insert((end, header))
        }
    };
    let mut end = thin_end;

    let mut buf = Vec::new();
    let mut bytes = Vec::new();
    let mut entries = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(object) = find.try_find(id, &mut buf)? else {
            continue;
        };
        let entry = data::input::Entry::from_data_obj(&object, end)?;
        bytes.clear();
        entry.header.write_to(entry.decompressed_size, &mut bytes)?;
        bytes.extend_from_slice(entry.compressed.as_deref().expect("set for new entries"));
        file.write_all_at(&bytes, end)?;
        entries.push((*id, end, entry.crc32.expect("set for new entries")));
        end += bytes.len() as u64;
    }

    let (version, num_objects) = data::header::decode(&header)?;
    let num_objects = u32::try_from(entries.len())
        .ok()
        .and_then(|appended| num_objects.checked_add(appended))
        .ok_or("too many objects for one pack")?;
    file.write_all_at(&data::header::encode(version, num_objects), 0)?;

    let mut hasher = gix_hash::hasher(object_hash);
    let mut chunk = vec![0; 64 * 1024];
    let mut pos = 0;
    while pos < end {
        let len = chunk.len().min((end - pos) as usize);
        file.read_exact_at(&mut chunk[..len], pos)?;
        hasher.update(&chunk[..len]);
        pos += len as u64;
    }
    let pack_hash = hasher.try_finalize()?;
    file.write_all_at(pack_hash.as_slice(), end)?;
    file.set_len(end + pack_hash.as_slice().len() as u64)?;

    Ok(crate::index::write::AppendedBases {
        entries,
        pack_entries_end: end,
        pack_hash,
    })
}

fn resolve_entry(range: data::EntryRange, pack: &crate::data::File, buf: &mut Vec<u8>) -> bool {
    pack.read_into(range, buf)
}

#[allow(clippy::type_complexity)] // cannot typedef impl Fn
fn new_pack_file_resolver(
    data_file: &SharedTempFile,
    object_hash: gix_hash::Kind,
) -> io::Result<(
    impl Fn(data::EntryRange, &crate::data::File, &mut Vec<u8>) -> bool + Send + Clone + use<>,
    crate::data::File,
)> {
    let mut guard = data_file.lock();
    guard.flush()?;
    let path = guard.get_mut().with_mut(|f| f.path().to_owned())?;
    let pack = crate::data::File::at(&path, object_hash)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;
    Ok((resolve_entry, pack))
}

struct WriteOutcome {
    outcome: crate::index::write::Outcome,
    data_path: Option<PathBuf>,
    index_path: Option<PathBuf>,
    keep_path: Option<PathBuf>,
}
