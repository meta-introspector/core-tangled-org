use std::fmt::Write as _;
use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use gix_diff::blob::unified_diff::{ConsumeHunk, ContextSize, DiffLineKind, HunkHeader};
use gix_diff::blob::{Algorithm, Diff, InternedInput, UnifiedDiff};
use knot_types::{Oid, RepoPath};

use crate::base85;
use crate::error::{CoreError, backend};
use crate::objects::EntryKind;

const BINARY_SNIFF_BYTES: usize = 8000;
const BLOCK_HEADER_MAX: usize = "literal 18446744073709551615\n".len();
const BINARY_PATCH_HEADER: &str = "GIT binary patch\n";
pub const MAX_DIFF_BLOB_BYTES: u64 = 25 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineOp {
    Context,
    Delete,
    Add,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HunkLine {
    pub op: LineOp,
    pub text: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PatchRange {
    pub base: Option<Oid>,
    pub head: Oid,
}

// Just making sure a count in a start slot doesn't even compile.
knot_types::scalar_newtype! {
    pub struct LineNumber(u32);
    pub struct LineCount(u32);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: LineNumber,
    pub old_lines: LineCount,
    pub new_start: LineNumber,
    pub new_lines: LineCount,
    pub lines: Vec<HunkLine>,
}

impl Hunk {
    pub fn added(&self) -> LineCount {
        self.count(LineOp::Add)
    }

    pub fn deleted(&self) -> LineCount {
        self.count(LineOp::Delete)
    }

    fn count(&self, op: LineOp) -> LineCount {
        LineCount::new(
            self.lines
                .iter()
                .filter(|line| line.op == op)
                .count()
                .try_into()
                .unwrap_or(u32::MAX),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchStatus {
    Added,
    Deleted,
    Modified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinarySizes {
    pub old: u64,
    pub new: u64,
}

impl BinarySizes {
    pub fn of(old: &[u8], new: &[u8]) -> Self {
        Self {
            old: old.len() as u64,
            new: new.len() as u64,
        }
    }

    pub fn wire_bound(self) -> u64 {
        let block = |inflated: u64| {
            let deflated = inflated
                .saturating_add(inflated.div_ceil(8))
                .saturating_add(inflated.div_ceil(64))
                .saturating_add(11);
            base85::encoded_len(deflated).saturating_add(BLOCK_HEADER_MAX as u64 + 1)
        };
        block(self.old)
            .saturating_add(block(self.new))
            .saturating_add(BINARY_PATCH_HEADER.len() as u64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryBudget {
    Omit,
    Spend { remaining: u64, omitted: bool },
}

impl BinaryBudget {
    pub fn new(bytes: u64) -> Self {
        Self::Spend {
            remaining: bytes,
            omitted: false,
        }
    }

    pub fn omitted(self) -> bool {
        matches!(self, Self::Spend { omitted: true, .. })
    }

    pub fn admit(&mut self, sizes: BinarySizes) -> bool {
        match self {
            Self::Omit => false,
            Self::Spend { remaining, omitted } => match remaining.checked_sub(sizes.wire_bound()) {
                Some(rest) => {
                    *remaining = rest;
                    true
                }
                None => {
                    *omitted = true;
                    false
                }
            },
        }
    }
}

fn literal_block(content: &[u8], out: &mut String) -> Result<(), CoreError> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(content).map_err(backend)?;
    writeln!(out, "literal {}", content.len()).expect("formatting into a String never fails");
    base85::encode(&encoder.finish().map_err(backend)?, out);
    out.push('\n');
    Ok(())
}

pub fn encode_binary(old: &[u8], new: &[u8]) -> Result<BinaryDiff, CoreError> {
    let mut text = String::from(BINARY_PATCH_HEADER);
    literal_block(new, &mut text)?;
    literal_block(old, &mut text)?;
    Ok(BinaryDiff::Encoded {
        sizes: BinarySizes::of(old, new),
        text,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BinaryDiff {
    Encoded { sizes: BinarySizes, text: String },
    Omitted(BinarySizes),
    Unchanged(u64),
}

impl BinaryDiff {
    pub fn sizes(&self) -> BinarySizes {
        match self {
            Self::Encoded { sizes, .. } | Self::Omitted(sizes) => *sizes,
            Self::Unchanged(bytes) => BinarySizes {
                old: *bytes,
                new: *bytes,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchBody {
    Text(Vec<Hunk>),
    Binary(BinaryDiff),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePatch {
    pub status: PatchStatus,
    pub path: RepoPath,
    pub old_oid: Oid,
    pub new_oid: Oid,
    pub old_kind: Option<EntryKind>,
    pub new_kind: Option<EntryKind>,
    pub body: PatchBody,
}

impl FilePatch {
    pub fn is_binary(&self) -> bool {
        matches!(self.body, PatchBody::Binary(_))
    }

    pub fn hunks(&self) -> &[Hunk] {
        match &self.body {
            PatchBody::Text(hunks) => hunks,
            PatchBody::Binary(_) => &[],
        }
    }
}

pub fn is_binary(content: &[u8]) -> bool {
    content[..content.len().min(BINARY_SNIFF_BYTES)].contains(&0)
}

struct CollectHunks {
    hunks: Vec<Hunk>,
}

impl ConsumeHunk for CollectHunks {
    type Out = Vec<Hunk>;

    fn consume_hunk(
        &mut self,
        header: HunkHeader,
        lines: &[(DiffLineKind, &[u8])],
    ) -> std::io::Result<()> {
        let map_op = |kind: DiffLineKind| match kind {
            DiffLineKind::Context => LineOp::Context,
            DiffLineKind::Remove => LineOp::Delete,
            DiffLineKind::Add => LineOp::Add,
        };
        let adjust = |start: u32, len: u32| {
            if len == 0 {
                start.saturating_sub(1)
            } else {
                start
            }
        };
        self.hunks.push(Hunk {
            old_start: LineNumber::new(adjust(header.before_hunk_start, header.before_hunk_len)),
            old_lines: LineCount::new(header.before_hunk_len),
            new_start: LineNumber::new(adjust(header.after_hunk_start, header.after_hunk_len)),
            new_lines: LineCount::new(header.after_hunk_len),
            lines: lines
                .iter()
                .map(|(kind, text)| HunkLine {
                    op: map_op(*kind),
                    text: text.to_vec(),
                })
                .collect(),
        });
        Ok(())
    }

    fn finish(self) -> Self::Out {
        self.hunks
    }
}

pub fn text_hunks(old: &[u8], new: &[u8]) -> Result<Vec<Hunk>, CoreError> {
    let input = InternedInput::new(old, new);
    let diff = Diff::compute(Algorithm::Histogram, &input);
    UnifiedDiff::new(
        &diff,
        &input,
        CollectHunks { hunks: Vec::new() },
        ContextSize::symmetrical(3),
    )
    .consume()
    .map_err(backend)
}

pub enum Side {
    Absent,
    Present { oid: Oid, kind: EntryKind },
}

impl Side {
    pub fn oid(&self, absent: Oid) -> Oid {
        match self {
            Side::Absent => absent,
            Side::Present { oid, .. } => *oid,
        }
    }

    pub fn kind(&self) -> Option<EntryKind> {
        match self {
            Side::Absent => None,
            Side::Present { kind, .. } => Some(*kind),
        }
    }
}

pub fn subproject_line(oid: Oid) -> Vec<u8> {
    format!("Subproject commit {}\n", oid.to_hex()).into_bytes()
}


pub fn side_size(side: &Side, blob_size: Option<u64>) -> Option<u64> {
    match side {
        Side::Absent
        | Side::Present {
            kind: EntryKind::Tree,
            ..
        } => None,
        Side::Present {
            oid,
            kind: EntryKind::Commit,
        } => Some(subproject_line(*oid).len() as u64),
        Side::Present { .. } => blob_size,
    }
}

pub fn past_diff_budget(old: Option<u64>, new: Option<u64>) -> Option<BinarySizes> {
    let past = |bytes: Option<u64>| bytes.is_some_and(|bytes| bytes > MAX_DIFF_BLOB_BYTES);
    (past(old) || past(new)).then(|| BinarySizes {
        old: old.unwrap_or(0),
        new: new.unwrap_or(0),
    })
}

// whether a side's bytes come from a blob read, vs being synthesized
pub fn needs_blob(side: &Side) -> Option<Oid> {
    match side {
        Side::Present {
            oid,
            kind: EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link,
        } => Some(*oid),
        _ => None,
    }
}

pub fn synthesized_content(side: &Side) -> Vec<u8> {
    match side {
        Side::Present {
            oid,
            kind: EntryKind::Commit,
        } => subproject_line(*oid),
        _ => Vec::new(),
    }
}

pub fn patch_body(
    old: &Side,
    new: &Side,
    old_content: &[u8],
    new_content: &[u8],
    budget: &mut BinaryBudget,
) -> Result<PatchBody, CoreError> {
    let same_content = matches!(
        (old, new),
        (Side::Present { oid: before, .. }, Side::Present { oid: after, .. })
            if before == after
    );
    match is_binary(old_content) || is_binary(new_content) {
        true => {
            let sizes = BinarySizes::of(old_content, new_content);
            Ok(PatchBody::Binary(match same_content {
                true => BinaryDiff::Unchanged(sizes.new),
                false => match budget.admit(sizes) {
                    true => encode_binary(old_content, new_content)?,
                    false => BinaryDiff::Omitted(sizes),
                },
            }))
        }
        false => Ok(PatchBody::Text(text_hunks(old_content, new_content)?)),
    }
}

pub fn file_patch(
    status: PatchStatus,
    path: RepoPath,
    old: &Side,
    new: &Side,
    absent: Oid,
    body: PatchBody,
) -> FilePatch {
    FilePatch {
        status,
        path,
        old_oid: old.oid(absent),
        new_oid: new.oid(absent),
        old_kind: old.kind(),
        new_kind: new.kind(),
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_bound_covers_every_byte_the_patch_writes() {
        let payload = |len: usize, fill: fn(usize) -> u8| (0..len).map(fill).collect::<Vec<u8>>();
        [0usize, 1, 3, 4, 51, 52, 53, 1000, 65_536]
            .into_iter()
            .flat_map(|len| {
                let noise = payload(len, |index| (index as u8).wrapping_mul(37) ^ 0x5a);
                [(payload(len, |_| 0), noise.clone()), (noise, Vec::new())]
            })
            .for_each(|(old, new)| {
                let BinaryDiff::Encoded { sizes, text } = encode_binary(&old, &new).unwrap() else {
                    panic!("encode_binary returns Encoded for every payload");
                };
                assert!(
                    text.len() as u64 <= sizes.wire_bound(),
                    "payload of {} bytes: expected at most {}, wrote {}",
                    old.len().max(new.len()),
                    sizes.wire_bound(),
                    text.len()
                );
            });
    }

    #[test]
    fn the_budget_reports_the_first_payload_it_refuses() {
        let sizes = BinarySizes { old: 0, new: 4096 };
        let mut budget = BinaryBudget::new(sizes.wire_bound());
        assert!(budget.admit(sizes));
        assert!(
            !budget.omitted(),
            "omitted is false while admit returns true"
        );
        assert!(!budget.admit(sizes));
        assert!(budget.omitted(), "omitted is true once admit returns false");

        let mut omit = BinaryBudget::Omit;
        assert!(!omit.admit(sizes));
        assert!(
            !omit.omitted(),
            "omitted is false under Omit, where admit always returns false"
        );
    }
}
