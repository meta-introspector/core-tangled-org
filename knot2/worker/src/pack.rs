// git wire protocol v2 over smart http: pkt-lines, ls-refs, fetch, and the
// packfile that comes back. no gix-pack here: the vendored one is unix-only.

use std::collections::HashMap;
use std::io::Read;

use gix_hash::ObjectId;
use gix_object::Kind;
use knot_types::{Oid, RefName};

use crate::error::KnotError;
use crate::git::RefSnapshot;
use crate::odb::Fetched;

const FLUSH: &[u8] = b"0000";
const DELIM: &[u8] = b"0001";

fn malformed(what: impl std::fmt::Display) -> KnotError {
    KnotError::upstream(format!("malformed git response: {what}"))
}

pub fn pkt_line(out: &mut Vec<u8>, line: &str) {
    out.extend_from_slice(format!("{:04x}", line.len() + 4).as_bytes());
    out.extend_from_slice(line.as_bytes());
}

pub enum Pkt<'a> {
    Flush,
    Delim,
    ResponseEnd,
    Data(&'a [u8]),
}

pub fn pkt_lines(mut input: &[u8]) -> impl Iterator<Item = Result<Pkt<'_>, KnotError>> {
    std::iter::from_fn(move || {
        if input.is_empty() {
            return None;
        }
        if input.len() < 4 {
            input = &[];
            return Some(Err(malformed("truncated pkt-line length")));
        }
        let len = match std::str::from_utf8(&input[..4])
            .ok()
            .and_then(|hex| usize::from_str_radix(hex, 16).ok())
        {
            Some(len) => len,
            None => {
                input = &[];
                return Some(Err(malformed("bad pkt-line length")));
            }
        };
        let pkt = match len {
            0 => Pkt::Flush,
            1 => Pkt::Delim,
            2 => Pkt::ResponseEnd,
            3 => {
                input = &[];
                return Some(Err(malformed("reserved pkt-line length")));
            }
            _ if len > input.len() => {
                input = &[];
                return Some(Err(malformed("pkt-line runs past the body")));
            }
            _ => Pkt::Data(&input[4..len]),
        };
        input = &input[len.max(4)..];
        Some(Ok(pkt))
    })
}

pub fn ls_refs_request(object_format: &str) -> Vec<u8> {
    let mut out = Vec::new();
    pkt_line(&mut out, "command=ls-refs\n");
    pkt_line(&mut out, "agent=knot-worker/2\n");
    pkt_line(&mut out, &format!("object-format={object_format}\n"));
    out.extend_from_slice(DELIM);
    pkt_line(&mut out, "symrefs\n");
    pkt_line(&mut out, "peel\n");
    pkt_line(&mut out, "unborn\n");
    out.extend_from_slice(FLUSH);
    out
}

pub fn parse_ls_refs(body: &[u8]) -> Result<RefSnapshot, KnotError> {
    let mut snapshot = RefSnapshot::default();
    for pkt in pkt_lines(body) {
        let line = match pkt? {
            Pkt::Data(line) => line,
            Pkt::Flush | Pkt::Delim | Pkt::ResponseEnd => continue,
        };
        let line = std::str::from_utf8(line)
            .map_err(malformed)?
            .trim_end_matches('\n');
        if let Some(message) = line.strip_prefix("ERR ") {
            return Err(KnotError::upstream(format!("git remote refused ls-refs: {message}")));
        }
        let mut parts = line.split(' ');
        let (Some(target), Some(name)) = (parts.next(), parts.next()) else {
            return Err(malformed(format!("ls-refs line {line:?}")));
        };
        let symref = parts.find_map(|attr| attr.strip_prefix("symref-target:"));
        if name == "HEAD" {
            snapshot.head_symref = symref.and_then(|target| RefName::new(target.to_string()).ok());
            snapshot.head_target = match target {
                "unborn" => None,
                hex => Some(Oid::from_hex(hex).map_err(malformed)?),
            };
            continue;
        }
        if target == "unborn" {
            continue;
        }
        let oid = Oid::from_hex(target).map_err(malformed)?;
        if let Ok(name) = RefName::new(name.to_string()) {
            snapshot.refs.push((name, oid));
        }
    }
    snapshot
        .refs
        .sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    Ok(snapshot)
}

pub fn fetch_request(object_format: &str, wants: &[ObjectId], haves: &[ObjectId]) -> Vec<u8> {
    let mut out = Vec::new();
    pkt_line(&mut out, "command=fetch\n");
    pkt_line(&mut out, "agent=knot-worker/2\n");
    pkt_line(&mut out, &format!("object-format={object_format}\n"));
    out.extend_from_slice(DELIM);
    pkt_line(&mut out, "ofs-delta\n");
    pkt_line(&mut out, "no-progress\n");
    wants
        .iter()
        .for_each(|want| pkt_line(&mut out, &format!("want {want}\n")));
    haves
        .iter()
        .for_each(|have| pkt_line(&mut out, &format!("have {have}\n")));
    pkt_line(&mut out, "done\n");
    out.extend_from_slice(FLUSH);
    out
}

// the pack bytes from a v2 fetch response's packfile section
pub fn packfile_of(body: &[u8]) -> Result<Vec<u8>, KnotError> {
    let mut in_pack = false;
    let mut pack = Vec::new();
    for pkt in pkt_lines(body) {
        match pkt? {
            Pkt::Data(line) if !in_pack => {
                if line.starts_with(b"ERR ") {
                    return Err(KnotError::upstream(format!(
                        "git remote refused fetch: {}",
                        String::from_utf8_lossy(&line[4..])
                    )));
                }
                if line == b"packfile\n" || line == b"packfile" {
                    in_pack = true;
                }
            }
            Pkt::Data(line) => match line.split_first() {
                Some((1, data)) => pack.extend_from_slice(data),
                Some((2, _)) => {}
                Some((3, message)) => {
                    return Err(KnotError::upstream(format!(
                        "git remote failed fetch: {}",
                        String::from_utf8_lossy(message)
                    )));
                }
                _ => return Err(malformed("unknown sideband channel")),
            },
            Pkt::Flush | Pkt::Delim | Pkt::ResponseEnd => {}
        }
    }
    match in_pack {
        true => Ok(pack),
        false => Err(malformed("fetch response had no packfile section")),
    }
}

enum Entry {
    Base(Kind, Vec<u8>),
    OfsDelta(usize, Vec<u8>),
    RefDelta(ObjectId, Vec<u8>),
}

fn kind_of(code: u8) -> Option<Kind> {
    match code {
        1 => Some(Kind::Commit),
        2 => Some(Kind::Tree),
        3 => Some(Kind::Blob),
        4 => Some(Kind::Tag),
        _ => None,
    }
}

fn inflate(input: &[u8], size: usize) -> Result<(Vec<u8>, usize), KnotError> {
    let mut decoder = flate2::bufread::ZlibDecoder::new(input);
    let mut out = Vec::with_capacity(size);
    decoder.read_to_end(&mut out).map_err(malformed)?;
    if out.len() != size {
        return Err(malformed("pack entry inflated to the wrong size"));
    }
    Ok((out, decoder.total_in() as usize))
}

fn varint(bytes: &[u8], at: &mut usize) -> Result<usize, KnotError> {
    let mut value = 0usize;
    let mut shift = 0;
    loop {
        let byte = *bytes.get(*at).ok_or_else(|| malformed("delta header ran out"))?;
        *at += 1;
        value |= ((byte & 0x7f) as usize) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
}

fn apply_delta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, KnotError> {
    let mut at = 0;
    let base_len = varint(delta, &mut at)?;
    let result_len = varint(delta, &mut at)?;
    if base_len != base.len() {
        return Err(malformed("delta base size mismatch"));
    }
    let mut out = Vec::with_capacity(result_len);
    while at < delta.len() {
        let op = delta[at];
        at += 1;
        if op & 0x80 != 0 {
            let mut offset = 0usize;
            let mut size = 0usize;
            for bit in 0..4 {
                if op & (1 << bit) != 0 {
                    offset |= (*delta.get(at).ok_or_else(|| malformed("delta copy"))? as usize) << (8 * bit);
                    at += 1;
                }
            }
            for bit in 0..3 {
                if op & (1 << (4 + bit)) != 0 {
                    size |= (*delta.get(at).ok_or_else(|| malformed("delta copy"))? as usize) << (8 * bit);
                    at += 1;
                }
            }
            if size == 0 {
                size = 0x10000;
            }
            let chunk = base
                .get(offset..offset + size)
                .ok_or_else(|| malformed("delta copy out of range"))?;
            out.extend_from_slice(chunk);
        } else if op != 0 {
            let chunk = delta
                .get(at..at + op as usize)
                .ok_or_else(|| malformed("delta insert out of range"))?;
            out.extend_from_slice(chunk);
            at += op as usize;
        } else {
            return Err(malformed("reserved delta opcode"));
        }
    }
    if out.len() != result_len {
        return Err(malformed("delta result size mismatch"));
    }
    Ok(out)
}

// every object in `pack`, deltas resolved against the pack itself or `known`
pub fn unpack(
    pack: &[u8],
    hash: gix_hash::Kind,
    mut known: impl FnMut(&ObjectId) -> Option<(Kind, Vec<u8>)>,
) -> Result<Vec<Fetched>, KnotError> {
    if pack.len() < 12 || &pack[..4] != b"PACK" {
        return Err(malformed("missing pack header"));
    }
    let version = u32::from_be_bytes(pack[4..8].try_into().expect("four bytes"));
    if version != 2 && version != 3 {
        return Err(malformed(format!("pack version {version}")));
    }
    let count = u32::from_be_bytes(pack[8..12].try_into().expect("four bytes")) as usize;
    let mut at = 12;
    let mut entries: Vec<(usize, Entry)> = Vec::with_capacity(count);
    for _ in 0..count {
        let start = at;
        let mut byte = *pack.get(at).ok_or_else(|| malformed("pack truncated"))?;
        at += 1;
        let code = (byte >> 4) & 0x7;
        let mut size = (byte & 0x0f) as usize;
        let mut shift = 4;
        while byte & 0x80 != 0 {
            byte = *pack.get(at).ok_or_else(|| malformed("pack truncated"))?;
            at += 1;
            size |= ((byte & 0x7f) as usize) << shift;
            shift += 7;
        }
        let entry = match code {
            6 => {
                let mut byte = *pack.get(at).ok_or_else(|| malformed("pack truncated"))?;
                at += 1;
                let mut back = (byte & 0x7f) as usize;
                while byte & 0x80 != 0 {
                    byte = *pack.get(at).ok_or_else(|| malformed("pack truncated"))?;
                    at += 1;
                    back = ((back + 1) << 7) | (byte & 0x7f) as usize;
                }
                let (data, used) = inflate(&pack[at..], size)?;
                at += used;
                Entry::OfsDelta(
                    start
                        .checked_sub(back)
                        .ok_or_else(|| malformed("ofs-delta before pack start"))?,
                    data,
                )
            }
            7 => {
                let len = hash.len_in_bytes();
                let base = ObjectId::try_from(
                    pack.get(at..at + len)
                        .ok_or_else(|| malformed("pack truncated"))?,
                )
                .map_err(malformed)?;
                at += len;
                let (data, used) = inflate(&pack[at..], size)?;
                at += used;
                Entry::RefDelta(base, data)
            }
            code => {
                let kind = kind_of(code).ok_or_else(|| malformed(format!("pack object type {code}")))?;
                let (data, used) = inflate(&pack[at..], size)?;
                at += used;
                Entry::Base(kind, data)
            }
        };
        entries.push((start, entry));
    }

    let by_offset: HashMap<usize, usize> = entries
        .iter()
        .enumerate()
        .map(|(index, (offset, _))| (*offset, index))
        .collect();
    let mut resolved: Vec<Option<(Kind, Vec<u8>)>> = vec![None; entries.len()];
    let mut by_id: HashMap<ObjectId, usize> = HashMap::new();

    // bases first, then deltas until nothing moves; delta chains resolve in a few passes
    let mut progressed = true;
    while progressed {
        progressed = false;
        for index in 0..entries.len() {
            if resolved[index].is_some() {
                continue;
            }
            let object = match &entries[index].1 {
                Entry::Base(kind, data) => Some((*kind, data.clone())),
                Entry::OfsDelta(base_offset, delta) => {
                    let base = by_offset
                        .get(base_offset)
                        .ok_or_else(|| malformed("ofs-delta base isn't an entry"))?;
                    match &resolved[*base] {
                        Some((kind, base)) => Some((*kind, apply_delta(base, delta)?)),
                        None => None,
                    }
                }
                Entry::RefDelta(base_id, delta) => {
                    let base = match by_id.get(base_id) {
                        Some(base) => resolved[*base].clone(),
                        None => known(base_id),
                    };
                    match base {
                        Some((kind, base)) => Some((kind, apply_delta(&base, delta)?)),
                        None => None,
                    }
                }
            };
            if let Some((kind, data)) = object {
                let id = gix_object::compute_hash(hash, kind, &data).map_err(malformed)?;
                by_id.insert(id, index);
                resolved[index] = Some((kind, data));
                progressed = true;
            }
        }
    }
    resolved
        .into_iter()
        .map(|object| {
            let (kind, data) = object.ok_or_else(|| malformed("delta base missing from pack"))?;
            let id = gix_object::compute_hash(hash, kind, &data).map_err(malformed)?;
            Ok(Fetched { id, kind, data })
        })
        .collect()
}
