pub trait StateKind: Copy + Eq + std::hash::Hash + std::fmt::Debug + Send + Sync + 'static {
    fn wire(self) -> &'static str;
}

/// `org.tangled.track.defs#ticketState`
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TicketStateKind {
    #[default]
    Open,
    Closed,
    Completed,
}

impl StateKind for TicketStateKind {
    fn wire(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
            Self::Completed => "completed",
        }
    }
}

impl TicketStateKind {
    pub fn from_ticket(state: &str) -> Option<Self> {
        match state {
            "open" => Some(Self::Open),
            "closed" => Some(Self::Closed),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }
}
