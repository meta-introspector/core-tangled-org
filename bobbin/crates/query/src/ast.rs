use core::fmt;

use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;

/// the byte range of a part of the query
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub const fn len(self) -> usize {
        self.end - self.start
    }

    pub const fn is_empty(self) -> bool {
        self.start == self.end
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Query {
    pub clauses: Vec<Clause>,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }

    /// the free text terms and their negation flags
    pub fn text(&self) -> impl Iterator<Item = (&Text, bool)> {
        self.clauses.iter().filter_map(|c| match &c.term {
            Term::Text(t) => Some((t, c.negated)),
            _ => None,
        })
    }

    pub fn has_text(&self) -> bool {
        self.text().any(|(_, negated)| !negated)
    }

    pub fn sort(&self) -> Option<Sort> {
        self.clauses.iter().find_map(|c| match c.term {
            Term::Sort(s) => Some(s),
            _ => None,
        })
    }

    /// returns true if a clause applies only to tickets
    pub fn targets_tickets(&self) -> bool {
        self.clauses.iter().any(|c| c.term.is_ticket_only())
    }

    pub fn targets_repos(&self) -> bool {
        self.clauses.iter().any(|c| c.term.is_repo_only())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Clause {
    pub negated: bool,
    pub span: Span,
    pub term: Term,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Term {
    Text(Text),
    /// matches one of these states
    State(Vec<TicketState>),
    /// matches one of these kinds
    Kind(Vec<TicketKind>),
    /// matches one of these label names
    Label(Vec<String>),
    /// matches one of these dids
    Author(Vec<Did<DefaultStr>>),
    Assignee(Vec<Did<DefaultStr>>),
    Language(Vec<String>),
    Sort(Sort),
}

impl Term {
    pub fn is_ticket_only(&self) -> bool {
        matches!(
            self,
            Self::State(_) | Self::Kind(_) | Self::Label(_) | Self::Assignee(_)
        )
    }

    pub fn is_repo_only(&self) -> bool {
        matches!(self, Self::Language(_))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Text {
    Word(String),
    Phrase(String),
}

impl Text {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Word(s) | Self::Phrase(s) => s,
        }
    }

    pub fn is_phrase(&self) -> bool {
        matches!(self, Self::Phrase(_))
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum TicketState {
    Open,
    Closed,
    Completed,
}

impl TicketState {
    pub const ALL: [Self; 3] = [Self::Open, Self::Closed, Self::Completed];

    /// the value in the record
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Completed => "completed",
        }
    }

    /// also accepts merged for completed pulls
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "open" => Some(Self::Open),
            "closed" => Some(Self::Closed),
            "completed" | "merged" => Some(Self::Completed),
            _ => None,
        }
    }
}

impl fmt::Display for TicketState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum TicketKind {
    Issue,
    Pull,
}

impl TicketKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Pull => "pull",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "issue" | "issues" => Some(Self::Issue),
            "pull" | "pulls" | "pr" => Some(Self::Pull),
            _ => None,
        }
    }
}

impl fmt::Display for TicketKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Sort {
    #[default]
    Relevance,
    CreatedDesc,
    CreatedAsc,
}

impl Sort {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::CreatedDesc => "created-desc",
            Self::CreatedAsc => "created-asc",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "relevance" | "best-match" => Some(Self::Relevance),
            "created-desc" | "created" | "newest" => Some(Self::CreatedDesc),
            "created-asc" | "oldest" => Some(Self::CreatedAsc),
            _ => None,
        }
    }
}

impl fmt::Display for Sort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
