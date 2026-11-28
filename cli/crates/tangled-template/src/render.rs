use std::fmt::Write as _;
use std::rc::Rc;

use crate::value::{Piece, Span, Styled};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum StyleSpec {
    Color(String),
    Table(StyleTable),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StyleTable {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dim: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverse: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Resolved {
    fg: Option<anstyle::Color>,
    bg: Option<anstyle::Color>,
    bold: Option<bool>,
    dim: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    reverse: Option<bool>,
}

impl Resolved {
    fn merge(&mut self, other: &Resolved) {
        self.fg = other.fg.or(self.fg);
        self.bg = other.bg.or(self.bg);
        self.bold = other.bold.or(self.bold);
        self.dim = other.dim.or(self.dim);
        self.italic = other.italic.or(self.italic);
        self.underline = other.underline.or(self.underline);
        self.reverse = other.reverse.or(self.reverse);
    }

    fn style(&self) -> anstyle::Style {
        let mut effects = anstyle::Effects::new();
        for (on, effect) in [
            (self.bold, anstyle::Effects::BOLD),
            (self.dim, anstyle::Effects::DIMMED),
            (self.italic, anstyle::Effects::ITALIC),
            (self.underline, anstyle::Effects::UNDERLINE),
            (self.reverse, anstyle::Effects::INVERT),
        ] {
            if on == Some(true) {
                effects |= effect;
            }
        }
        anstyle::Style::new()
            .fg_color(self.fg)
            .bg_color(self.bg)
            .effects(effects)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Palette {
    rules: Vec<(Vec<String>, Resolved)>,
}

impl Palette {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rule(&mut self, labels: &str, spec: &StyleSpec) -> Result<(), String> {
        let color =
            |text: &str| parse_color(text).ok_or_else(|| format!("`{text}` is not a color"));
        let resolved = match spec {
            StyleSpec::Color(text) => Resolved {
                fg: color(text)?,
                ..Resolved::default()
            },
            StyleSpec::Table(table) => Resolved {
                fg: table.fg.as_deref().map(color).transpose()?.flatten(),
                bg: table.bg.as_deref().map(color).transpose()?.flatten(),
                bold: table.bold,
                dim: table.dim,
                italic: table.italic,
                underline: table.underline,
                reverse: table.reverse,
            },
        };
        let words: Vec<String> = labels.split_whitespace().map(str::to_owned).collect();
        self.rules.retain(|(existing, _)| existing != &words);
        self.rules.push((words, resolved));
        self.rules.sort_by_key(|(words, _)| words.len());
        Ok(())
    }

    pub fn style(
        &self,
        labels: &[Rc<str>],
        rgb: Option<(u8, u8, u8)>,
        bg: Option<(u8, u8, u8)>,
    ) -> anstyle::Style {
        let mut resolved = Resolved::default();
        for (words, rule) in &self.rules {
            if words
                .iter()
                .all(|word| labels.iter().any(|label| label.as_ref() == word))
            {
                resolved.merge(rule);
            }
        }
        if let Some((r, g, b)) = bg {
            resolved.bg = Some(anstyle::RgbColor(r, g, b).into());
            if rgb.is_none() {
                let (fg_r, fg_g, fg_b) = contrast((r, g, b));
                resolved.fg = Some(anstyle::RgbColor(fg_r, fg_g, fg_b).into());
            }
        }
        if let Some((r, g, b)) = rgb {
            resolved.fg = Some(anstyle::RgbColor(r, g, b).into());
        }
        resolved.style()
    }
}

pub fn contrast((r, g, b): (u8, u8, u8)) -> (u8, u8, u8) {
    let luminance = 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
    if luminance > 150.0 {
        (0, 0, 0)
    } else {
        (255, 255, 255)
    }
}

pub fn parse_rgb(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.trim().strip_prefix('#')?;
    let channel = |range: std::ops::Range<usize>| u8::from_str_radix(hex.get(range)?, 16).ok();
    match hex.len() {
        6 => Some((channel(0..2)?, channel(2..4)?, channel(4..6)?)),
        3 => Some((
            channel(0..1)? * 17,
            channel(1..2)? * 17,
            channel(2..3)? * 17,
        )),
        _ => None,
    }
}

pub fn parse_color(text: &str) -> Option<Option<anstyle::Color>> {
    let text = text.trim();
    if text == "default" {
        return Some(None);
    }
    if let Some((r, g, b)) = parse_rgb(text) {
        return Some(Some(anstyle::RgbColor(r, g, b).into()));
    }
    if let Some(number) = text.strip_prefix("ansi-color-")
        && let Ok(index) = number.parse::<u8>()
    {
        return Some(Some(anstyle::Ansi256Color(index).into()));
    }
    let (bright, name) = match text.strip_prefix("bright ") {
        Some(name) => (true, name),
        None => (false, text),
    };
    let base = match name {
        "black" => anstyle::AnsiColor::Black,
        "red" => anstyle::AnsiColor::Red,
        "green" => anstyle::AnsiColor::Green,
        "yellow" => anstyle::AnsiColor::Yellow,
        "blue" => anstyle::AnsiColor::Blue,
        "magenta" => anstyle::AnsiColor::Magenta,
        "cyan" => anstyle::AnsiColor::Cyan,
        "white" => anstyle::AnsiColor::White,
        _ => return None,
    };
    Some(Some(base.bright(bright).into()))
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub color: bool,
    pub width: Option<usize>,
    pub gap: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            color: false,
            width: None,
            gap: 2,
        }
    }
}

pub fn render(document: &Styled, palette: &Palette, options: &Options) -> String {
    let mut out = String::new();
    let mut table: Vec<&[Styled]> = Vec::new();
    for piece in &document.pieces {
        match piece {
            Piece::Row(cells) => table.push(cells),
            Piece::Text(span) => {
                if span.text.is_empty() {
                    continue;
                }
                flush(&mut out, &mut table, palette, options);
                write_span(&mut out, span, palette, options);
            }
        }
    }
    flush(&mut out, &mut table, palette, options);
    out
}

fn write_span(out: &mut String, span: &Span, palette: &Palette, options: &Options) {
    if !options.color {
        out.push_str(&span.text);
        return;
    }
    let style = palette.style(&span.labels, span.rgb, span.bg);
    for (index, line) in span.text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if line.is_empty() {
            continue;
        }
        if let Some(url) = &span.link {
            let _ = write!(out, "\x1b]8;;{url}\x1b\\");
        }
        let _ = write!(out, "{style}{line}{style:#}");
        if span.link.is_some() {
            out.push_str("\x1b]8;;\x1b\\");
        }
    }
}

fn write_styled(out: &mut String, styled: &Styled, palette: &Palette, options: &Options) {
    let mut merged: Vec<Span> = Vec::new();
    for span in styled.flattened() {
        match merged.last_mut() {
            Some(last)
                if last.link == span.link
                    && palette.style(&last.labels, last.rgb, last.bg)
                        == palette.style(&span.labels, span.rgb, span.bg) =>
            {
                last.text.push_str(&span.text);
            }
            _ => merged.push(span),
        }
    }
    for span in &merged {
        write_span(out, span, palette, options);
    }
}

const MIN_COLUMN: usize = 8;

fn flush(out: &mut String, table: &mut Vec<&[Styled]>, palette: &Palette, options: &Options) {
    if table.is_empty() {
        return;
    }
    let columns = table.iter().map(|row| row.len()).max().unwrap_or(0);
    let mut widths = vec![0; columns];
    for row in table.iter() {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(cell.width());
        }
    }
    if let Some(limit) = options.width {
        let total = |widths: &[usize]| {
            widths.iter().sum::<usize>() + options.gap * widths.len().saturating_sub(1)
        };
        while total(&widths) > limit {
            let Some((widest, &width)) = widths.iter().enumerate().skip(1).max_by_key(|(_, w)| **w)
            else {
                break;
            };
            if width <= MIN_COLUMN {
                break;
            }
            widths[widest] = width - 1;
        }
    }
    let ellipsis = Styled::text("…");
    for row in table.drain(..) {
        let last = row.iter().rposition(|cell| !cell.is_empty()).unwrap_or(0);
        for (index, cell) in row.iter().enumerate().take(last + 1) {
            let shown = if cell.width() > widths[index] {
                cell.truncate_end(widths[index], &ellipsis)
            } else {
                cell.clone()
            };
            write_styled(out, &shown, palette, options);
            if index < last {
                let padding = widths[index].saturating_sub(shown.width()) + options.gap;
                out.push_str(&" ".repeat(padding));
            }
        }
        out.push('\n');
    }
}
