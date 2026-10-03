pub mod classify;
#[cfg(feature = "repo")]
mod langs;
mod linguist;

pub use classify::LanguageName;
#[cfg(feature = "repo")]
pub use langs::analyze;
