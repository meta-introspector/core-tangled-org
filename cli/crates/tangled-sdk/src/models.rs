//! The data types of the API.
//!
//! The SDK uses the record types that [`lexicons`] generates
//! from the Tangled lexicons. The models here add the data that the appview
//! adds to a record, for example the author and the state.

pub mod comments;
pub mod identity;
pub mod issues;
pub mod labels;
pub mod pulls;
pub mod repos;
pub mod tickets;

pub use comments::Comment;
pub use identity::Identity;
pub use issues::Issue;
pub use labels::LabelDefinition;
pub use pulls::{Patch, Pull};
pub use repos::Repo;
pub use tickets::{Author, Ticket, TicketKind, TicketRecord, TicketState};
