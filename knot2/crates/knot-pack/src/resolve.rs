use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use gix::ObjectId;
use gix::object::Kind;
use gix::objs::{Find, Write};
use gix_pack::data::{Entry, entry::Header};

use crate::error::{PackError, PackLimit};
use crate::ids::{DeltaDepth, PackOffset, Rounds};
use crate::meter::{PackLimits, inflate_from, inflate_into, pack_object_count};

#[derive(Clone, Copy)]
struct Raw {
    offset: PackOffset,
    header: Header,
    data_start: u64,
    compressed_size: u64,
    decompressed_size: u64,
}

#[derive(Clone, Copy)]
struct Resolved {
    oid: ObjectId,
    depth: DeltaDepth,
}

fn malformed(message: &str) -> PackError {
    PackError::Pack(message.to_string())
}

pub fn resolve(
    objects_dir: &Path,
    pack: &gix_pack::data::File,
    limits: &PackLimits,
    kind: gix::hash::Kind,
) -> Result<(), PackError> {
    let odb = gix::odb::at_opts(
        objects_dir,
        std::iter::empty(),
        gix::odb::store::init::Options {
            object_hash: kind,
            ..Default::default()
        },
    )
    .map_err(|error| PackError::Pack(error.to_string()))?;
    let mut done: HashMap<PackOffset, Resolved> = HashMap::new();
    let mut by_oid: HashMap<ObjectId, DeltaDepth> = HashMap::new();
    let mut parked = walk(pack, limits, kind, &odb, &mut done, &mut by_oid)?;
    resolve_rounds(
        &mut parked,
        pack,
        &odb,
        &mut done,
        &mut by_oid,
        limits,
        Rounds::new(limits.max_delta_depth.get() + 2),
    )
}

// walk over the pack reading / unpacking everything only once
fn walk(
    pack: &gix_pack::data::File,
    limits: &PackLimits,
    kind: gix::hash::Kind,
    odb: &gix::odb::Handle,
    done: &mut HashMap<PackOffset, Resolved>,
    by_oid: &mut HashMap<ObjectId, DeltaDepth>,
) -> Result<Vec<Raw>, PackError> {
    let mut reader = std::io::BufReader::with_capacity(8 * 4096, std::fs::File::open(pack.path())?);
    // read the header to avoid the 'P' in 'PACK' decoding as an entry header
    let mut head = [0u8; 12];
    std::io::Read::read_exact(&mut reader, &mut head)
        .map_err(|error| PackError::Pack(error.to_string()))?;
    let num_objects = pack_object_count(&head)?;
    if num_objects > limits.max_objects {
        return Err(PackError::LimitExceeded(PackLimit::Objects));
    }
    let hash_len = kind.len_in_bytes();

    let mut parked = Vec::new();
    let mut scratch: Vec<u8> = Vec::new();
    let mut offset = PackOffset::new(12);
    let mut total = 0u64;

    for _ in 0..num_objects.get() {
        // first we check the size so we can bail early if its an evil pack
        // and is lying about its size
        let entry = Entry::from_read(&mut reader, offset.get(), hash_len)
            .map_err(|error| PackError::Pack(error.to_string()))?;
        if limits.max_object_bytes.exceeded_by(entry.decompressed_size) {
            return Err(PackError::LimitExceeded(PackLimit::ObjectBytes));
        }
        total = total
            .checked_add(entry.decompressed_size)
            .ok_or_else(|| malformed("decompressed size overflow"))?;
        if limits.max_total_bytes.exceeded_by(total) {
            return Err(PackError::LimitExceeded(PackLimit::TotalBytes));
        }

        scratch.clear();
        let compressed_size = inflate_from(&mut reader, entry.decompressed_size, &mut scratch)?;

        let raw = Raw {
            offset,
            header: entry.header,
            data_start: entry.data_offset,
            compressed_size,
            decompressed_size: entry.decompressed_size,
        };
        match resolve_one(&raw, &scratch, odb, done, by_oid, limits)? {
            Some((object_kind, data, depth)) => {
                commit(
                    object_kind,
                    data.as_ref(),
                    depth,
                    raw.offset,
                    odb,
                    done,
                    by_oid,
                )?;
            }
            None => parked.push(raw),
        }

        offset = PackOffset::new(entry.data_offset + compressed_size);
    }
    Ok(parked)
}

fn inflate_entry(pack: &gix_pack::data::File, raw: &Raw) -> Result<Vec<u8>, PackError> {
    let mut compressed = Vec::new();
    if !pack.read_into(
        raw.data_start..raw.data_start + raw.compressed_size,
        &mut compressed,
    ) {
        return Err(malformed("entry body past pack end"));
    }
    let mut data = Vec::new();
    inflate_into(&compressed, raw.decompressed_size, &mut data)?;
    Ok(data)
}

fn commit(
    object_kind: Kind,
    data: &[u8],
    depth: DeltaDepth,
    offset: PackOffset,
    odb: &gix::odb::Handle,
    done: &mut HashMap<PackOffset, Resolved>,
    by_oid: &mut HashMap<ObjectId, DeltaDepth>,
) -> Result<(), PackError> {
    let oid = odb
        .write_buf(object_kind, data)
        .map_err(|error| PackError::Pack(error.to_string()))?;
    by_oid.insert(oid, depth);
    done.insert(offset, Resolved { oid, depth });
    Ok(())
}

fn resolve_rounds(
    parked: &mut Vec<Raw>,
    pack: &gix_pack::data::File,
    odb: &gix::odb::Handle,
    done: &mut HashMap<PackOffset, Resolved>,
    by_oid: &mut HashMap<ObjectId, DeltaDepth>,
    limits: &PackLimits,
    rounds_left: Rounds,
) -> Result<(), PackError> {
    let pending: Vec<usize> = (0..parked.len())
        .filter(|index| !done.contains_key(&parked[*index].offset))
        .collect();
    if pending.is_empty() {
        return Ok(());
    }
    let Some(remaining) = rounds_left.next() else {
        return Err(PackError::LimitExceeded(PackLimit::DeltaDepth));
    };
    let progressed = pending.iter().try_fold(false, |progressed, &index| {
        let body = inflate_entry(pack, &parked[index])?;
        match resolve_one(&parked[index], &body, odb, done, by_oid, limits)? {
            Some((object_kind, data, depth)) => {
                commit(
                    object_kind,
                    data.as_ref(),
                    depth,
                    parked[index].offset,
                    odb,
                    done,
                    by_oid,
                )?;
                Ok::<_, PackError>(true)
            }
            None => Ok(progressed),
        }
    })?;
    if !progressed {
        return Err(malformed("pack contains unresolvable delta"));
    }
    resolve_rounds(parked, pack, odb, done, by_oid, limits, remaining)
}

type Unpacked<'a> = (Kind, Cow<'a, [u8]>, DeltaDepth);

fn apply_delta_checked(
    base_kind: Kind,
    base_data: &[u8],
    base_depth: DeltaDepth,
    delta: &[u8],
    limits: &PackLimits,
) -> Result<Unpacked<'static>, PackError> {
    let depth = base_depth.deeper();
    if depth.exceeds(limits.max_delta_depth) {
        return Err(PackError::LimitExceeded(PackLimit::DeltaDepth));
    }
    Ok((
        base_kind,
        Cow::Owned(apply_delta(base_data, delta, limits)?),
        depth,
    ))
}

fn resolve_one<'a>(
    raw: &Raw,
    body: &'a [u8],
    odb: &gix::odb::Handle,
    done: &HashMap<PackOffset, Resolved>,
    by_oid: &HashMap<ObjectId, DeltaDepth>,
    limits: &PackLimits,
) -> Result<Option<Unpacked<'a>>, PackError> {
    match &raw.header {
        Header::Commit | Header::Tree | Header::Blob | Header::Tag => {
            let object_kind = raw
                .header
                .as_kind()
                .ok_or_else(|| malformed("base entry has no object kind"))?;
            Ok(Some((object_kind, Cow::Borrowed(body), DeltaDepth::ZERO)))
        }
        Header::OfsDelta { base_distance } => {
            let base_offset = raw
                .offset
                .checked_sub_distance(*base_distance)
                .filter(|_| *base_distance != 0)
                .ok_or_else(|| malformed("ofs-delta base out of range"))?;
            match done.get(&base_offset) {
                Some(base) => {
                    let mut buf = Vec::new();
                    let found = odb
                        .try_find(&base.oid, &mut buf)
                        .map_err(|error| PackError::Pack(error.to_string()))?
                        .ok_or_else(|| malformed("ofs-delta base missing from odb"))?;
                    apply_delta_checked(found.kind, found.data, base.depth, body, limits).map(Some)
                }
                None => Ok(None),
            }
        }
        Header::RefDelta { base_id } => {
            let base_depth = by_oid.get(base_id).copied();
            let mut buf = Vec::new();
            match odb
                .try_find(base_id, &mut buf)
                .map_err(|error| PackError::Pack(error.to_string()))?
            {
                Some(base) => apply_delta_checked(
                    base.kind,
                    base.data,
                    base_depth.unwrap_or(DeltaDepth::ZERO),
                    body,
                    limits,
                )
                .map(Some),
                None => Ok(None),
            }
        }
    }
}

enum Op<'a> {
    Copy { start: usize, len: usize },
    Insert(&'a [u8]),
}

fn read_varint(delta: &[u8], pos: &mut usize) -> Result<u64, PackError> {
    let mut shift = 0u32;
    let mut value = 0u64;
    loop {
        let byte = *delta
            .get(*pos)
            .ok_or_else(|| malformed("delta size header truncated"))?;
        *pos += 1;
        value |= u64::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        if shift >= u64::BITS {
            return Err(malformed("delta size header overflows"));
        }
    }
}

fn assemble(
    cmd: u8,
    bit_base: u32,
    count: u32,
    delta: &[u8],
    pos: &mut usize,
) -> Result<u64, PackError> {
    (0..count).try_fold(0u64, |acc, index| {
        if cmd & (1 << (bit_base + index)) == 0 {
            return Ok(acc);
        }
        let byte = *delta
            .get(*pos)
            .ok_or_else(|| malformed("delta copy operand truncated"))?;
        *pos += 1;
        Ok(acc | (u64::from(byte) << (8 * index)))
    })
}

fn ops<'a>(delta: &'a [u8]) -> impl Iterator<Item = Result<Op<'a>, PackError>> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        (pos < delta.len()).then(|| {
            let cmd = delta[pos];
            pos += 1;
            if cmd & 0x80 != 0 {
                let offset = assemble(cmd, 0, 4, delta, &mut pos)?;
                let raw_size = assemble(cmd, 4, 3, delta, &mut pos)?;
                let size = if raw_size == 0 { 0x10000 } else { raw_size };
                Ok(Op::Copy {
                    start: offset as usize,
                    len: size as usize,
                })
            } else if cmd != 0 {
                let len = cmd as usize;
                let bytes = delta
                    .get(pos..pos + len)
                    .ok_or_else(|| malformed("delta insert truncated"))?;
                pos += len;
                Ok(Op::Insert(bytes))
            } else {
                Err(malformed("delta uses reserved opcode 0"))
            }
        })
    })
}

fn apply_delta(base: &[u8], delta: &[u8], limits: &PackLimits) -> Result<Vec<u8>, PackError> {
    let mut pos = 0usize;
    let base_size = read_varint(delta, &mut pos)?;
    if base_size as usize != base.len() {
        return Err(malformed("delta base size doesn't match its base object"));
    }
    let target_size = read_varint(delta, &mut pos)?;
    if limits.max_object_bytes.exceeded_by(target_size) {
        return Err(PackError::LimitExceeded(PackLimit::ObjectBytes));
    }
    let out = ops(&delta[pos..]).try_fold(Vec::new(), |mut out, op| {
        match op? {
            Op::Copy { start, len } => {
                let end = start
                    .checked_add(len)
                    .ok_or_else(|| malformed("delta copy range overflows"))?;
                out.extend_from_slice(
                    base.get(start..end)
                        .ok_or_else(|| malformed("delta copy reads past base"))?,
                );
            }
            Op::Insert(bytes) => out.extend_from_slice(bytes),
        }
        Ok::<_, PackError>(out)
    })?;
    if out.len() as u64 != target_size {
        return Err(malformed("delta produced wrong target size"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_delta_reconstructs_copy_and_insert() {
        let base = b"hello world";
        let delta = [0x0b, 0x06, 0x90, 0x05, 0x01, b'!'];
        assert_eq!(
            apply_delta(base, &delta, &PackLimits::default()).unwrap(),
            b"hello!"
        );
    }

    #[test]
    fn apply_delta_rejects_a_base_size_mismatch() {
        let delta = [0x05, 0x00];
        assert!(apply_delta(b"hi", &delta, &PackLimits::default()).is_err());
    }

    #[test]
    fn apply_delta_rejects_a_copy_past_the_base() {
        let delta = [0x02, 0x10, 0x90, 0xff];
        assert!(apply_delta(b"hi", &delta, &PackLimits::default()).is_err());
    }

    #[test]
    fn apply_delta_rejects_a_truncated_insert() {
        let delta = [0x02, 0x05, 0x05, b'a', b'b'];
        assert!(apply_delta(b"hi", &delta, &PackLimits::default()).is_err());
    }

    #[test]
    fn apply_delta_rejects_the_reserved_opcode() {
        let delta = [0x02, 0x00, 0x00];
        assert!(apply_delta(b"hi", &delta, &PackLimits::default()).is_err());
    }

    #[test]
    fn apply_delta_rejects_a_truncated_size_header() {
        let delta = [0x80];
        assert!(apply_delta(b"", &delta, &PackLimits::default()).is_err());
    }
}

#[cfg(test)]
mod alloc_tests {
    //! these test that we are only unpacking objects one at a time.
    //! before resolve would have unpacked all of them and kept them around.
    //! that's the main thing but also checking for lying pack sizes..

    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::path::Path;

    use super::*;
    use crate::error::PackLimit;
    use crate::ids::MaxObjectBytes;
    use gix::objs::Find;

    thread_local! {
        static LIVE: Cell<u64> = const { Cell::new(0) };
        static PEAK: Cell<u64> = const { Cell::new(0) };
        static MARK: Cell<u64> = const { Cell::new(0) };
    }

    fn note(live: u64) {
        let _ = PEAK.try_with(|p| p.set(p.get().max(live)));
    }

    // we have a counting allocator so we can see whats being asked for
    struct Counting;

    // None once the thread is being torn down
    fn grow(bytes: usize) -> Option<u64> {
        LIVE.try_with(|n| {
            let live = n.get().saturating_add(bytes as u64);
            n.set(live);
            live
        })
        .ok()
    }

    fn shrink(bytes: usize) {
        let _ = LIVE.try_with(|n| n.set(n.get().saturating_sub(bytes as u64)));
    }

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let ptr = unsafe { System.alloc(layout) };
            if !ptr.is_null() {
                grow(layout.size()).map(note);
            }
            ptr
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            shrink(layout.size());
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let ptr = unsafe { System.realloc(ptr, layout, new_size) };
            if !ptr.is_null() {
                shrink(layout.size());
                grow(new_size).map(note);
            }
            ptr
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    fn live() -> u64 {
        LIVE.try_with(|n| n.get()).unwrap_or(0)
    }

    fn mark() {
        let here = live();
        let _ = MARK.try_with(|m| m.set(here));
        note(here);
    }

    fn peak_since_mark() -> u64 {
        PEAK.try_with(|p| p.get())
            .unwrap_or(0)
            .saturating_sub(MARK.try_with(|m| m.get()).unwrap_or(0))
    }

    const SMALL: u64 = 2 * 1024 * 1024;
    const BIG: u64 = 3 * 1024 * 1024 * 1024;
    const MEDIUM: u64 = 256 * 1024 * 1024;

    fn entry_header(object_type: u8, size: u64) -> Vec<u8> {
        let mut out = Vec::new();
        let mut byte = ((object_type & 0x7) << 4) | ((size & 0x0f) as u8);
        let mut rest = size >> 4;
        loop {
            if rest == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
            byte = (rest & 0x7f) as u8;
            rest >>= 7;
        }
        out
    }

    fn varint(value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        let mut rest = value;
        loop {
            let byte = (rest & 0x7f) as u8;
            rest >>= 7;
            if rest == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
        out
    }

    fn pack_declaring(num_objects: u32, entries: Vec<u8>) -> Vec<u8> {
        let mut pack = Vec::new();
        pack.extend_from_slice(b"PACK");
        pack.extend_from_slice(&2u32.to_be_bytes());
        pack.extend_from_slice(&num_objects.to_be_bytes());
        pack.extend_from_slice(&entries);
        let mut hasher = gix_hash::hasher(gix::hash::Kind::Sha1);
        hasher.update(&pack);
        pack.extend_from_slice(hasher.try_finalize().expect("pack hash").as_slice());
        pack
    }

    /// 41 bytes that say "I am `size` bytes long please believe me"
    fn lying_pack(size: u64) -> Vec<u8> {
        let mut entry = entry_header(3, size);
        entry.extend_from_slice(&[0x78, 0x9c, 0x00, 0x00]);
        pack_declaring(1, entry)
    }

    fn blob_content(index: u8, len: usize) -> Vec<u8> {
        let mut plain = vec![index; len];
        plain[..8].copy_from_slice(&(index as u64).to_le_bytes());
        plain
    }

    fn zlib(plain: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(plain).expect("compress");
        encoder.finish().expect("finish")
    }

    fn real_blob(index: u8, len: usize) -> Vec<u8> {
        let mut entry = entry_header(3, len as u64);
        entry.extend_from_slice(&zlib(&blob_content(index, len)));
        entry
    }

    fn lying_delta(distance: usize, base_len: usize, target: u64) -> Vec<u8> {
        assert!(
            distance < 128,
            "this helper only writes single-byte base distances"
        );
        let payload = [varint(base_len as u64), varint(target)].concat();
        let mut entry = entry_header(6, payload.len() as u64); // type 6 = ofs-delta
        entry.push(distance as u8);
        entry.extend_from_slice(&zlib(&payload));
        entry
    }

    fn stage(bytes: &[u8]) -> (tempfile::TempDir, gix_pack::data::File) {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path()).expect("objects dir");
        let path = dir.path().join("test.pack");
        std::fs::write(&path, bytes).expect("write pack");
        let file = gix_pack::data::File::at(&path, gix::hash::Kind::Sha1).expect("open pack");
        (dir, file)
    }

    fn expand(
        dir: &Path,
        file: &gix_pack::data::File,
        limits: &PackLimits,
    ) -> Result<(), PackError> {
        resolve(dir, file, limits, gix::hash::Kind::Sha1)
    }

    fn odb_at(path: &Path) -> gix::odb::Handle {
        gix::odb::at_opts(
            path,
            std::iter::empty(),
            gix::odb::store::init::Options {
                object_hash: gix::hash::Kind::Sha1,
                ..Default::default()
            },
        )
        .expect("odb")
    }

    #[test]
    fn the_size_in_a_pack_header_really_does_get_read() {
        let pack = lying_pack(BIG);
        let mut reader: &[u8] = &pack[12..pack.len() - 20];
        let entry = gix_pack::data::Entry::from_read(&mut reader, 12, 20)
            .expect("the entry header must parse");
        assert_eq!(
            entry.decompressed_size, BIG,
            "this number has to survive being read, or the rest of this proves nothing"
        );
    }

    #[test]
    fn a_pack_lying_about_a_huge_object_costs_us_nothing() {
        let (dir, file) = stage(&lying_pack(BIG));
        mark();
        let outcome = expand(dir.path(), &file, &PackLimits::default());
        let spent = peak_since_mark();
        assert!(
            outcome.is_err(),
            "a {}-byte pack that says {BIG} has to be turned away, got {:?}",
            file.data_len(),
            outcome.map(|_| ()).map_err(|e| e.to_string())
        );
        assert!(
            spent < SMALL,
            "a {}-byte pack used {spent} bytes when it said it was {BIG} bytes",
            file.data_len()
        );
    }

    #[test]
    fn a_pack_lying_about_a_medium_object_costs_us_nothing() {
        let (dir, file) = stage(&lying_pack(MEDIUM));
        mark();
        let _ = expand(dir.path(), &file, &PackLimits::default());
        let spent = peak_since_mark();
        assert!(
            spent < SMALL,
            "a {}-byte pack used {spent} bytes when it said it was {MEDIUM} bytes, \
             which fits under max_object_bytes so nothing else stops it",
            file.data_len()
        );
    }

    #[test]
    fn a_delta_lying_about_its_answer_costs_us_nothing() {
        let base_len = 32;
        let base = real_blob(3, base_len);
        let mut entries = base.clone();
        entries.extend_from_slice(&lying_delta(base.len(), base_len, BIG));
        let (dir, file) = stage(&pack_declaring(2, entries));

        mark();
        let outcome = expand(dir.path(), &file, &PackLimits::default());
        let spent = peak_since_mark();
        assert!(
            outcome.is_err(),
            "a delta that says {BIG} has to be turned away, got {:?}",
            outcome.map(|_| ()).map_err(|e| e.to_string())
        );
        assert!(spent < SMALL, "a delta that says {BIG} used {spent} bytes");
    }

    #[test]
    fn meter_does_not_believe_the_size_in_a_lying_pack() {
        for size in [BIG, MEDIUM] {
            let (_dir, file) = stage(&lying_pack(size));
            mark();
            let _ = crate::meter::meter_file(&file, &PackLimits::default(), gix::hash::Kind::Sha1);
            let spent = peak_since_mark();
            assert!(
                spent < SMALL,
                "a {}-byte pack used {spent} bytes when it said it was {size} bytes",
                file.data_len()
            );
        }
    }

    #[test]
    fn meter_turns_away_an_object_that_is_too_big() {
        let limits = PackLimits {
            max_object_bytes: MaxObjectBytes::new(1024),
            ..PackLimits::default()
        };
        let pack = pack_declaring(1, real_blob(7, 2048));
        mark();
        let outcome = crate::meter::meter_file(&stage(&pack).1, &limits, gix::hash::Kind::Sha1);
        let spent = peak_since_mark();
        assert!(
            matches!(
                outcome,
                Err(PackError::LimitExceeded(PackLimit::ObjectBytes))
            ),
            "this object is too big and has to be turned away, got {:?}",
            outcome.map(|_| ()).map_err(|e| e.to_string())
        );
        assert!(spent < SMALL, "turning it away used {spent} bytes");
    }

    #[test]
    fn meter_turns_away_a_pack_with_too_many_objects() {
        let pack = pack_declaring(u32::MAX, Vec::new());
        mark();
        let outcome = crate::meter::meter_file(
            &stage(&pack).1,
            &PackLimits::default(),
            gix::hash::Kind::Sha1,
        );
        let spent = peak_since_mark();
        assert!(
            matches!(outcome, Err(PackError::LimitExceeded(PackLimit::Objects))),
            "too many objects has to be turned away, got {:?}",
            outcome.map(|_| ()).map_err(|e| e.to_string())
        );
        assert!(spent < SMALL, "turning it away used {spent} bytes");
    }

    #[test]
    fn we_unpack_one_object_at_a_time_not_the_whole_pack() {
        const OBJECT: usize = 1024 * 1024;
        const COUNT: u32 = 16;

        let mut entries = Vec::new();
        for index in 0..COUNT {
            entries.extend_from_slice(&real_blob(index as u8, OBJECT));
        }
        let (dir, file) = stage(&pack_declaring(COUNT, entries));

        mark();
        let outcome = expand(dir.path(), &file, &PackLimits::default());
        let spent = peak_since_mark();

        assert!(
            outcome.is_ok(),
            "these are ordinary blobs, they have to unpack: {outcome:?}"
        );

        let odb = odb_at(dir.path());
        let mut buf = Vec::new();
        for index in 0..COUNT {
            let oid = gix::objs::compute_hash(
                gix::hash::Kind::Sha1,
                gix::object::Kind::Blob,
                &blob_content(index as u8, OBJECT),
            )
            .expect("hash");
            let found = odb
                .try_find(&oid, &mut buf)
                .expect("find")
                .expect("object written");
            assert_eq!(
                found.data.len(),
                OBJECT,
                "an object arrived as {} bytes, expected {OBJECT}",
                found.data.len()
            );
        }

        let whole_pack = u64::from(COUNT) * OBJECT as u64;
        eprintln!(
            "unpacked {COUNT} objects totalling {whole_pack} bytes; {spent} bytes at once at the worst"
        );
        assert!(
            spent < whole_pack / 4,
            "unpacking {COUNT} x {OBJECT}-byte objects used {spent} bytes at once, when \
             doing the whole lot at once would be {whole_pack}"
        );
    }
}
