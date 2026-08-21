pub mod replay;
pub use replay::function::replay;

/// The extra commit headers that are dropped from a replayed commit because rewriting it
/// invalidates them.
pub const STALE_HEADERS: &[&str] = &["gpgsig", "gpgsig-sha256", "mergetag"];
