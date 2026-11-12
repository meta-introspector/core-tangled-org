//! parses a search query of free text and key:value qualifiers

mod ast;
mod error;
mod lex;
mod lower;

pub use ast::{Clause, Query, Sort, Span, Term, Text, TicketKind, TicketState};
pub use error::{QueryError, QueryErrorKind, QueryErrors};
pub use lower::{
    MAX_CLAUSES, MAX_QUALIFIER_VALUES, MAX_QUERY_LEN, QUALIFIERS, parse, parse_lenient,
};
