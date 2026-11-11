use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use knot_types::{RepoDid, UnixMicros};
use sha2::{Digest, Sha256};

const SEGMENT_BYTES: u64 = 64 << 20;
const MAX_BODY_BYTES: usize = 16 << 20;
const CHECKSUM_BYTES: usize = 32;
const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const SUFFIX: &str = ".log";

fn segment_path(dir: &Path, first: UnixMicros) -> PathBuf {
    dir.join(format!("{:020}{SUFFIX}", first.get()))
}

fn segments(dir: &Path) -> io::Result<Vec<UnixMicros>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let name = entry?.file_name();
        if let Some(first) = name
            .to_str()
            .and_then(|name| name.strip_suffix(SUFFIX))
            .and_then(|seq| seq.parse::<u64>().ok())
        {
            found.push(UnixMicros::new(first));
        }
    }
    found.sort_unstable();
    Ok(found)
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

fn invalid(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

pub struct Entry {
    pub seq: UnixMicros,
    pub did: RepoDid,
    pub frame: bytes::Bytes,
}

fn fill(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<bool> {
    match reader.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

fn read_entry(reader: &mut impl Read) -> io::Result<Option<(Entry, u64)>> {
    let mut len = [0u8; 4];
    if !fill(reader, &mut len)? {
        return Ok(None);
    }
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_BODY_BYTES {
        return Err(invalid("a frame log entry is larger than any frame"));
    }
    let mut checksum = [0u8; CHECKSUM_BYTES];
    let mut body = vec![0u8; len];
    if !fill(reader, &mut checksum)? || !fill(reader, &mut body)? {
        return Ok(None);
    }
    if Sha256::digest(&body).as_slice() != checksum {
        return Err(invalid("a frame log entry doesn't match its checksum"));
    }
    Ok(Some((decode(body)?, (4 + CHECKSUM_BYTES + len) as u64)))
}

fn decode(body: Vec<u8>) -> io::Result<Entry> {
    let malformed = || invalid("a frame log entry is malformed");
    let seq = u64::from_be_bytes(body.get(..8).ok_or_else(malformed)?.try_into().unwrap());
    let did_len = u16::from_be_bytes(body.get(8..10).ok_or_else(malformed)?.try_into().unwrap());
    let did_end = 10 + did_len as usize;
    let did = std::str::from_utf8(body.get(10..did_end).ok_or_else(malformed)?)
        .ok()
        .and_then(|did| RepoDid::new(did).ok())
        .ok_or_else(malformed)?;
    Ok(Entry {
        seq: UnixMicros::new(seq),
        did,
        frame: bytes::Bytes::from(body).slice(did_end..),
    })
}

fn encode(seq: UnixMicros, did: &RepoDid, frame: &[u8], out: &mut Vec<u8>) -> io::Result<()> {
    let did = did.as_str();
    let mut body = Vec::with_capacity(10 + did.len() + frame.len());
    body.extend_from_slice(&seq.get().to_be_bytes());
    body.extend_from_slice(&(did.len() as u16).to_be_bytes());
    body.extend_from_slice(did.as_bytes());
    body.extend_from_slice(frame);
    if body.len() > MAX_BODY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a firehose frame is larger than the frame log takes",
        ));
    }
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&Sha256::digest(&body));
    out.extend_from_slice(&body);
    Ok(())
}

fn whole_prefix(file: &mut File) -> io::Result<(u64, Option<UnixMicros>)> {
    let mut reader = BufReader::new(file);
    let (mut whole, mut last) = (0u64, None);
    loop {
        match read_entry(&mut reader) {
            Ok(Some((entry, len))) => {
                whole += len;
                last = Some(entry.seq);
            }
            Ok(None) => return Ok((whole, last)),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok((whole, last)),
            Err(error) => return Err(error),
        }
    }
}

struct Segment {
    file: File,
    len: u64,
}

impl Segment {
    fn create(dir: &Path, first: UnixMicros) -> io::Result<Self> {
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(segment_path(dir, first))?;
        sync_dir(dir)?;
        Ok(Self { file, len: 0 })
    }

    fn recover(path: &Path) -> io::Result<(Self, Option<UnixMicros>)> {
        let mut file = OpenOptions::new().read(true).append(true).open(path)?;
        let (whole, last) = whole_prefix(&mut file)?;
        let len = file.metadata()?.len();
        if len != whole {
            tracing::warn!(
                path = %path.display(),
                cut = len - whole,
                "cutting a torn tail off the frame log"
            );
            file.set_len(whole)?;
            file.sync_all()?;
        }
        Ok((Self { file, len: whole }, last))
    }

    fn full(&self) -> bool {
        self.len >= SEGMENT_BYTES
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Err(error) = self
            .file
            .write_all(bytes)
            .and_then(|()| self.file.sync_data())
        {
            self.file.set_len(self.len)?;
            return Err(error);
        }
        self.len += bytes.len() as u64;
        Ok(())
    }
}

pub struct FrameLog {
    dir: PathBuf,
    open: Option<Segment>,
    last: Option<UnixMicros>,
}

impl FrameLog {
    pub fn open(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let Some(&newest) = segments(dir)?.last() else {
            return Ok(Self {
                dir: dir.to_owned(),
                open: None,
                last: None,
            });
        };
        let (segment, last) = Segment::recover(&segment_path(dir, newest))?;
        Ok(Self {
            dir: dir.to_owned(),
            open: Some(segment),
            last: Some(last.unwrap_or(newest)),
        })
    }

    pub fn last(&self) -> Option<UnixMicros> {
        self.last
    }

    pub(crate) fn append<'a>(
        &mut self,
        entries: impl IntoIterator<Item = (UnixMicros, &'a RepoDid, &'a [u8])>,
    ) -> io::Result<()> {
        let mut buffer = Vec::new();
        let mut seqs = None;
        for (seq, did, frame) in entries {
            encode(seq, did, frame, &mut buffer)?;
            seqs = Some((seqs.map_or(seq, |(first, _)| first), seq));
        }
        let Some((first, last)) = seqs else {
            return Ok(());
        };
        let mut segment = match self.open.take() {
            Some(segment) if !segment.full() => segment,
            _ => self.start_segment(first)?,
        };
        segment.append(&buffer)?;
        self.open = Some(segment);
        self.last = Some(last);
        Ok(())
    }

    fn start_segment(&self, first: UnixMicros) -> io::Result<Segment> {
        let segment = Segment::create(&self.dir, first)?;
        if let Err(error) = self.prune(first) {
            tracing::warn!(%error, "old frame log segments outlived their retention");
        }
        Ok(segment)
    }

    fn prune(&self, now: UnixMicros) -> io::Result<()> {
        let cutoff = UnixMicros::new(now.get().saturating_sub(RETENTION.as_micros() as u64));
        let found = segments(&self.dir)?;
        for pair in found.windows(2) {
            if pair[1] > cutoff {
                break;
            }
            std::fs::remove_file(segment_path(&self.dir, pair[0]))?;
        }
        Ok(())
    }
}

struct Batch {
    entries: Vec<Entry>,
    bytes: usize,
    max_events: usize,
    max_bytes: usize,
}

impl Batch {
    fn full(&self) -> bool {
        self.entries.len() >= self.max_events
            || (!self.entries.is_empty() && self.bytes >= self.max_bytes)
    }

    fn push(&mut self, entry: Entry) {
        self.bytes += entry.frame.len();
        self.entries.push(entry);
    }
}

pub struct LogReader {
    dir: PathBuf,
    segment: UnixMicros,
    offset: u64,
    after: UnixMicros,
}

impl LogReader {
    pub fn seek(dir: &Path, after: UnixMicros) -> io::Result<Option<(Self, UnixMicros)>> {
        let found = segments(dir)?;
        let Some(&oldest) = found.first() else {
            return Ok(None);
        };
        let at = found.partition_point(|first| *first <= after);
        Ok(Some((
            Self {
                dir: dir.to_owned(),
                segment: found[at.saturating_sub(1)],
                offset: 0,
                after,
            },
            oldest,
        )))
    }

    pub fn next_batch(&mut self, max_events: usize, max_bytes: usize) -> io::Result<Vec<Entry>> {
        let mut batch = Batch {
            entries: Vec::new(),
            bytes: 0,
            max_events,
            max_bytes,
        };
        loop {
            let later = self.later_segment()?;
            self.read_segment(&mut batch)?;
            if batch.full() {
                return Ok(batch.entries);
            }
            let Some(next) = later else {
                return Ok(batch.entries);
            };
            self.segment = next;
            self.offset = 0;
        }
    }

    fn later_segment(&self) -> io::Result<Option<UnixMicros>> {
        Ok(segments(&self.dir)?
            .into_iter()
            .find(|first| *first > self.segment))
    }

    fn read_segment(&mut self, batch: &mut Batch) -> io::Result<()> {
        let mut file = File::open(segment_path(&self.dir, self.segment))?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::new(file);
        while !batch.full() {
            let Some((entry, len)) = read_entry(&mut reader)? else {
                break;
            };
            self.offset += len;
            if entry.seq > self.after {
                self.after = entry.seq;
                batch.push(entry);
            }
        }
        Ok(())
    }
}
