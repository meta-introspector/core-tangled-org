//! The client side of `git-receive-pack`: turn a set of reference updates plus a packfile into the
//! request a git server expects, and read back what it did.
//!
//! ### Layering
//!
//! ```text
//! caller (gitmirror)   implements gix_transport::client::async_io::Transport over its own HTTP
//!                      client; builds the packfile from the advertisement this crate exposes
//!         |
//! gix-transport        handshake(): info/refs GET, content-type check, `# service=` validation,
//!                      redirect re-basing, Capabilities parsing
//!         |
//! THIS CRATE           advertisement -> ReceivePackAdvertisement, capability selection,
//!                      command-block encoding, report-status parsing
//! ```
//!
//! Object walking and pack generation are deliberately *not* here. They are the only CPU-bound
//! stage, they are already interruptible (`gix_pack::data::output::count::objects` takes a
//! `should_interrupt`), and they belong wherever the caller can bound them — a blocking pool, its
//! own cancellation. Everything in this crate is either pure byte work or an `await` on the
//! transport, so it is safe to run inline on an async task.
//!
//! ### Staging
//!
//! [`Session::connect`] performs the handshake; the caller then reads [`Session::advertised`] to
//! decide its updates and build its pack; [`Session::upload_pack`] sends them. The split is a data
//! dependency, not a style: `expected_old` comes from the advertised refs, and the pack's exclusion
//! set comes from the advertised tips plus `.have` lines, so neither exists before the handshake.
//! Staging it this way also puts the caller's CPU work *between* two awaits, where `spawn_blocking`
//! and cancellation are trivial and stay out of this crate.
//!
//! ### Protocol version
//!
//! v0 only. Protocol v2 defined `ls-refs`, `fetch` and `object-info` and no push command, so
//! `git-receive-pack` answers v0 regardless of what the client asks for. Construct the transport
//! with `Protocol::V1`, which is the only value that sends no `Git-Protocol` header at all.

pub mod advertisement;
pub mod command;
pub mod report;

mod error;
pub use error::Error;

mod session;
pub use session::Session;

mod types;
pub use types::*;
