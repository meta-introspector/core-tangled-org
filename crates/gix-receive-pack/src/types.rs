//! The vocabulary of a push: what the remote offers, what the caller asks for, what came back.
//!
//! Parsing and encoding live in the phase modules ([`crate::advertisement`], [`crate::command`],
//! [`crate::report`]); this is only the data they move between them.

use std::collections::HashMap;

use gix_hash::ObjectId;
use gix_object::bstr::BString;
use gix_ref::FullName;

/// Everything the remote said in the `git-receive-pack` handshake.
///
/// Parsed by [`crate::advertisement::from_v1_lines`], reached through [`crate::Session::advertised`].
pub struct ReceivePackAdvertisement {
    pub server_protocol_version: gix_transport::Protocol,
    // state
    pub capabilities: gix_transport::client::Capabilities,
    pub remote_refs: HashMap<FullName, ObjectId>,
    pub advertised_haves: Vec<ObjectId>,
}

pub struct Update {
    pub name: FullName,
    pub expected_old: ObjectId,
    pub new: ObjectId,
}

/// Opt-in capabilities. Each is refused when the remote did not advertise it, rather than sent and
/// silently ignored. Checked in [`crate::Session::upload_pack`]; a caller that wants to fail
/// *before* spending seconds on a pack can consult [`crate::Session::advertised`] first.
pub struct Options<'a> {
    pub atomic: bool,
    pub push_options: &'a [BString],
    pub quiet: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefUpdateStatus {
    pub name: BString,
    /// `Err` is the `ng` reason from remote.
    pub status: Result<(), BString>,
}
