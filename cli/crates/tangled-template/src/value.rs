use std::collections::BTreeMap;
use std::rc::Rc;

use unicode_width::UnicodeWidthChar as _;
use unicode_width::UnicodeWidthStr as _;

#[derive(Clone, Debug)]
pub enum Value {
    String(String),
    Integer(i64),
    Boolean(bool),
    Timestamp(jiff::Timestamp),
    CommitId(CommitId),
    ShortestIdPrefix(ShortestIdPrefix),
    Template(Styled),
    List(Rc<[Value]>),
    Object(Rc<Object>),
}

impl Value {
    pub fn list(items: impl IntoIterator<Item = Value>) -> Self {
        Self::List(items.into_iter().collect())
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::String(text) => text,
            Self::Object(object) => &object.text,
            Self::CommitId(id) => id.hex(),
            _ => "",
        }
    }

    pub fn as_int(&self) -> i64 {
        match self {
            Self::Integer(value) => *value,
            _ => 0,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Self::Boolean(value) => *value,
            Self::String(text) => !text.is_empty(),
            Self::List(items) => !items.is_empty(),
            Self::Template(styled) => !styled.is_empty(),
            Self::Object(object) => !object.text.is_empty(),
            Self::CommitId(id) => !id.hex().is_empty(),
            Self::ShortestIdPrefix(id) => !id.prefix.is_empty() || !id.rest.is_empty(),
            Self::Integer(_) | Self::Timestamp(_) => true,
        }
    }

    pub fn as_list(&self) -> &[Value] {
        match self {
            Self::List(items) => items,
            _ => &[],
        }
    }

    pub fn into_styled(self) -> Styled {
        match self {
            Self::Template(styled) => styled,
            other => Styled::text(other.plain()),
        }
    }

    pub fn plain(&self) -> String {
        match self {
            Self::String(text) => text.clone(),
            Self::Integer(value) => value.to_string(),
            Self::Boolean(value) => value.to_string(),
            Self::Timestamp(at) => at.to_string(),
            Self::CommitId(id) => id.hex().to_owned(),
            Self::ShortestIdPrefix(id) => format!("{}{}", id.prefix, id.rest),
            Self::Template(styled) => styled.plain(),
            Self::List(items) => items.iter().map(Value::plain).collect::<Vec<_>>().join(" "),
            Self::Object(object) => object.text.clone(),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::String(text) => serde_json::Value::String(text.clone()),
            Self::Integer(value) => serde_json::Value::from(*value),
            Self::Boolean(value) => serde_json::Value::Bool(*value),
            Self::Timestamp(at) => serde_json::Value::String(at.to_string()),
            Self::CommitId(id) => serde_json::Value::String(id.hex().to_owned()),
            Self::ShortestIdPrefix(id) => {
                serde_json::Value::String(format!("{}{}", id.prefix, id.rest))
            }
            Self::Template(styled) => serde_json::Value::String(styled.plain()),
            Self::List(items) => {
                serde_json::Value::Array(items.iter().map(Value::to_json).collect())
            }
            Self::Object(object) => {
                if object.fields.is_empty() {
                    return serde_json::Value::String(object.text.clone());
                }
                serde_json::Value::Object(
                    object
                        .fields
                        .iter()
                        .map(|(key, value)| (key.clone(), value.to_json()))
                        .collect(),
                )
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitId {
    hex: Rc<str>,
    unique: usize,
}

impl CommitId {
    pub fn new(hex: &str, unique: usize) -> Self {
        let hex = hex.trim().to_ascii_lowercase();
        let unique = unique.clamp(usize::from(!hex.is_empty()), hex.len());
        Self {
            hex: Rc::from(hex),
            unique,
        }
    }

    pub fn unique_among<'a>(hexes: impl IntoIterator<Item = &'a str>) -> Vec<Self> {
        let hexes: Vec<String> = hexes
            .into_iter()
            .map(|hex| hex.trim().to_ascii_lowercase())
            .collect();
        let mut sorted: Vec<&str> = hexes.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        sorted.dedup();
        let common =
            |a: &str, b: &str| a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
        hexes
            .iter()
            .map(|hex| {
                let at = sorted.binary_search(&hex.as_str()).unwrap_or(0);
                let before = at
                    .checked_sub(1)
                    .map_or(0, |index| common(sorted[index], hex));
                let after = sorted.get(at + 1).map_or(0, |next| common(next, hex));
                Self::new(hex, before.max(after) + 1)
            })
            .collect()
    }

    pub fn hex(&self) -> &str {
        &self.hex
    }

    pub fn short(&self, len: usize) -> String {
        self.hex.chars().take(len).collect()
    }

    pub fn shortest(&self, min_len: usize) -> ShortestIdPrefix {
        let end = self.unique.max(min_len).min(self.hex.len());
        ShortestIdPrefix {
            prefix: self.hex[..self.unique].to_owned(),
            rest: self.hex[self.unique..end].to_owned(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortestIdPrefix {
    pub prefix: String,
    pub rest: String,
}

impl From<CommitId> for Value {
    fn from(id: CommitId) -> Self {
        Self::CommitId(id)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::String(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::String(text)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}

impl From<jiff::Timestamp> for Value {
    fn from(at: jiff::Timestamp) -> Self {
        Self::Timestamp(at)
    }
}

impl From<Object> for Value {
    fn from(object: Object) -> Self {
        Self::Object(Rc::new(object))
    }
}

#[derive(Clone, Debug)]
pub struct Object {
    pub ty: String,
    pub text: String,
    pub fields: BTreeMap<String, Value>,
}

impl Object {
    pub fn new(ty: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            ty: ty.into(),
            text: text.into(),
            fields: BTreeMap::new(),
        }
    }

    pub fn with(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.fields.insert(name.into(), value.into());
        self
    }

    pub fn set(&mut self, name: impl Into<String>, value: impl Into<Value>) {
        self.fields.insert(name.into(), value.into());
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.fields.get(name)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub labels: Vec<Rc<str>>,
    pub rgb: Option<(u8, u8, u8)>,
    pub bg: Option<(u8, u8, u8)>,
    pub link: Option<Rc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(Span),
    Row(Vec<Styled>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Styled {
    pub pieces: Vec<Piece>,
}

impl Styled {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(text: impl Into<String>) -> Self {
        let text = text.into();
        if text.is_empty() {
            return Self::new();
        }
        Self {
            pieces: vec![Piece::Text(Span {
                text,
                ..Span::default()
            })],
        }
    }

    pub fn row(cells: Vec<Styled>) -> Self {
        Self {
            pieces: vec![Piece::Row(cells)],
        }
    }

    pub fn push(&mut self, other: Styled) {
        self.pieces.extend(other.pieces);
    }

    pub fn push_str(&mut self, text: &str) {
        self.push(Styled::text(text));
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.iter().all(|piece| match piece {
            Piece::Text(span) => span.text.is_empty(),
            Piece::Row(cells) => cells.iter().all(Styled::is_empty),
        })
    }

    pub fn ends_with_row(&self) -> bool {
        matches!(self.pieces.last(), Some(Piece::Row(_)))
    }

    pub fn ends_with_newline(&self) -> bool {
        match self.pieces.last() {
            Some(Piece::Text(span)) => span.text.ends_with('\n'),
            Some(Piece::Row(_)) => true,
            None => true,
        }
    }

    pub fn plain(&self) -> String {
        let mut out = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Text(span) => out.push_str(&span.text),
                Piece::Row(cells) => {
                    out.push_str(
                        &cells
                            .iter()
                            .map(Styled::plain)
                            .collect::<Vec<_>>()
                            .join("  "),
                    );
                    out.push('\n');
                }
            }
        }
        out
    }

    pub fn width(&self) -> usize {
        self.plain()
            .lines()
            .map(|line| line.width())
            .max()
            .unwrap_or(0)
    }

    pub fn labelled(mut self, labels: &[Rc<str>]) -> Self {
        if labels.is_empty() {
            return self;
        }
        for piece in &mut self.pieces {
            match piece {
                Piece::Text(span) => {
                    let mut merged = labels.to_vec();
                    merged.append(&mut span.labels);
                    span.labels = merged;
                }
                Piece::Row(cells) => {
                    for cell in cells.iter_mut() {
                        *cell = std::mem::take(cell).labelled(labels);
                    }
                }
            }
        }
        self
    }

    pub fn backgrounded(mut self, rgb: (u8, u8, u8)) -> Self {
        self.each_span(&mut |span| {
            span.bg.get_or_insert(rgb);
        });
        self
    }

    pub fn colored(mut self, rgb: (u8, u8, u8)) -> Self {
        self.each_span(&mut |span| {
            span.rgb.get_or_insert(rgb);
        });
        self
    }

    pub fn linked(mut self, url: &str) -> Self {
        let url: Rc<str> = Rc::from(url);
        self.each_span(&mut |span| {
            span.link.get_or_insert_with(|| Rc::clone(&url));
        });
        self
    }

    fn each_span(&mut self, f: &mut dyn FnMut(&mut Span)) {
        for piece in &mut self.pieces {
            match piece {
                Piece::Text(span) => f(span),
                Piece::Row(cells) => {
                    for cell in cells.iter_mut() {
                        cell.each_span(f);
                    }
                }
            }
        }
    }

    pub fn flattened(&self) -> Vec<Span> {
        let mut out = Vec::new();
        for piece in &self.pieces {
            match piece {
                Piece::Text(span) => out.push(span.clone()),
                Piece::Row(cells) => {
                    for (index, cell) in cells.iter().enumerate() {
                        if index > 0 {
                            out.push(Span {
                                text: "  ".to_owned(),
                                ..Span::default()
                            });
                        }
                        out.extend(cell.flattened());
                    }
                    out.push(Span {
                        text: "\n".to_owned(),
                        ..Span::default()
                    });
                }
            }
        }
        out
    }

    pub fn from_spans(spans: Vec<Span>) -> Self {
        Self {
            pieces: spans
                .into_iter()
                .filter(|span| !span.text.is_empty())
                .map(Piece::Text)
                .collect(),
        }
    }

    pub fn truncate_end(&self, width: usize, ellipsis: &Styled) -> Styled {
        if self.width() <= width {
            return self.clone();
        }
        let room = width.saturating_sub(ellipsis.width());
        let mut used = 0;
        let mut spans = Vec::new();
        for span in self.flattened() {
            let mut kept = String::new();
            for c in span.text.chars() {
                let w = c.width().unwrap_or(0);
                if used + w > room {
                    break;
                }
                used += w;
                kept.push(c);
            }
            let full = kept.len() == span.text.len();
            spans.push(Span { text: kept, ..span });
            if !full {
                break;
            }
        }
        let mut out = Styled::from_spans(spans);
        out.push(ellipsis.clone());
        out
    }

    pub fn truncate_start(&self, width: usize, ellipsis: &Styled) -> Styled {
        if self.width() <= width {
            return self.clone();
        }
        let room = width.saturating_sub(ellipsis.width());
        let mut used = 0;
        let mut spans = Vec::new();
        for span in self.flattened().into_iter().rev() {
            let mut kept: Vec<char> = Vec::new();
            for c in span.text.chars().rev() {
                let w = c.width().unwrap_or(0);
                if used + w > room {
                    break;
                }
                used += w;
                kept.push(c);
            }
            let full = kept.len() == span.text.chars().count();
            spans.push(Span {
                text: kept.into_iter().rev().collect(),
                ..span
            });
            if !full {
                break;
            }
        }
        spans.reverse();
        let mut out = ellipsis.clone();
        out.push(Styled::from_spans(spans));
        out
    }

    pub fn indent(&self, prefix: &Styled) -> Styled {
        let mut out = Styled::new();
        let mut at_line_start = true;
        for span in self.flattened() {
            let mut rest = span.text.as_str();
            while !rest.is_empty() {
                let (line, newline) = match rest.find('\n') {
                    Some(index) => (&rest[..index], true),
                    None => (rest, false),
                };
                if at_line_start && !line.is_empty() {
                    out.push(prefix.clone());
                }
                if !line.is_empty() {
                    out.push(Styled::from_spans(vec![Span {
                        text: line.to_owned(),
                        ..span.clone()
                    }]));
                    at_line_start = false;
                }
                if newline {
                    out.push_str("\n");
                    at_line_start = true;
                    rest = &rest[line.len() + 1..];
                } else {
                    rest = "";
                }
            }
        }
        out
    }
}

pub fn pad(content: &Styled, width: usize, fill: &str, start: bool, end: bool) -> Styled {
    let current = content.width();
    if current >= width {
        return content.clone();
    }
    let fill = if fill.is_empty() { " " } else { fill };
    let missing = width - current;
    let (before, after) = match (start, end) {
        (true, true) => (missing / 2, missing - missing / 2),
        (true, false) => (missing, 0),
        _ => (0, missing),
    };
    let repeat = |count: usize| fill.chars().cycle().take(count).collect::<String>();
    let mut out = Styled::text(repeat(before));
    out.push(content.clone());
    out.push_str(&repeat(after));
    out
}
