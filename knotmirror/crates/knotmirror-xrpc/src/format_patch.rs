use std::io::{self, Write};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use fixedbitset::FixedBitSet;
use gix::ObjectId;
use gix::bstr::{BStr, ByteSlice as _};
use gix::diff::blob::sources::byte_lines;
use gix::diff::blob::{Algorithm, Hunk, InternedInput, diff_with_slider_heuristics};
use gix::object::tree::diff::ChangeDetached;
use gix::objs::tree::EntryKind;
use gix::prelude::ObjectIdExt as _;

use knot_git::limits::{ComparisonBudgetExceeded, Deadline};

use crate::diff::{self, DiffLimits, Side, sides};
use crate::error::XrpcError;

const CONTEXT: u32 = 3;
const STAT_WIDTH: usize = 72;
const HEADER_WIDTH: usize = 78;
const ENCODED_WIDTH: usize = 76;
const FUNCNAME_BYTES: usize = 80;
const MAX_DIFF_LINES: usize = 2_000_000;
// imara cannot interrupt a line diff once it starts
const MAX_COMPARISON_LINES: usize = 100_000;

pub(crate) const MAX_PATCH_COMMITS: usize = 100;
pub(crate) const PATCH_RANGE_BUDGET: Duration = Duration::from_secs(5);

/// merges are left out
pub(crate) fn series(
    repo: &gix::Repository,
    from: ObjectId,
    to: ObjectId,
    limit: usize,
    deadline: Instant,
) -> Result<Vec<ObjectId>, XrpcError> {
    let mut walk =
        crate::history::range_walk(repo, &[to], &[from], deadline, XrpcError::PatchTimeout)?;
    let mut commits = Vec::new();
    while let Some(info) = walk.next()? {
        if info.parent_ids.len() > 1 {
            continue;
        }
        if commits.len() == limit {
            return Err(XrpcError::PatchTooLarge { limit });
        }
        commits.push(info.id);
    }
    commits.reverse();
    Ok(commits)
}

pub(crate) fn write_series(
    repo: &gix::Repository,
    commits: &[ObjectId],
    signature: &str,
    max_blob_bytes: u64,
    deadline: Instant,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let deadline = Deadline(deadline);
    deadline.check()?;
    let ctx = Ctx {
        repo,
        max_blob_bytes,
        deadline,
    };
    // gix builds this from the whole HEAD tree in a bare repo, so once per series
    let mut cache = diff::resource_cache(repo, deadline)?;
    for (index, &commit) in commits.iter().enumerate() {
        deadline.check()?;
        if index > 0 {
            out.write_all(b"\n")?;
        }
        let number = (commits.len() > 1).then_some((index + 1, commits.len()));
        write_patch(&ctx, &mut cache, commit, number, out)?;
        deadline.check()?;
        write!(out, "-- \n{signature}\n\n")?;
    }
    Ok(())
}

fn write_patch(
    ctx: &Ctx<'_>,
    cache: &mut gix::diff::blob::Platform,
    id: ObjectId,
    number: Option<(usize, usize)>,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let repo = ctx.repo;
    let commit = repo.find_commit(id)?;
    let decoded = commit.decode()?;
    let author = decoded.author()?;

    let mut head = Vec::new();
    writeln!(head, "From {id} Mon Sep 17 00:00:00 2001").expect("vec write");
    write_from(&mut head, author.name, author.email);
    writeln!(head, "Date: {}", rfc2822_date(author.time)?).expect("vec write");
    write_message(&mut head, decoded.message, number);
    out.write_all(&head)?;

    let old_tree = match decoded.parents().next() {
        Some(parent) => diff::commit_tree(&repo.find_commit(parent)?)?,
        None => repo.empty_tree(),
    };
    let mut changes = diff::changed_files(
        repo,
        &old_tree,
        &diff::commit_tree(&commit)?,
        cache,
        DiffLimits {
            files: diff::MAX_DIFF_FILES,
            deadline: ctx.deadline,
        },
        Some(ctx.max_blob_bytes),
    )?;
    if changes.is_empty() {
        return Ok(());
    }
    changes.sort_by(|a, b| a.location().cmp(b.location()));

    out.write_all(b"---\n")?;
    let (stats, lines): (Vec<_>, Vec<_>) = changes
        .iter()
        .map(|change| file_stat(ctx, change))
        .collect::<anyhow::Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    write_stat(out, &stats)?;
    for change in &changes {
        ctx.deadline.check()?;
        write_summary(out, change)?;
    }
    out.write_all(b"\n")?;
    for (change, lines) in changes.iter().zip(&lines) {
        write_file_patch(ctx, change, lines.as_ref(), out)?;
    }
    Ok(())
}

fn write_from(buf: &mut Vec<u8>, name: &BStr, email: &BStr) {
    buf.extend_from_slice(b"From: ");
    let mut width = HEADER_WIDTH;
    if needs_rfc2047(name) {
        add_rfc2047(buf, name, true);
        width = ENCODED_WIDTH;
    } else if name.iter().copied().any(is_rfc822_special) {
        let mut quoted = vec![b'"'];
        for &byte in name.iter() {
            if byte == b'"' || byte == b'\\' {
                quoted.push(b'\\');
            }
            quoted.push(byte);
        }
        quoted.push(b'"');
        add_wrapped(buf, &quoted, -6, 1, HEADER_WIDTH);
    } else {
        add_wrapped(buf, name, -6, 1, HEADER_WIDTH);
    }
    if width < last_line_len(buf) + email.len() + 3 {
        buf.push(b'\n');
    }
    buf.extend_from_slice(b" <");
    buf.extend_from_slice(email);
    buf.extend_from_slice(b">\n");
}

/// like git, a broken zone like `+5785265` still shifts the time, past an int it is 0, minutes*60 wraps
fn rfc2822_date(raw: &str) -> anyhow::Result<String> {
    let mut fields = raw.split_ascii_whitespace();
    let seconds: i64 = fields
        .next()
        .and_then(|field| field.parse().ok())
        .unwrap_or(0);
    let zone = fields.next().map_or(0, leading_number);
    let zone = i32::try_from(zone)
        .ok()
        .filter(|zone| *zone != i32::MIN && *zone != i32::MAX)
        .unwrap_or(0);
    let minutes = zone.signum() * (zone.abs() / 100 * 60 + zone.abs() % 100);
    let local = seconds
        .checked_add(minutes.wrapping_mul(60).into())
        .and_then(|local| chrono::DateTime::from_timestamp(local, 0))
        .context("commit timestamp out of range")?
        .naive_utc();
    Ok(format!(
        "{} {zone:+05}",
        local.format("%a, %-d %b %Y %H:%M:%S")
    ))
}

fn leading_number(text: &str) -> i64 {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let end = digits
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(digits.len());
    let value: i64 = digits[..end].parse().unwrap_or(0);
    if text.starts_with('-') { -value } else { value }
}

fn write_message(buf: &mut Vec<u8>, message: &BStr, number: Option<(usize, usize)>) {
    let mut lines = message.lines_with_terminator().peekable();
    while lines.next_if(|line| trim_end(line).is_empty()).is_some() {}
    let mut title = Vec::new();
    for line in lines.by_ref() {
        let line = trim_end(line);
        if line.is_empty() {
            break;
        }
        if !title.is_empty() {
            title.push(b' ');
        }
        title.extend_from_slice(line);
    }

    match number {
        Some((nr, total)) => {
            let digits = decimal_width(total as u64);
            write!(buf, "Subject: [PATCH {nr:0digits$}/{total}] ").expect("vec write")
        }
        None => buf.extend_from_slice(b"Subject: [PATCH] "),
    }
    if needs_rfc2047(&title) {
        add_rfc2047(buf, &title, false);
    } else {
        let indent = -(last_line_len(buf) as isize);
        add_wrapped(buf, &title, indent, 1, HEADER_WIDTH);
    }
    buf.push(b'\n');
    if message.iter().any(|&byte| non_ascii(byte)) {
        buf.extend_from_slice(
            b"MIME-Version: 1.0\nContent-Type: text/plain; charset=UTF-8\nContent-Transfer-Encoding: 8bit\n",
        );
    }
    buf.push(b'\n');

    let body = buf.len();
    let mut first = true;
    for line in lines {
        let line = trim_end(line);
        if line.is_empty() && first {
            continue;
        }
        first = false;
        buf.extend_from_slice(line);
        buf.push(b'\n');
    }
    buf.truncate(trim_end(buf).len());
    buf.push(b'\n');
    if buf.len() <= body {
        buf.push(b'\n');
    }
}

fn non_ascii(byte: u8) -> bool {
    !byte.is_ascii() || byte == 0x1b
}

fn needs_rfc2047(text: &[u8]) -> bool {
    text.iter().any(|&byte| non_ascii(byte) || byte == b'\n') || text.windows(2).any(|w| w == b"=?")
}

fn is_rfc822_special(byte: u8) -> bool {
    b"()<>[]:;@,.\"\\".contains(&byte)
}

fn is_rfc2047_special(byte: u8, address: bool) -> bool {
    if non_ascii(byte) || !(byte.is_ascii_graphic() || byte == b' ') {
        return true;
    }
    if byte.is_ascii_whitespace() || matches!(byte, b'=' | b'?' | b'_') {
        return true;
    }
    address && !(byte.is_ascii_alphanumeric() || matches!(byte, b'!' | b'*' | b'+' | b'-' | b'/'))
}

/// a broken sequence steps one byte, like git's `mbs_chrlen()`
fn utf8_char_len(text: &[u8]) -> usize {
    match gix::bstr::decode_utf8(text) {
        (Some(_), len) => len,
        _ => 1,
    }
}

fn add_rfc2047(buf: &mut Vec<u8>, text: &[u8], address: bool) {
    const PREFIX: &[u8] = b"=?UTF-8?q?";
    let mut line_len = last_line_len(buf) + PREFIX.len();
    buf.extend_from_slice(PREFIX);
    let mut rest = text;
    while !rest.is_empty() {
        let len = utf8_char_len(rest);
        let (char, tail) = rest.split_at(len);
        rest = tail;
        let special = len > 1 || is_rfc2047_special(char[0], address);
        let encoded_len = if special { 3 * len } else { 1 };
        if line_len + encoded_len + 2 > ENCODED_WIDTH {
            buf.extend_from_slice(b"?=\n ");
            buf.extend_from_slice(PREFIX);
            line_len = PREFIX.len() + 1;
        }
        for &byte in char {
            if special {
                write!(buf, "={byte:02X}").expect("vec write");
            } else {
                buf.push(byte);
            }
        }
        line_len += encoded_len;
    }
    buf.extend_from_slice(b"?=");
}

fn last_line_len(buf: &[u8]) -> usize {
    buf.len()
        - buf
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |pos| pos + 1)
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

fn trim_end(text: &[u8]) -> &[u8] {
    let end = text
        .iter()
        .rposition(|&byte| !is_space(byte))
        .map_or(0, |pos| pos + 1);
    &text[..end]
}

/// negative `indent1` means that many columns of the first line are already used
fn add_wrapped(buf: &mut Vec<u8>, text: &[u8], indent1: isize, indent2: isize, width: usize) {
    let width = width as isize;
    let (mut bol, mut pos) = (0, 0);
    let mut indent = indent1;
    let mut w = indent1;
    let mut space = None;
    if indent1 < 0 {
        w = -indent1;
        space = Some(0);
    }
    loop {
        let c = text.get(pos).copied();
        if c.is_none_or(is_space) {
            if w <= width || space.is_none() {
                if c.is_none() && pos == bol {
                    return;
                }
                let start = match space {
                    Some(space) => space,
                    None => {
                        buf.extend(std::iter::repeat_n(b' ', indent.max(0) as usize));
                        bol
                    }
                };
                buf.extend_from_slice(&text[start..pos]);
                let Some(c) = c else { return };
                space = Some(pos);
                if c == b'\t' {
                    w |= 0x07;
                }
                w += 1;
                pos += 1;
            } else {
                buf.push(b'\n');
                let at = space.expect("checked above");
                pos = at + usize::from(text.get(at).copied().is_some_and(is_space));
                bol = pos;
                space = None;
                indent = indent2;
                w = indent2;
            }
            continue;
        }
        w += if c.is_some_and(|c| c < 0x20 || c == 0x7f) {
            -1
        } else {
            1
        };
        pos += 1;
    }
}

fn needs_quote(byte: u8) -> bool {
    !(0x20..0x7f).contains(&byte) || byte == b'"' || byte == b'\\'
}

fn quote_inner(out: &mut Vec<u8>, path: &[u8]) {
    for &byte in path {
        let escape = match byte {
            0x07 => b'a',
            0x08 => b'b',
            b'\t' => b't',
            b'\n' => b'n',
            0x0b => b'v',
            0x0c => b'f',
            b'\r' => b'r',
            b'"' | b'\\' => byte,
            _ if needs_quote(byte) => {
                write!(out, "\\{byte:03o}").expect("vec write");
                continue;
            }
            _ => {
                out.push(byte);
                continue;
            }
        };
        out.extend_from_slice(&[b'\\', escape]);
    }
}

fn quote(path: &[u8]) -> Vec<u8> {
    quote_prefixed(b"", path)
}

fn quote_prefixed(prefix: &[u8], path: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(prefix.len() + path.len() + 2);
    if prefix.iter().chain(path).copied().any(needs_quote) {
        out.push(b'"');
        quote_inner(&mut out, prefix);
        quote_inner(&mut out, path);
        out.push(b'"');
    } else {
        out.extend_from_slice(prefix);
        out.extend_from_slice(path);
    }
    out
}

/// shared prefix and suffix go outside the braces, `pfx{a => b}sfx`
fn rename_name(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut name = Vec::new();
    if a.iter().chain(b).copied().any(needs_quote) {
        name.extend(quote(a));
        name.extend_from_slice(b" => ");
        name.extend(quote(b));
        return name;
    }
    let mut pfx = 0;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x != y {
            break;
        }
        if *x == b'/' {
            pfx = i + 1;
        }
    }
    let adjust = usize::from(pfx > 0);
    let mut sfx = 0;
    let (mut i, mut j) = (a.len() as isize, b.len() as isize);
    let floor = (pfx - adjust) as isize;
    while floor <= i && floor <= j {
        let x = a.get(i as usize).copied().unwrap_or(0);
        let y = b.get(j as usize).copied().unwrap_or(0);
        if x != y {
            break;
        }
        if x == b'/' {
            sfx = a.len() - i as usize;
        }
        i -= 1;
        j -= 1;
    }
    let a_mid = a.len().saturating_sub(pfx + sfx);
    let b_mid = b.len().saturating_sub(pfx + sfx);
    let braces = pfx + sfx > 0;
    if braces {
        name.extend_from_slice(&a[..pfx]);
        name.push(b'{');
    }
    name.extend_from_slice(&a[pfx..pfx + a_mid]);
    name.extend_from_slice(b" => ");
    name.extend_from_slice(&b[pfx..pfx + b_mid]);
    if braces {
        name.push(b'}');
        name.extend_from_slice(&a[a.len() - sfx..]);
    }
    name
}

impl Side<'_> {
    fn octal(&self) -> u32 {
        u32::from(self.mode.value())
    }

    fn file_type(&self) -> u32 {
        self.octal() & 0o170000
    }
}

/// (similarity percent, is a copy)
fn rewrite(change: &ChangeDetached) -> Option<(u32, bool)> {
    match change {
        ChangeDetached::Rewrite { diff, copy, .. } => {
            Some((diff.map_or(100, |stats| percent(stats.similarity)), *copy))
        }
        _ => None,
    }
}

/// 53/100 as f32 times 100 floors to 52, so a percent that maps back to the same f32 is exact
fn percent(similarity: f32) -> u32 {
    let rounded = (similarity * 100.0).round();
    if rounded / 100.0 == similarity {
        rounded as u32
    } else {
        (f64::from(similarity) * 100.0) as u32
    }
}

enum Content {
    Text(Vec<u8>),
    /// None when the blob is too big to diff
    Binary {
        data: Option<Vec<u8>>,
        size: u64,
    },
}

impl Content {
    fn is_binary(&self) -> bool {
        matches!(self, Content::Binary { .. })
    }

    fn size(&self) -> u64 {
        match self {
            Content::Text(data) => data.len() as u64,
            Content::Binary { size, .. } => *size,
        }
    }

    fn data(&self) -> Option<&[u8]> {
        match self {
            Content::Text(data) => Some(data),
            Content::Binary { data, .. } => data.as_deref(),
        }
    }
}

struct Ctx<'a> {
    repo: &'a gix::Repository,
    max_blob_bytes: u64,
    deadline: Deadline,
}

impl Ctx<'_> {
    fn load(&self, side: Option<Side<'_>>) -> anyhow::Result<Content> {
        self.deadline.check()?;
        let Some(side) = side else {
            return Ok(Content::Text(Vec::new()));
        };
        if side.mode.kind() == EntryKind::Commit {
            return Ok(Content::Text(knot_git::subproject_line(side.id.into())));
        }
        let size = self.repo.find_header(side.id)?.size();
        if size > self.max_blob_bytes {
            return Ok(Content::Binary { data: None, size });
        }
        let data = self.repo.find_blob(side.id)?.detach().data;
        if knot_git::is_binary(&data) {
            Ok(Content::Binary {
                data: Some(data),
                size,
            })
        } else if byte_lines(&data).nth(MAX_DIFF_LINES).is_some() {
            Ok(Content::Binary { data: None, size })
        } else {
            Ok(Content::Text(data))
        }
    }
}

struct FileStat {
    name: Vec<u8>,
    added: u64,
    deleted: u64,
    binary: bool,
}

/// one bit per line, so the diff can wait for the stat without keeping the text
struct ChangedLines {
    removed: FixedBitSet,
    added: FixedBitSet,
}

impl ChangedLines {
    fn diff(old: &[u8], new: &[u8]) -> Self {
        let input = InternedInput::new(old, new);
        let diff = diff_with_slider_heuristics(Algorithm::Myers, &input);
        let mut lines = ChangedLines {
            removed: FixedBitSet::with_capacity(input.before.len()),
            added: FixedBitSet::with_capacity(input.after.len()),
        };
        let range = |range: std::ops::Range<u32>| range.start as usize..range.end as usize;
        for hunk in diff.hunks() {
            lines.removed.insert_range(range(hunk.before));
            lines.added.insert_range(range(hunk.after));
        }
        lines
    }

    fn hunks(&self) -> Vec<Hunk> {
        let (n1, n2) = (self.removed.len(), self.added.len());
        let (mut i, mut j) = (0, 0);
        let mut hunks = Vec::new();
        loop {
            let start = (i, j);
            while i < n1 && self.removed[i] {
                i += 1;
            }
            while j < n2 && self.added[j] {
                j += 1;
            }
            if (i, j) != start {
                hunks.push(Hunk {
                    before: start.0 as u32..i as u32,
                    after: start.1 as u32..j as u32,
                });
            }
            if i >= n1 && j >= n2 {
                return hunks;
            }
            i += 1;
            j += 1;
        }
    }
}

fn file_stat(
    ctx: &Ctx<'_>,
    change: &ChangeDetached,
) -> anyhow::Result<(FileStat, Option<ChangedLines>)> {
    let (old, new) = sides(change);
    let name = match (old, new, rewrite(change)) {
        (Some(old), Some(new), Some(_)) => rename_name(old.path, new.path),
        _ => quote(new.or(old).expect("a change has a side").path),
    };
    let same = old.zip(new).is_some_and(|(old, new)| old.id == new.id);
    let (old_content, new_content) = (ctx.load(old)?, ctx.load(new)?);
    let (added, deleted, lines) = match (&old_content, &new_content) {
        _ if same => (0, 0, None),
        (Content::Text(old), Content::Text(new)) => {
            if [old, new]
                .iter()
                .any(|data| byte_lines(data).nth(MAX_COMPARISON_LINES).is_some())
            {
                return Err(ComparisonBudgetExceeded.into());
            }
            let lines = ChangedLines::diff(old, new);
            (
                lines.added.count_ones(..) as u64,
                lines.removed.count_ones(..) as u64,
                Some(lines),
            )
        }
        _ => (new_content.size(), old_content.size(), None),
    };
    let stat = FileStat {
        name,
        added,
        deleted,
        binary: old_content.is_binary() || new_content.is_binary(),
    };
    Ok((stat, lines))
}

fn decimal_width(n: u64) -> usize {
    n.checked_ilog10().map_or(1, |digits| digits as usize + 1)
}

fn write_stat(out: &mut impl Write, stats: &[FileStat]) -> io::Result<()> {
    let mut max_change = 0;
    let mut max_len = 0;
    let mut number_width = 0;
    let mut bin_width = 0;
    for stat in stats {
        max_len = max_len.max(stat.name.len());
        if stat.binary {
            bin_width = bin_width.max(14 + decimal_width(stat.added) + decimal_width(stat.deleted));
            number_width = 3;
        } else {
            max_change = max_change.max(stat.added + stat.deleted);
        }
    }
    number_width = number_width.max(decimal_width(max_change));
    let width = STAT_WIDTH.max(16 + 6 + number_width);
    let max_change_width = max_change as usize;
    let mut graph_width = if max_change_width + 4 > bin_width {
        max_change_width
    } else {
        bin_width - 4
    };
    let mut name_width = max_len;
    if name_width + number_width + 6 + graph_width > width {
        let fair = (width * 3 / 8).saturating_sub(number_width + 6);
        if graph_width > fair {
            graph_width = fair.max(6);
        }
        if name_width > width.saturating_sub(number_width + 6 + graph_width) {
            name_width = width.saturating_sub(number_width + 6 + graph_width);
        } else {
            graph_width = width - number_width - 6 - name_width;
        }
    }

    let (mut adds, mut dels) = (0, 0);
    for stat in stats {
        let mut name: &[u8] = &stat.name;
        let mut prefix: &[u8] = b"";
        let mut len = name_width;
        if name_width < name.len() {
            prefix = b"...";
            len = len.saturating_sub(3);
            name = &name[name.len() - len..];
            if let Some(slash) = name.iter().position(|&byte| byte == b'/') {
                name = &name[slash..];
            }
        }
        let padding = len.saturating_sub(name.len());
        out.write_all(b" ")?;
        out.write_all(prefix)?;
        out.write_all(name)?;
        write!(out, "{:padding$} | ", "")?;
        if stat.binary {
            write!(out, "{:>number_width$}", "Bin")?;
            if stat.added != 0 || stat.deleted != 0 {
                write!(out, " {} -> {} bytes", stat.deleted, stat.added)?;
            }
            out.write_all(b"\n")?;
            continue;
        }
        adds += stat.added;
        dels += stat.deleted;
        let (mut add, mut del) = (stat.added, stat.deleted);
        if graph_width as u64 <= max_change {
            let scale = |it: u64| {
                if it == 0 {
                    0
                } else {
                    1 + it * (graph_width as u64 - 1) / max_change
                }
            };
            let mut total = scale(add + del);
            if total < 2 && add != 0 && del != 0 {
                total = 2;
            }
            if add < del {
                add = scale(add);
                del = total - add;
            } else {
                del = scale(del);
                add = total - del;
            }
        }
        let changed = stat.added + stat.deleted;
        write!(out, "{changed:>number_width$}")?;
        if changed != 0 {
            out.write_all(b" ")?;
        }
        out.write_all(&b"+".repeat(add as usize))?;
        out.write_all(&b"-".repeat(del as usize))?;
        out.write_all(b"\n")?;
    }

    let files = stats.len() as u64;
    write!(out, " {files} file{} changed", plural(files))?;
    if adds != 0 || dels == 0 {
        write!(out, ", {adds} insertion{}(+)", plural(adds))?;
    }
    if dels != 0 || adds == 0 {
        write!(out, ", {dels} deletion{}(-)", plural(dels))?;
    }
    out.write_all(b"\n")
}

fn plural(count: u64) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn write_summary(out: &mut impl Write, change: &ChangeDetached) -> io::Result<()> {
    let (old, new) = sides(change);
    match (old, new, rewrite(change)) {
        (None, Some(side), _) | (Some(side), None, _) => {
            let what = if old.is_none() { "create" } else { "delete" };
            write!(out, " {what} mode {:06o} ", side.octal())?;
            out.write_all(&quote(side.path))?;
            out.write_all(b"\n")
        }
        (Some(old), Some(new), Some((similarity, copy))) => {
            let what = if copy { "copy" } else { "rename" };
            write!(out, " {what} ")?;
            out.write_all(&rename_name(old.path, new.path))?;
            writeln!(out, " ({similarity}%)")?;
            if old.octal() != new.octal() {
                writeln!(
                    out,
                    " mode change {:06o} => {:06o}",
                    old.octal(),
                    new.octal()
                )?;
            }
            Ok(())
        }
        (Some(old), Some(new), None) if old.octal() != new.octal() => {
            write!(
                out,
                " mode change {:06o} => {:06o} ",
                old.octal(),
                new.octal()
            )?;
            out.write_all(&quote(new.path))?;
            out.write_all(b"\n")
        }
        _ => Ok(()),
    }
}

fn write_file_patch(
    ctx: &Ctx<'_>,
    change: &ChangeDetached,
    lines: Option<&ChangedLines>,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let (old, new) = sides(change);
    if let (Some(old), Some(new)) = (old, new)
        && old.file_type() != new.file_type()
    {
        // git shows a type change as a delete plus an add
        write_pair(ctx, Some(old), None, None, None, out)?;
        return write_pair(ctx, None, Some(new), None, None, out);
    }
    write_pair(ctx, old, new, rewrite(change), lines, out)
}

fn abbrev(repo: &gix::Repository, id: ObjectId, full: bool) -> String {
    if full {
        return id.to_string();
    }
    match id.attach(repo).shorten() {
        Ok(prefix) => prefix.to_string(),
        Err(_) => missing_abbrev(repo, id),
    }
}

/// a submodule commit isn't stored, so it gets the repo's length, longer while a stored id shares it
fn missing_abbrev(repo: &gix::Repository, id: ObjectId) -> String {
    let objects = repo.objects.packed_object_count().unwrap_or(0);
    let auto = (u64::BITS - objects.leading_zeros()).div_ceil(2).max(7) as usize;
    let configured = repo.config_snapshot().integer("core.abbrev");
    let full = id.kind().len_in_hex();
    let mut len = configured.map_or(auto, |len| (len.max(4) as usize).min(full));
    while len < full {
        let prefix = gix::hash::Prefix::new(&id, len).expect("length is in range");
        match repo.objects.lookup_prefix(prefix, None) {
            Ok(None) => break,
            _ => len += 1,
        }
    }
    id.to_hex_with_len(len).to_string()
}

fn write_pair(
    ctx: &Ctx<'_>,
    old: Option<Side<'_>>,
    new: Option<Side<'_>>,
    rewrite: Option<(u32, bool)>,
    lines: Option<&ChangedLines>,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let either = new.or(old).expect("a pair has a side");
    let a = quote_prefixed(b"a/", old.unwrap_or(either).path);
    let b = quote_prefixed(b"b/", new.unwrap_or(either).path);
    let (label_a, label_b) = (label(old, &a), label(new, &b));
    let (mut header, must_show_header) = pair_header(&a, &b, old, new, rewrite);
    let mut hunks = Vec::new();
    let ids = (old.map(|side| side.id), new.map(|side| side.id));
    if ids.0 != ids.1 {
        let (old_content, new_content) = (ctx.load(old)?, ctx.load(new)?);
        let binary = old_content.is_binary() || new_content.is_binary();
        let short = |id: Option<ObjectId>| id.map(|id| abbrev(ctx.repo, id, binary));
        let (short_a, short_b) = (short(ids.0), short(ids.1));
        let len = short_a.as_ref().or(short_b.as_ref()).map_or(0, String::len);
        let null = || {
            ObjectId::null(ctx.repo.object_hash())
                .to_hex_with_len(len)
                .to_string()
        };
        write!(
            header,
            "index {}..{}",
            short_a.unwrap_or_else(null),
            short_b.unwrap_or_else(null)
        )
        .expect("vec write");
        match (old, new) {
            (Some(old), Some(new)) if old.octal() == new.octal() => {
                writeln!(header, " {:06o}", old.octal()).expect("vec write")
            }
            _ => header.push(b'\n'),
        }

        let (Content::Text(old_text), Content::Text(new_text)) = (&old_content, &new_content)
        else {
            out.write_all(&header)?;
            return write_binary(out, &old_content, &new_content, label_a, label_b);
        };
        let diffed;
        let lines = match lines {
            Some(lines) => lines,
            // split halves get no precomputed lines
            None => {
                diffed = ChangedLines::diff(old_text, new_text);
                &diffed
            }
        };
        write_hunks(&mut hunks, old_text, new_text, lines);
    }
    if hunks.is_empty() {
        if must_show_header {
            out.write_all(&header)?;
        }
        return Ok(());
    }
    out.write_all(&header)?;
    for (marker, label) in [(&b"--- "[..], label_a), (&b"+++ "[..], label_b)] {
        out.write_all(marker)?;
        out.write_all(label)?;
        if label.contains(&b' ') {
            out.write_all(b"\t")?;
        }
        out.write_all(b"\n")?;
    }
    out.write_all(&hunks)?;
    Ok(())
}

fn label<'a>(side: Option<Side<'_>>, quoted: &'a [u8]) -> &'a [u8] {
    match side {
        Some(_) => quoted,
        None => b"/dev/null",
    }
}

/// the bool says if git prints it for a pair with no hunks
fn pair_header(
    a: &[u8],
    b: &[u8],
    old: Option<Side<'_>>,
    new: Option<Side<'_>>,
    rewrite: Option<(u32, bool)>,
) -> (Vec<u8>, bool) {
    let mut header = Vec::new();
    header.extend_from_slice(b"diff --git ");
    header.extend_from_slice(a);
    header.push(b' ');
    header.extend_from_slice(b);
    header.push(b'\n');
    let mut must_show_header = true;
    match (old, new) {
        (None, Some(new)) => {
            writeln!(header, "new file mode {:06o}", new.octal()).expect("vec write")
        }
        (Some(old), None) => {
            writeln!(header, "deleted file mode {:06o}", old.octal()).expect("vec write")
        }
        (Some(old), Some(new)) => {
            must_show_header = rewrite.is_some() || old.octal() != new.octal();
            if old.octal() != new.octal() {
                writeln!(
                    header,
                    "old mode {:06o}\nnew mode {:06o}",
                    old.octal(),
                    new.octal()
                )
                .expect("vec write");
            }
        }
        (None, None) => unreachable!("a pair has a side"),
    }
    if let (Some(old), Some(new), Some((similarity, copy))) = (old, new, rewrite) {
        let what = if copy { "copy" } else { "rename" };
        writeln!(header, "similarity index {similarity}%").expect("vec write");
        write!(header, "{what} from ").expect("vec write");
        header.extend(quote(old.path));
        write!(header, "\n{what} to ").expect("vec write");
        header.extend(quote(new.path));
        header.push(b'\n');
    }
    (header, must_show_header)
}

fn write_binary(
    out: &mut impl Write,
    old: &Content,
    new: &Content,
    label_a: &[u8],
    label_b: &[u8],
) -> anyhow::Result<()> {
    if let (Some(old), Some(new)) = (old.data(), new.data()) {
        let mut literals = String::new();
        knot_git::literal_block(new, &mut literals)?;
        knot_git::literal_block(old, &mut literals)?;
        out.write_all(b"GIT binary patch\n")?;
        out.write_all(literals.as_bytes())?;
    } else {
        out.write_all(b"Binary files ")?;
        out.write_all(label_a)?;
        out.write_all(b" and ")?;
        out.write_all(label_b)?;
        out.write_all(b" differ\n")?;
    }
    Ok(())
}

fn funcname(line: &[u8]) -> Option<&[u8]> {
    let first = *line.first()?;
    if !(first.is_ascii_alphabetic() || first == b'_' || first == b'$') {
        return None;
    }
    Some(trim_end(&line[..line.len().min(FUNCNAME_BYTES)]))
}

fn write_hunks(out: &mut Vec<u8>, old: &[u8], new: &[u8], lines: &ChangedLines) {
    let before: Vec<&[u8]> = byte_lines(old).collect();
    let after: Vec<&[u8]> = byte_lines(new).collect();
    let hunks = lines.hunks();
    let (n1, n2) = (before.len() as u32, after.len() as u32);

    let mut func: &[u8] = b"";
    let mut func_searched_to: i64 = -1;
    let mut i = 0;
    while i < hunks.len() {
        let mut j = i;
        while j + 1 < hunks.len() && hunks[j + 1].before.start - hunks[j].before.end <= 2 * CONTEXT
        {
            j += 1;
        }
        let (first, last) = (&hunks[i], &hunks[j]);
        let s1 = first.before.start.saturating_sub(CONTEXT);
        let s2 = first.after.start.saturating_sub(CONTEXT);
        let tail = CONTEXT.min(n1 - last.before.end).min(n2 - last.after.end);
        let (e1, e2) = (last.before.end + tail, last.after.end + tail);

        let mut line = i64::from(s1) - 1;
        while line != func_searched_to && line >= 0 {
            if let Some(found) = funcname(before[line as usize]) {
                func = found;
                break;
            }
            line -= 1;
        }
        func_searched_to = i64::from(s1) - 1;

        let mut header = Vec::with_capacity(128);
        header.extend_from_slice(b"@@ -");
        write_range(&mut header, s1, e1 - s1);
        header.extend_from_slice(b" +");
        write_range(&mut header, s2, e2 - s2);
        header.extend_from_slice(b" @@");
        if !func.is_empty() {
            header.push(b' ');
            let room = 127 - header.len();
            header.extend_from_slice(&func[..func.len().min(room)]);
        }
        header.push(b'\n');
        out.extend_from_slice(&header);

        let mut context_from = s2;
        for hunk in &hunks[i..=j] {
            for line in &after[context_from as usize..hunk.after.start as usize] {
                write_line(out, b' ', line);
            }
            for line in &before[hunk.before.start as usize..hunk.before.end as usize] {
                write_line(out, b'-', line);
            }
            for line in &after[hunk.after.start as usize..hunk.after.end as usize] {
                write_line(out, b'+', line);
            }
            context_from = hunk.after.end;
        }
        for line in &after[context_from as usize..e2 as usize] {
            write_line(out, b' ', line);
        }
        i = j + 1;
    }
}

fn write_range(out: &mut Vec<u8>, start: u32, len: u32) {
    write!(out, "{}", if len == 0 { start } else { start + 1 }).expect("vec write");
    if len != 1 {
        write!(out, ",{len}").expect("vec write");
    }
}

fn write_line(out: &mut Vec<u8>, marker: u8, line: &[u8]) {
    out.push(marker);
    out.extend_from_slice(line);
    if !line.ends_with(b"\n") {
        out.extend_from_slice(b"\n\\ No newline at end of file\n");
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::{Command, Stdio};

    use super::*;

    fn series(
        repo: &gix::Repository,
        from: ObjectId,
        to: ObjectId,
        limit: usize,
    ) -> Result<Vec<ObjectId>, XrpcError> {
        super::series(repo, from, to, limit, Instant::now() + PATCH_RANGE_BUDGET)
    }

    const SIGNATURE: &str = "test-signature";

    fn writer_deadline() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
        git_stdin(dir, args, b"")
    }

    fn git_stdin(dir: &Path, args: &[&str], input: &[u8]) -> Vec<u8> {
        let mut child = Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Ada Lövelace")
            .env("GIT_AUTHOR_EMAIL", "ada@example.com")
            .env("GIT_AUTHOR_DATE", "2024-01-02T03:04:05+0530")
            .env("GIT_COMMITTER_NAME", "c")
            .env("GIT_COMMITTER_EMAIL", "c@example.com")
            .env("GIT_COMMITTER_DATE", "2024-01-02T03:04:05+0530")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run git");
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    fn init() -> tempfile::TempDir {
        init_as("sha1")
    }

    fn init_as(object_format: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let format = format!("--object-format={object_format}");
        git(dir.path(), &["init", "-q", "-b", "main", &format]);
        dir
    }

    fn head(dir: &Path) -> ObjectId {
        let out = git(dir, &["rev-parse", "HEAD"]);
        ObjectId::from_hex(out.trim_ascii()).unwrap()
    }

    fn commit(dir: &Path, message: &str) -> ObjectId {
        git(dir, &["add", "-A"]);
        commit_index(dir, message)
    }

    fn commit_index(dir: &Path, message: &str) -> ObjectId {
        git(dir, &["commit", "-q", "--allow-empty", "-m", message]);
        head(dir)
    }

    fn write(dir: &Path, path: &str, contents: impl AsRef<[u8]>) {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    fn numbered(count: usize) -> String {
        (0..count).map(|i| format!("line {i}\n")).collect()
    }

    fn history(object_format: &str) -> (tempfile::TempDir, ObjectId, ObjectId) {
        let dir = init_as(object_format);
        let root = dir.path();
        write(
            root,
            "src/lib.rs",
            "fn main() {\n    one();\n    two();\n    three();\n    four();\n    five();\n    six();\n    seven();\n}\n\nfn other() {\n    a();\n    b();\n    c();\n    d();\n    e();\n}\n",
        );
        write(root, "a.txt", numbered(40));
        write(root, "gone.txt", "bye\n");
        write(root, "dir/moved.txt", numbered(10));
        write(root, "empty", "");
        let base = commit(root, "root");

        write(
            root,
            "src/lib.rs",
            "fn main() {\n    one();\n    two();\n    THREE();\n    four();\n    five();\n    six();\n    seven();\n}\n\nfn other() {\n    a();\n    b();\n    c();\n    D();\n    e();\n}\n",
        );
        write(
            root,
            "a.txt",
            numbered(40)
                .replace("line 5\n", "line five\n")
                .replace("line 30\n", ""),
        );
        write(root, "no newline.txt", "no newline");
        commit(
            root,
            "Ünïcode subject that is fairly long and goes on past the fold limit of seventy-six\n\nbody line   \n\n\nsecond paragraph\n",
        );

        std::fs::remove_file(root.join("gone.txt")).unwrap();
        std::fs::create_dir_all(root.join("dir/sub")).unwrap();
        git(root, &["mv", "dir/moved.txt", "dir/sub/moved.txt"]);
        git(root, &["mv", "empty", "dir/empty"]);
        std::fs::set_permissions(
            root.join("a.txt"),
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        write(root, "dir/é \"quoted\".txt", "hi\n");
        commit(
            root,
            "a plain ascii subject that is long enough that git has to wrap it onto the next header line\nwith a second title line",
        );

        git(root, &["checkout", "-q", "-b", "side"]);
        write(root, "side.txt", "side\n");
        commit(root, "side branch");
        git(root, &["checkout", "-q", "main"]);
        write(
            root,
            "a-very-long-directory-name/with-a-nested-path/and-a-long-file-name.txt",
            numbered(120),
        );
        git(root, &["mv", "dir/sub/moved.txt", "renamed.txt"]);
        write(
            root,
            "renamed.txt",
            numbered(10).replace("line 4\n", "line four\n"),
        );
        commit(root, "big file with a long name");
        git(
            root,
            &["merge", "-q", "--no-ff", "side", "-m", "merge side"],
        );

        std::fs::remove_file(root.join("src/lib.rs")).unwrap();
        std::os::unix::fs::symlink("target", root.join("src/lib.rs")).unwrap();
        git(root, &["add", "-A"]);
        let gitlink = head(root).to_string();
        git(
            root,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{gitlink},vendor"),
            ],
        );
        commit_index(root, "turn a file into a symlink and add a submodule");

        commit_index(root, "empty");
        let tip = head(root);
        (dir, base, tip)
    }

    fn ours(dir: &Path, from: ObjectId, to: ObjectId) -> Vec<u8> {
        let repo = gix::open(dir).unwrap();
        let commits = series(&repo, from, to, usize::MAX).unwrap();
        let mut out = Vec::new();
        write_series(
            &repo,
            &commits,
            SIGNATURE,
            u64::MAX,
            writer_deadline(),
            &mut out,
        )
        .unwrap();
        out
    }

    fn theirs(dir: &Path, from: ObjectId, to: ObjectId) -> Vec<u8> {
        let signature = format!("--signature={SIGNATURE}");
        git(
            dir,
            &[
                "format-patch",
                "--stdout",
                &signature,
                &format!("{from}..{to}"),
            ],
        )
    }

    fn assert_reads_like_git(dir: &Path, from: ObjectId, to: ObjectId) -> Vec<u8> {
        let ours = ours(dir, from, to);
        assert_eq!(ours.to_str_lossy(), theirs(dir, from, to).to_str_lossy());
        ours
    }

    #[test]
    fn a_range_reads_byte_for_byte_like_git_format_patch() {
        let (dir, base, tip) = history("sha1");
        assert_reads_like_git(dir.path(), base, tip);
    }

    #[test]
    fn a_sha256_range_reads_like_git_too() {
        let (dir, base, tip) = history("sha256");
        assert_eq!(tip.kind(), gix::hash::Kind::Sha256);
        assert_reads_like_git(dir.path(), base, tip);
    }

    #[test]
    fn a_single_commit_is_an_unnumbered_patch() {
        let (dir, base, _) = history("sha1");
        let repo = gix::open(dir.path()).unwrap();
        let first = repo.rev_parse_single("HEAD~5").unwrap().detach();
        let parent = repo.rev_parse_single("HEAD~6").unwrap().detach();
        assert_eq!(parent, base);
        let ours = assert_reads_like_git(dir.path(), parent, first);
        assert!(ours.starts_with(format!("From {first} ").as_bytes()));
        assert!(ours.contains_str("Subject: [PATCH] =?UTF-8?q?"));
    }

    #[test]
    fn an_empty_or_reversed_range_has_no_patches() {
        let (dir, base, tip) = history("sha1");
        let repo = gix::open(dir.path()).unwrap();
        assert!(series(&repo, tip, tip, 0).unwrap().is_empty());
        assert!(series(&repo, tip, base, 0).unwrap().is_empty());
        assert!(ours(dir.path(), tip, base).is_empty());
    }

    #[test]
    fn merges_are_left_out_of_the_series() {
        let (dir, base, tip) = history("sha1");
        let repo = gix::open(dir.path()).unwrap();
        let subjects: Vec<String> = series(&repo, base, tip, usize::MAX)
            .unwrap()
            .into_iter()
            .map(|id| {
                let commit = repo.find_commit(id).unwrap();
                commit.message().unwrap().summary().to_string()
            })
            .collect();
        assert_eq!(subjects.len(), 6);
        assert!(!subjects.iter().any(|subject| subject.starts_with("merge")));
        assert!(subjects.contains(&"side branch".to_owned()));
    }

    #[test]
    fn a_range_past_the_commit_limit_is_refused_before_any_patch() {
        let (dir, base, tip) = history("sha1");
        let repo = gix::open(dir.path()).unwrap();
        assert_eq!(series(&repo, base, tip, 6).unwrap().len(), 6);

        let refused = series(&repo, base, tip, 5).unwrap_err();
        assert!(matches!(refused, XrpcError::PatchTooLarge { limit: 5 }));
        let response = axum::response::IntoResponse::into_response(refused);
        assert_eq!(response.status(), axum::http::StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(response.headers()["content-type"], "application/json");
    }

    #[test]
    fn binary_changes_apply_with_git_am() {
        let dir = init();
        let root = dir.path();
        let blob: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        write(root, "bin.dat", &blob);
        write(root, "gone.bin", [0u8, 1, 2]);
        let base = commit(root, "root");
        write(root, "bin.dat", &blob[..3000]);
        write(root, "new.bin", [0u8; 100]);
        std::fs::remove_file(root.join("gone.bin")).unwrap();
        let tip = commit(root, "binary edits");

        let patch = ours(root, base, tip);
        let stat = "bin.dat  | Bin 4096 -> 3000 bytes";
        assert!(patch.contains_str(stat), "{}", patch.to_str_lossy());
        assert!(patch.contains_str("GIT binary patch\nliteral 3000\n"));

        let clone = tempfile::tempdir().unwrap();
        git(clone.path(), &["clone", "-q", root.to_str().unwrap(), "."]);
        git(clone.path(), &["checkout", "-q", &base.to_string()]);
        git_stdin(clone.path(), &["am", "-q"], &patch);
        let tree = |dir: &Path, rev: &str| git(dir, &["rev-parse", &format!("{rev}^{{tree}}")]);
        assert_eq!(tree(clone.path(), "HEAD"), tree(root, &tip.to_string()));
    }

    #[test]
    fn blobs_past_the_limit_are_named_but_not_inlined() {
        let dir = init();
        let root = dir.path();
        write(root, "big.txt", numbered(10));
        commit(root, "root");
        write(root, "big.txt", numbered(20));
        let tip = commit(root, "grow");

        let repo = gix::open(root).unwrap();
        let mut out = Vec::new();
        write_series(&repo, &[tip], SIGNATURE, 16, writer_deadline(), &mut out).unwrap();
        assert!(
            out.contains_str(" big.txt | Bin 70 -> 150 bytes\n"),
            "{}",
            out.to_str_lossy()
        );
        assert!(out.contains_str("Binary files a/big.txt and b/big.txt differ\n"));
    }

    #[test]
    fn text_past_the_line_limit_is_named_but_not_diffed() {
        let dir = init();
        let root = dir.path();
        write(root, "long.txt", "\n".repeat(MAX_COMPARISON_LINES));
        write(root, "longer.txt", "\n".repeat(MAX_DIFF_LINES + 1));
        let base = commit(root, "root");
        write(
            root,
            "long.txt",
            "\n".repeat(MAX_COMPARISON_LINES - 1) + "end\n",
        );
        write(root, "longer.txt", "\n".repeat(MAX_DIFF_LINES) + "end\n");
        let tip = commit(root, "grow");

        let out = ours(root, base, tip);
        let bytes = MAX_DIFF_LINES + 1;
        assert!(
            out.contains_str(format!(
                " longer.txt | Bin {bytes} -> {} bytes\n",
                bytes + 3
            )),
            "{}",
            out.to_str_lossy()
        );
        assert!(out.contains_str("Binary files a/longer.txt and b/longer.txt differ\n"));
        assert!(out.contains_str("--- a/long.txt\n+++ b/long.txt\n"));

        write(root, "long.txt", "\n".repeat(MAX_COMPARISON_LINES + 1));
        let over = commit(root, "exceed the text comparison budget");
        let repo = gix::open(root).unwrap();
        let error = write_series(
            &repo,
            &[over],
            SIGNATURE,
            u64::MAX,
            writer_deadline(),
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(error.is::<ComparisonBudgetExceeded>());
    }

    #[test]
    fn a_missing_submodule_commit_is_abbreviated_like_stored_objects() {
        let dir = init();
        let root = dir.path();
        git(root, &["config", "core.abbrev", "12"]);
        write(root, "a.txt", "a\n");
        let base = commit(root, "root");
        let missing = "0123456789abcdef0123456789abcdef01234567";
        git(
            root,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{missing},vendor"),
            ],
        );
        let tip = commit_index(root, "add a submodule");
        let ours = assert_reads_like_git(root, base, tip);
        assert!(ours.contains_str("index 000000000000..0123456789ab\n"));
    }

    #[test]
    fn an_expired_patch_writes_nothing() {
        let dir = init();
        let repo = gix::open(dir.path()).unwrap();
        let mut out = Vec::new();
        let missing = ObjectId::null(repo.object_hash());
        let error =
            write_series(&repo, &[missing], SIGNATURE, 1024, Instant::now(), &mut out).unwrap_err();
        assert!(error.is::<knot_git::limits::DeadlineExceeded>());
        assert!(out.is_empty());
    }

    #[test]
    fn oversized_rename_candidates_are_not_similarity_diffed() {
        let dir = init();
        let root = dir.path();
        write(root, "old", numbered(30));
        commit(root, "root");
        git(root, &["mv", "old", "new"]);
        write(root, "new", numbered(31));
        let tip = commit(root, "rename and edit");
        let repo = gix::open(root).unwrap();
        let mut out = Vec::new();
        let error =
            write_series(&repo, &[tip], SIGNATURE, 16, writer_deadline(), &mut out).unwrap_err();
        assert!(
            error.chain().any(|e| e.is::<ComparisonBudgetExceeded>()),
            "{error:#}"
        );
    }

    #[test]
    fn rename_budget_counts_only_remaining_pairs() {
        let dir = init();
        let root = dir.path();
        for i in 0..48 {
            write(
                root,
                &format!("old/{i}"),
                format!("file {i}\n{}", numbered(20)),
            );
        }
        let base = commit(root, "root");
        git(root, &["mv", "old", "new"]);
        write(root, "new/0", format!("file 0\n{}", numbered(21)));
        let tip = commit(root, "move the directory and edit one file");
        let patch = ours(root, base, tip);
        assert!(patch.contains_str("rename from old/0"));

        git(root, &["checkout", "-q", "--detach", &base.to_string()]);
        git(root, &["mv", "old", "new"]);
        for i in 0..48 {
            write(
                root,
                &format!("new/{i}"),
                format!("edited file {i}\n{}", numbered(20)),
            );
        }
        let tip = commit(root, "edit every candidate");
        let repo = gix::open(root).unwrap();
        let error = write_series(
            &repo,
            &[tip],
            SIGNATURE,
            u64::MAX,
            writer_deadline(),
            &mut Vec::new(),
        )
        .unwrap_err();
        assert!(error.is::<ComparisonBudgetExceeded>(), "{error:#}");
    }

    #[test]
    fn renames_are_found_up_to_the_limit_squared_in_pairs_like_git() {
        let dir = init();
        let root = dir.path();
        let contents = |file: usize| -> String {
            (0..20)
                .map(|line| format!("file {file} line {line}\n"))
                .collect()
        };
        for file in 0..33 {
            write(root, &format!("old/{file}.txt"), contents(file));
        }
        let base = commit(root, "root");
        std::fs::remove_dir_all(root.join("old")).unwrap();
        for file in 0..33 {
            let edited = contents(file).replace("line 3\n", "line three\n");
            write(root, &format!("new/{file}.txt"), edited);
        }
        let tip = commit(root, "move and edit 33 files");
        let ours = ours(root, base, tip);
        assert!(
            ours.contains_str(" rename {old => new}/0.txt ("),
            "{}",
            ours.to_str_lossy()
        );
        let theirs = theirs(root, base, tip);
        assert_eq!(
            without_similarity(&ours).to_str_lossy(),
            without_similarity(&theirs).to_str_lossy()
        );
    }

    /// git won't write a broken zone itself, so the commit is hashed by hand
    fn zoned(zone: &str) -> (tempfile::TempDir, ObjectId, ObjectId) {
        let dir = init();
        let root = dir.path();
        write(root, "a.txt", "a\n");
        let base = commit(root, "root");
        write(root, "a.txt", "b\n");
        git(root, &["add", "-A"]);
        let tree = git(root, &["write-tree"]);
        let raw = format!(
            "tree {}\nparent {base}\nauthor a <a@example.com> 2212270408 {zone}\n\
             committer a <a@example.com> 2212270408 {zone}\n\nzone\n",
            tree.trim_ascii().to_str_lossy()
        );
        let hash = [
            "hash-object",
            "-t",
            "commit",
            "-w",
            "--literally",
            "--stdin",
        ];
        let out = git_stdin(root, &hash, raw.as_bytes());
        let tip = ObjectId::from_hex(out.trim_ascii()).unwrap();
        (dir, base, tip)
    }

    #[test]
    fn broken_time_zones_shift_the_date_like_git() {
        for (zone, date) in [
            ("+5785265", "Fri, 14 Sep 2046 12:38:28 +5785265"),
            ("+2147483646", "Tue, 7 Feb 2040 23:50:40 +2147483646"),
            ("+300000000000000000", "Tue, 7 Feb 2040 23:33:28 +0000"),
        ] {
            let (dir, base, tip) = zoned(zone);
            let ours = assert_reads_like_git(dir.path(), base, tip);
            assert!(ours.contains_str(format!("Date: {date}\n")));
        }
    }

    fn edit_reads_like_git(old: &str, new: &str) {
        let dir = init();
        let root = dir.path();
        write(root, "file.c", old);
        let base = commit(root, "old");
        write(root, "file.c", new);
        let tip = commit(root, "new");
        assert_reads_like_git(root, base, tip);
    }

    #[test]
    fn lines_are_counted_over_the_whole_file_like_git() {
        edit_reads_like_git(
            "\n *\n\n  info_class->info_type = GI_INFO_TYPE_UNRESOLVED;\n}\n",
            " * version 2 of the License, or (at your option) any later version.\n *\n *\n */\n\n  info_class->info_type = GI_INFO_TYPE_UNRESOLVED;\n}\n",
        );
    }

    #[test]
    fn the_too_common_limit_rounds_up_like_git() {
        edit_reads_like_git(
            "\n\n\n\n",
            "\tdef __init__ (self) :\n\t\tself.xc = None\n\n\tdef callback (self) :\n\t\tid = self.get_uint()\n\t\tself.xc.medialib_get_info(id, MediainfoRes)\n\nxc = xmmsclient.XMMS ()\nxc.connect()\n\t\nxc.signal_playback_playtime(PlaytimeRes)\n#res = xc.broadcast_playback_current_id(CurrentIDRes)\n#res.xc = xc\n\nxc.python_loop()\n\n",
        );
    }

    /// git counts the common line itself in both runs
    #[test]
    fn a_common_line_needs_more_unmatched_neighbours_to_be_dropped_like_git() {
        edit_reads_like_git(
            "{ return NULL; }\n\nvoid cleanup_shm (xmmsc_vis_unixshm_t *t) {}\nint read_start_shm (xmmsc_vis_unixshm_t *t, int blocking, xmmsc_vischunk_t **dest) {}\nvoid read_finish_shm (xmmsc_vis_unixshm_t *t, xmmsc_vischunk_t *dest) {}\n",
            "\n\n\n\n",
        );
    }

    #[test]
    fn similarity_floors_to_a_percent_like_git() {
        for max in 1..=2000u32 {
            for copied in max / 2..=max {
                let git = copied * 60000 / max * 100 / 60000;
                let similarity = copied as f32 / max as f32;
                assert_eq!(percent(similarity), git, "{copied}/{max}");
            }
        }
    }

    #[test]
    fn subjects_wrap_like_git() {
        let mut buf = b"Subject: [PATCH 1/2] ".to_vec();
        let indent = -(last_line_len(&buf) as isize);
        add_wrapped(
            &mut buf,
            &b"word ".repeat(20)[..99],
            indent,
            1,
            HEADER_WIDTH,
        );
        let lines: Vec<&[u8]> = buf.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|line| line.len() <= HEADER_WIDTH));
        assert!(lines[1].starts_with(b" word"));
    }

    #[test]
    fn renames_pull_out_the_shared_directories() {
        let name = |a: &str, b: &str| {
            rename_name(a.as_bytes(), b.as_bytes())
                .to_str_lossy()
                .into_owned()
        };
        assert_eq!(name("a.txt", "b.txt"), "a.txt => b.txt");
        assert_eq!(name("dir/a.txt", "dir/b.txt"), "dir/{a.txt => b.txt}");
        assert_eq!(name("dir/x/f", "dir/y/f"), "dir/{x => y}/f");
        assert_eq!(name("dir/f", "dir/sub/f"), "dir/{ => sub}/f");
        assert_eq!(name("é", "a"), "\"\\303\\251\" => a");
    }

    /// xorshift so inputs are the same every run
    struct Rng(u64);

    impl Rng {
        fn seeded(seed: u64) -> Self {
            Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
        }

        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    /// run with `cargo test --release -p knotmirror-xrpc large_diff -- --ignored --nocapture`
    fn large_diff(edit: impl Fn(usize, usize) -> String) {
        for lines in [SMALL, LARGE] {
            let old: String = (0..lines).map(padded_line).collect();
            let new: String = (0..lines).map(|i| edit(i, lines)).collect();
            time_diff(old.as_bytes(), new.as_bytes());
        }
    }

    #[allow(clippy::print_stderr)]
    fn time_diff(old: &[u8], new: &[u8]) {
        let start = std::time::Instant::now();
        let lines = ChangedLines::diff(old, new);
        let mut out = Vec::new();
        write_hunks(&mut out, old, new, &lines);
        eprintln!(
            "{} KiB, {} lines: {:?}, {} bytes out",
            old.len() >> 10,
            lines.removed.len(),
            start.elapsed(),
            out.len()
        );
    }

    fn padded(text: String) -> String {
        format!("{text:<47}\n")
    }

    fn padded_line(i: usize) -> String {
        padded(format!("line {i}"))
    }

    const SMALL: usize = (4 << 20) / 48;
    const LARGE: usize = (20 << 20) / 48;

    #[test]
    #[ignore]
    fn large_diff_few_edits() {
        large_diff(|i, _| match i % 50_000 {
            7 => padded(format!("edited {i}")),
            _ => padded_line(i),
        });
    }

    #[test]
    #[ignore]
    fn large_diff_spread_edits() {
        large_diff(|i, _| match i % 10 {
            3 => padded(format!("edited {i}")),
            _ => padded_line(i),
        });
    }

    #[test]
    #[ignore]
    fn large_diff_all_different() {
        large_diff(|i, _| padded(format!("different {i}")));
    }

    #[test]
    #[ignore]
    fn large_diff_reversed() {
        large_diff(|i, lines| padded_line(lines - 1 - i));
    }

    /// short lines from two values, the slowest input for myers we found
    #[test]
    #[ignore]
    fn large_diff_churn() {
        let mut rng = Rng(7);
        let mut churn = |lines| -> Vec<u8> {
            (0..lines)
                .flat_map(|_| [b"ab"[rng.below(2)], b'\n'])
                .collect()
        };
        for lines in [50_000, 100_000, 200_000, 400_000, 1_000_000, MAX_DIFF_LINES] {
            time_diff(&churn(lines), &churn(lines));
        }
    }

    const DIRS: &[&str] = &[
        "src",
        "dir with space",
        "é",
        "日本",
        "q\"uote",
        "back\\slash",
        "a-rather-long-directory-name-that-pushes-the-stat-past-its-width",
    ];
    const LEAVES: &[&str] = &[
        "a.txt",
        "b.rs",
        "name with spaces.md",
        "ünïcödé.txt",
        "tab\there",
        "new\nline",
        "\"quoted\"",
        "x",
        "a-very-long-file-name-that-goes-on-and-on-well-past-the-stat-width.txt",
    ];
    const NAMES: &[&str] = &[
        "Ada Lövelace",
        "plain name",
        "Quote \"Q\" Name",
        "dots. and, commas",
        "a very long author name that goes on well past the seventy-eight column header limit",
        "日本 語の名前",
        "=?not encoded?=",
    ];
    const WORDS: &[&str] = &[
        "fix",
        "the",
        "über",
        "parser",
        "=?",
        "a",
        "[tag]",
        "long-hyphenated-word",
        "日本",
        "",
        "tab\tin",
        "x",
    ];

    fn pick<'a>(rng: &mut Rng, from: &[&'a str]) -> &'a str {
        from[rng.below(from.len())]
    }

    fn random_path(rng: &mut Rng) -> String {
        let mut path = String::new();
        for _ in 0..rng.below(3) {
            path.push_str(pick(rng, DIRS));
            path.push('/');
        }
        path + pick(rng, LEAVES)
    }

    fn random_line(rng: &mut Rng) -> String {
        match rng.below(6) {
            0 => format!("fn item_{}() {{", rng.below(50)),
            1 => "    }".to_owned(),
            2 => String::new(),
            _ => format!("    value {} {}", rng.below(1000), pick(rng, WORDS)),
        }
    }

    fn random_contents(rng: &mut Rng) -> Vec<u8> {
        let ending = if rng.below(5) == 0 { "\r\n" } else { "\n" };
        let mut text = Vec::new();
        for _ in 0..rng.below(40) {
            text.extend_from_slice(random_line(rng).as_bytes());
            text.extend_from_slice(ending.as_bytes());
        }
        match rng.below(8) {
            0 => text.clear(),
            1 => text.extend_from_slice(b"no newline"),
            2 => text.splice(0..0, [0, 1, 2, 3]).for_each(drop),
            _ => {}
        }
        text
    }

    fn edited(rng: &mut Rng, contents: &[u8]) -> Vec<u8> {
        let mut lines: Vec<Vec<u8>> = contents
            .lines_with_terminator()
            .map(<[u8]>::to_vec)
            .collect();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(lines.len() + 1);
            match rng.below(3) {
                0 if at < lines.len() => {
                    lines.remove(at);
                }
                1 if at < lines.len() => lines[at] = (random_line(rng) + "\n").into_bytes(),
                _ => lines.insert(at, (random_line(rng) + "\n").into_bytes()),
            }
        }
        lines.concat()
    }

    fn random_words(rng: &mut Rng, min: usize, max: usize) -> String {
        let count = min + rng.below(max - min);
        (0..count)
            .map(|_| pick(rng, WORDS))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn random_message(rng: &mut Rng) -> String {
        let mut message = random_words(rng, 1, 25);
        if rng.below(3) == 0 {
            message.push('\n');
            message.push_str(&random_words(rng, 1, 8));
        }
        if rng.below(2) == 0 {
            message.push_str("\n\n");
            message.push_str(&random_words(rng, 0, 30));
        }
        message
    }

    /// a `git fast-import` stream and how many commits it has past the root
    fn random_stream(rng: &mut Rng) -> (Vec<u8>, usize) {
        let mut files: Vec<(String, Vec<u8>, &str)> = Vec::new();
        let mut stream = Vec::new();
        let commits = 1 + rng.below(4);
        for index in 0..=commits {
            let (author, message) = match index {
                0 => ("root", "root".to_owned()),
                _ => (pick(rng, NAMES), random_message(rng)),
            };
            write!(
                stream,
                "commit refs/heads/main\nauthor {author} <ada@example.com> 1704144845 +0530\n\
                 committer c <c@example.com> 1704144845 +0530\ndata {}\n{message}\n",
                message.len()
            )
            .unwrap();
            let mut touched = Vec::new();
            let ops = if index == 0 { 0 } else { 1 + rng.below(4) };
            for _ in 0..ops {
                let op = if files.is_empty() { 0 } else { rng.below(6) };
                let at = rng.below(files.len().max(1));
                match op {
                    0 => {
                        let Some(path) = unused_path(rng, &files) else {
                            continue;
                        };
                        files.push((path.clone(), random_contents(rng), "100644"));
                        touched.push(path);
                    }
                    3 => {
                        let Some(path) = unused_path(rng, &files) else {
                            continue;
                        };
                        let (from, contents, mode) = files.remove(at);
                        delete(&mut stream, &from);
                        let contents = match rng.below(2) {
                            0 => edited(rng, &contents),
                            _ => contents,
                        };
                        files.push((path.clone(), contents, mode));
                        touched.push(path);
                    }
                    1 | 2 => {
                        files[at].1 = edited(rng, &files[at].1);
                        touched.push(files[at].0.clone());
                    }
                    4 => {
                        let modes = ["100644", "100755", "120000"];
                        let mut others = modes.into_iter().filter(|&mode| mode != files[at].2);
                        files[at].2 = others.nth(rng.below(2)).unwrap();
                        touched.push(files[at].0.clone());
                    }
                    _ => {
                        let (path, ..) = files.remove(at);
                        delete(&mut stream, &path);
                    }
                }
            }
            for (path, contents, mode) in &files {
                if touched.contains(path) {
                    write!(stream, "M {mode} inline ").unwrap();
                    stream.extend(quote(path.as_bytes()));
                    write!(stream, "\ndata {}\n", contents.len()).unwrap();
                    stream.extend_from_slice(contents);
                    stream.push(b'\n');
                }
            }
            stream.push(b'\n');
        }
        (stream, commits)
    }

    fn unused_path(rng: &mut Rng, files: &[(String, Vec<u8>, &str)]) -> Option<String> {
        let path = random_path(rng);
        (!files.iter().any(|(file, ..)| file == &path)).then_some(path)
    }

    fn delete(stream: &mut Vec<u8>, path: &str) {
        stream.extend_from_slice(b"D ");
        stream.extend(quote(path.as_bytes()));
        stream.push(b'\n');
    }

    /// built with one `git fast-import` so a case costs few processes
    fn random_history(seed: u64) -> (tempfile::TempDir, ObjectId, ObjectId) {
        let (stream, commits) = random_stream(&mut Rng::seeded(seed));
        let dir = init();
        let root = dir.path();
        git_stdin(root, &["fast-import", "--quiet"], &stream);
        let ids = git(root, &["rev-parse", &format!("main~{commits}"), "main"]);
        let mut ids = ids.lines().map(|id| ObjectId::from_hex(id).unwrap());
        (dir, ids.next().unwrap(), ids.next().unwrap())
    }

    /// binary bodies differ from git's, `binary_changes_apply_with_git_am` checks they apply
    fn without_binary_bodies(patch: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut blanks_left = 0;
        for line in patch.lines_with_terminator() {
            if blanks_left > 0 {
                blanks_left -= usize::from(line == b"\n");
                continue;
            }
            if line == b"GIT binary patch\n" {
                blanks_left = 2;
            }
            out.extend_from_slice(line);
        }
        out
    }

    /// gix scores renames by lines, git by bytes
    fn without_similarity(patch: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for line in patch.lines_with_terminator() {
            let scored = line.starts_with(b"similarity index ")
                || ((line.starts_with(b" rename ") || line.starts_with(b" copy "))
                    && line.ends_with(b"%)\n"));
            match line.iter().rposition(u8::is_ascii_whitespace) {
                Some(end) if scored => {
                    let start = line[..end].rfind_byte(b' ').map_or(0, |space| space + 1);
                    out.extend_from_slice(&line[..start]);
                    out.extend_from_slice(b"N%");
                    out.extend_from_slice(&line[end..]);
                }
                _ => out.extend_from_slice(line),
            }
        }
        out
    }

    fn normalized(patch: &[u8]) -> Vec<u8> {
        without_similarity(&without_binary_bodies(patch))
    }

    /// keeps input order, workers pull one case at a time so a slow one doesn't stall a chunk
    fn in_parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(4, usize::from);
        let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut done = Vec::new();
                        loop {
                            let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(item) = items.get(index) else {
                                return done;
                            };
                            done.push((index, f(item)));
                        }
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap())
                .collect()
        });
        done.sort_unstable_by_key(|(index, _)| *index);
        done.into_iter().map(|(_, result)| result).collect()
    }

    /// `keep` leaves each diverging repo and both patches on disk, named on stderr
    #[allow(clippy::print_stderr)]
    fn diverging(seeds: std::ops::Range<u64>, keep: bool) -> Vec<u64> {
        let check = |&seed: &u64| {
            let (dir, base, tip) = random_history(seed);
            let ours = normalized(&ours(dir.path(), base, tip));
            let theirs = normalized(&theirs(dir.path(), base, tip));
            let diverged = ours != theirs;
            if diverged && keep {
                let dir = dir.keep();
                keep_patches(&dir, "", &ours, &theirs);
                eprintln!("seed {seed} diverged: {}", dir.display());
            }
            diverged
        };
        let seeds: Vec<u64> = seeds.collect();
        let diverged = in_parallel(&seeds, check);
        seeds
            .into_iter()
            .zip(diverged)
            .filter_map(|(seed, diverged)| diverged.then_some(seed))
            .collect()
    }

    /// seed 3 is a binary rename with an edit, git pairs those by bytes and gix doesn't
    #[test]
    fn random_histories_read_like_git() {
        assert_eq!(diverging(0..100, false), [3]);
    }

    /// known drift: binary renames with edits, renames near 50%, blank lines imara-diff slides elsewhere
    #[test]
    #[ignore]
    #[allow(clippy::print_stderr)]
    fn many_random_histories_read_like_git() {
        eprintln!("{:?}", diverging(0..1000, true));
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Section {
        Series,
        Author,
        Date,
        Subject,
        Mime,
        Message,
        Diffstat,
        DiffstatTotal,
        Summary,
        DiffHeader,
        HunkHeader,
        HunkBody,
        Binary,
        Signature,
    }

    impl std::fmt::Display for Section {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(match self {
                Section::Series => "series",
                Section::Author => "author",
                Section::Date => "date",
                Section::Subject => "subject",
                Section::Mime => "mime",
                Section::Message => "message",
                Section::Diffstat => "diffstat",
                Section::DiffstatTotal => "diffstat total",
                Section::Summary => "summary",
                Section::DiffHeader => "diff header",
                Section::HunkHeader => "hunk header",
                Section::HunkBody => "hunk body",
                Section::Binary => "binary",
                Section::Signature => "signature",
            })
        }
    }

    #[derive(Clone, Copy)]
    enum State {
        Headers,
        Message,
        Stat,
        Diff,
        Hunk,
        Binary,
        Signature,
    }

    struct Sections {
        state: State,
        header: Section,
    }

    impl Sections {
        fn new() -> Self {
            Sections {
                state: State::Headers,
                header: Section::Author,
            }
        }

        fn of(&mut self, line: &[u8]) -> Section {
            let starts = |prefix: &[u8]| line.starts_with(prefix);
            if starts(b"From ") && line.ends_with(b" Mon Sep 17 00:00:00 2001\n") {
                self.state = State::Headers;
                return Section::Series;
            }
            match self.state {
                State::Headers => {
                    if line == b"\n" {
                        self.state = State::Message;
                        return Section::Message;
                    }
                    if !starts(b" ") {
                        self.header = if starts(b"From: ") {
                            Section::Author
                        } else if starts(b"Date: ") {
                            Section::Date
                        } else if starts(b"Subject: ") {
                            Section::Subject
                        } else {
                            Section::Mime
                        };
                    }
                    self.header
                }
                State::Message => {
                    if line == b"---\n" {
                        self.state = State::Stat;
                    }
                    Section::Message
                }
                State::Stat => {
                    if line == b"\n" {
                        self.state = State::Diff;
                        Section::Summary
                    } else if line.contains_str(" | ") {
                        Section::Diffstat
                    } else if line.contains_str(" changed") && !starts(b" mode change") {
                        Section::DiffstatTotal
                    } else {
                        Section::Summary
                    }
                }
                _ if line == b"-- \n" => {
                    self.state = State::Signature;
                    Section::Signature
                }
                State::Diff | State::Hunk | State::Binary if starts(b"diff --git ") => {
                    self.state = State::Diff;
                    Section::DiffHeader
                }
                State::Diff | State::Hunk if starts(b"@@ ") => {
                    self.state = State::Hunk;
                    Section::HunkHeader
                }
                State::Diff if starts(b"GIT binary patch") || starts(b"Binary files ") => {
                    self.state = State::Binary;
                    Section::Binary
                }
                State::Diff => Section::DiffHeader,
                State::Hunk => Section::HunkBody,
                State::Binary => Section::Binary,
                State::Signature => Section::Signature,
            }
        }
    }

    /// drops hunks and the stat, so what is left differs only when it isn't the line diff
    fn skeleton(patch: &[u8]) -> Vec<u8> {
        let mut sections = Sections::new();
        let mut out = Vec::new();
        for line in patch.lines_with_terminator() {
            let section = sections.of(line);
            if !matches!(
                section,
                Section::HunkHeader
                    | Section::HunkBody
                    | Section::Diffstat
                    | Section::DiffstatTotal
            ) {
                out.extend_from_slice(line);
            }
        }
        out
    }

    fn first_difference(ours: &[u8], theirs: &[u8]) -> Section {
        let ours: Vec<&[u8]> = ours.lines_with_terminator().collect();
        let theirs: Vec<&[u8]> = theirs.lines_with_terminator().collect();
        let mut sections = Sections::new();
        for index in 0..ours.len().max(theirs.len()) {
            let line = theirs.get(index).or(ours.get(index)).expect("in range");
            let section = sections.of(line);
            if ours.get(index) != theirs.get(index) {
                return section;
            }
        }
        unreachable!("only called on patches that differ")
    }

    fn env_knob(name: &str, default: usize) -> usize {
        std::env::var(name).map_or(default, |value| value.parse().expect(name))
    }

    fn rev_list(dir: &Path, args: &[&str]) -> Vec<Vec<ObjectId>> {
        let out = git(dir, &[&["rev-list"], args].concat());
        out.lines()
            .map(|line| {
                let ids = line
                    .split_str(" ")
                    .map(|id| ObjectId::from_hex(id).unwrap());
                ids.collect()
            })
            .collect()
    }

    fn sample<T: Clone>(rng: &mut Rng, items: &[T], count: usize) -> Vec<T> {
        let mut items = items.to_vec();
        let count = count.min(items.len());
        for i in 0..count {
            let j = i + rng.below(items.len() - i);
            items.swap(i, j);
        }
        items.truncate(count);
        items
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Class {
        Same,
        LineDiffOnly,
        OverCap,
        Error,
        Panic,
        Differs(Section),
    }

    impl std::fmt::Display for Class {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Class::Same => f.write_str("same"),
                Class::LineDiffOnly => f.write_str("line diff only"),
                Class::OverCap => f.write_str("over the commit cap"),
                Class::Error => f.write_str("error"),
                Class::Panic => f.write_str("panic"),
                Class::Differs(section) => section.fmt(f),
            }
        }
    }

    struct Checked {
        class: Class,
        ours: Vec<u8>,
        theirs: Vec<u8>,
        ours_time: std::time::Duration,
        git_time: std::time::Duration,
    }

    fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
        panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .unwrap_or_default()
    }

    fn check_real(
        dir: &Path,
        repo: &gix::ThreadSafeRepository,
        from: ObjectId,
        to: ObjectId,
    ) -> Checked {
        let repo = repo.to_thread_local();
        let start = std::time::Instant::now();
        let ours = match series(&repo, from, to, MAX_PATCH_COMMITS) {
            Err(XrpcError::PatchTooLarge { .. }) => Err((Class::OverCap, String::new())),
            Err(error) => Err((Class::Error, format!("{error:?}"))),
            Ok(commits) => {
                let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut out = Vec::new();
                    write_series(
                        &repo,
                        &commits,
                        SIGNATURE,
                        u64::MAX,
                        writer_deadline(),
                        &mut out,
                    )
                    .map(|()| out)
                }));
                match written {
                    Ok(Ok(out)) => Ok(out),
                    Ok(Err(error)) => Err((Class::Error, format!("{error:#}"))),
                    Err(panic) => Err((Class::Panic, panic_message(&*panic))),
                }
            }
        };
        let ours_time = start.elapsed();
        let start = std::time::Instant::now();
        let theirs = theirs(dir, from, to);
        let git_time = start.elapsed();
        let (class, ours) = match ours {
            Ok(ours) => {
                let (normal_ours, normal_theirs) = (normalized(&ours), normalized(&theirs));
                let (bare_ours, bare_theirs) = (skeleton(&normal_ours), skeleton(&normal_theirs));
                let class = if normal_ours == normal_theirs {
                    Class::Same
                } else if bare_ours == bare_theirs {
                    Class::LineDiffOnly
                } else {
                    Class::Differs(first_difference(&bare_ours, &bare_theirs))
                };
                (class, ours)
            }
            Err((class, message)) => (class, message.into_bytes()),
        };
        Checked {
            class,
            ours,
            theirs,
            ours_time,
            git_time,
        }
    }

    /// non-merge commits against their parent, then first-parent ranges of 2 to 20 commits
    fn sample_cases(dir: &Path, seed: u64) -> (Vec<(ObjectId, ObjectId)>, usize) {
        let mut rng = Rng::seeded(seed);

        // roots are left out, the api has no way to ask for a range that ends at nothing
        let singles = rev_list(
            dir,
            &["--all", "--no-merges", "--min-parents=1", "--parents"],
        );
        let mut cases: Vec<(ObjectId, ObjectId)> =
            sample(&mut rng, &singles, env_knob("KNOTMIRROR_FUZZ_COMMITS", 500))
                .into_iter()
                .map(|ids| (ids[1], ids[0]))
                .collect();
        let singles_len = cases.len();
        let repo = gix::open(dir).unwrap();
        let tips = rev_list(dir, &["--all"]);
        let ranges = env_knob("KNOTMIRROR_FUZZ_RANGES", 100);
        for _ in 0..ranges * 4 {
            if cases.len() == singles_len + ranges {
                break;
            }
            let tip = tips[rng.below(tips.len())][0];
            let mut base = Some(tip);
            for _ in 0..2 + rng.below(19) {
                base = base.and_then(|id| {
                    let commit = repo.find_commit(id).unwrap();
                    commit.parent_ids().next().map(gix::Id::detach)
                });
            }
            if let Some(base) = base {
                cases.push((base, tip));
            }
        }
        (cases, singles_len)
    }

    fn keep_patches(dir: &Path, prefix: &str, ours: &[u8], theirs: &[u8]) {
        std::fs::write(dir.join(format!("{prefix}ours.patch")), ours).unwrap();
        std::fs::write(dir.join(format!("{prefix}theirs.patch")), theirs).unwrap();
    }

    /// (cases, how many are single commits, label for the kept dir)
    fn real_cases(dir: &Path) -> (Vec<(ObjectId, ObjectId)>, usize, String) {
        let Ok(ranges) = std::env::var("KNOTMIRROR_FUZZ_CASES") else {
            let seed = env_knob("KNOTMIRROR_FUZZ_SEED", 1) as u64;
            let (cases, singles_len) = sample_cases(dir, seed);
            return (cases, singles_len, seed.to_string());
        };
        let cases: Vec<_> = ranges
            .split_whitespace()
            .map(|range| {
                let (from, to) = range.split_once("..").expect("from..to");
                (
                    ObjectId::from_hex(from.as_bytes()).unwrap(),
                    ObjectId::from_hex(to.as_bytes()).unwrap(),
                )
            })
            .collect();
        let len = cases.len();
        (cases, len, "cases".to_owned())
    }

    #[allow(clippy::print_stderr)]
    fn report(
        dir: &Path,
        cases: &[(ObjectId, ObjectId)],
        singles_len: usize,
        results: &[Checked],
        kept: &Path,
        wall: std::time::Duration,
    ) {
        let name = dir.file_name().unwrap().to_string_lossy();
        let mut index = format!("repo {}\n", dir.display());
        let mut classes: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        for (number, (&(from, to), result)) in cases.iter().zip(results).enumerate() {
            let range = format!("{from}..{to}");
            let kind = if number < singles_len {
                "commit"
            } else {
                "range"
            };
            let class = result.class.to_string();
            classes
                .entry(class.clone())
                .or_default()
                .push(range.clone());
            if !matches!(result.class, Class::Same | Class::OverCap) {
                keep_patches(kept, &format!("{number}."), &result.ours, &result.theirs);
                index.push_str(&format!("{number} {kind} {range} {class}\n"));
            }
        }
        std::fs::write(kept.join("cases.txt"), index).unwrap();

        eprintln!(
            "{name}: {singles_len} commits and {} ranges in {wall:?}, divergences in {}",
            cases.len() - singles_len,
            kept.display()
        );
        for (class, ranges) in &classes {
            eprintln!("  {:>5} {class}, e.g. {}", ranges.len(), ranges[0]);
        }
        let ours_total: std::time::Duration = results.iter().map(|result| result.ours_time).sum();
        let git_total: std::time::Duration = results.iter().map(|result| result.git_time).sum();
        eprintln!("  ours {ours_total:?}, git {git_total:?}, slowest for us:");
        let mut slowest: Vec<_> = cases.iter().zip(results).collect();
        slowest.sort_by_key(|(_, result)| std::cmp::Reverse(result.ours_time));
        for ((from, to), result) in slowest.into_iter().take(10) {
            eprintln!(
                "    {from}..{to} ours {:?} git {:?} {}",
                result.ours_time, result.git_time, result.class
            );
        }
    }

    /// `KNOTMIRROR_FUZZ_REPO=<clone> cargo test --release -p knotmirror-xrpc real_history -- --ignored --nocapture`
    /// known drift: hunks imara-diff slides or splits, renames git pairs by bytes and best score first,
    /// messages git re-encodes from `encoding`
    #[test]
    #[ignore]
    #[allow(clippy::print_stderr)]
    fn real_history_reads_like_git() {
        let Some(path) = std::env::var_os("KNOTMIRROR_FUZZ_REPO") else {
            eprintln!("set KNOTMIRROR_FUZZ_REPO to a clone to compare against git");
            return;
        };
        let dir = Path::new(&path);
        let (cases, singles_len, label) = real_cases(dir);

        let shared = gix::open(dir).unwrap().into_sync();
        let started = std::time::Instant::now();
        let results = in_parallel(&cases, |&(from, to)| check_real(dir, &shared, from, to));
        let wall = started.elapsed();

        let name = dir.file_name().unwrap().to_string_lossy();
        let kept = std::env::temp_dir().join(format!("knotmirror-realfuzz-{name}-{label}"));
        std::fs::create_dir_all(&kept).unwrap();
        report(dir, &cases, singles_len, &results, &kept, wall);
        let diverged = results
            .iter()
            .filter(|result| !matches!(result.class, Class::Same | Class::OverCap))
            .count();
        assert_eq!(diverged, 0, "see {}", kept.display());
    }
}
