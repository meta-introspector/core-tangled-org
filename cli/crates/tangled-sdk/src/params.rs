//! The parameter types of the handlers and the builders.

/// The sort order of a list, by the time of creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Direction {
    /// Oldest first.
    Ascending,
    /// Newest first. This is the default.
    #[default]
    Descending,
}

impl Direction {
    /// Returns the value of the `order` parameter: `asc` or `desc`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ascending => "asc",
            Self::Descending => "desc",
        }
    }

    pub(crate) fn sort(self) -> &'static str {
        match self {
            Self::Ascending => "created-asc",
            Self::Descending => "created-desc",
        }
    }
}

/// The record key of a ticket or a comment.
///
/// The ticket calls take `impl Into<Rkey>`, so all of these work:
///
/// ```no_run
/// # async fn run(issues: tangled::issues::IssueHandler, written: tangled::write::Written) -> tangled::Result<()> {
/// issues.read(42).send().await?;
/// issues.read("42").send().await?;
/// issues.read("#42").send().await?;
/// issues.read(&written).send().await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Rkey(String);

impl Rkey {
    /// Returns the record key as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn parse(raw: &str) -> Self {
        Self(raw.trim().trim_start_matches('#').to_owned())
    }
}

impl std::fmt::Display for Rkey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for Rkey {
    fn from(raw: &str) -> Self {
        Self::parse(raw)
    }
}

impl From<String> for Rkey {
    fn from(raw: String) -> Self {
        Self::parse(&raw)
    }
}

impl From<&String> for Rkey {
    fn from(raw: &String) -> Self {
        Self::parse(raw)
    }
}

impl From<u64> for Rkey {
    fn from(number: u64) -> Self {
        Self(number.to_string())
    }
}

impl From<&Rkey> for Rkey {
    fn from(rkey: &Rkey) -> Self {
        rkey.clone()
    }
}

impl From<&crate::write::Written> for Rkey {
    fn from(written: &crate::write::Written) -> Self {
        Self(written.rkey())
    }
}

impl From<&crate::models::Ticket> for Rkey {
    fn from(ticket: &crate::models::Ticket) -> Self {
        Self(ticket.rkey())
    }
}

impl From<&crate::models::Issue> for Rkey {
    fn from(issue: &crate::models::Issue) -> Self {
        Self(issue.rkey())
    }
}

impl From<&crate::models::Pull> for Rkey {
    fn from(pull: &crate::models::Pull) -> Self {
        Self(pull.rkey())
    }
}

impl From<&crate::models::Comment> for Rkey {
    fn from(comment: &crate::models::Comment) -> Self {
        Self(crate::util::rkey_of(&comment.uri).unwrap_or_default())
    }
}
