mod blocklist;
mod collaborators;
mod grant;
mod members;
mod registry;
mod social;
mod stored;
pub use knot_record::reaction::ReactionKind;

pub use blocklist::{Blocklist, BlocklistChange, BlocklistCob};
pub use collaborators::{Collaborators, CollaboratorsChange, CollaboratorsCob};
pub use grant::{Accept, Effect, Entry, Grant, GrantChange, GrantList, Invite, Removal};
pub use members::{Members, MembersChange, MembersCob};
pub use registry::{
    Deregistration, Policy, Publish, Registration, RegistrationField, Registry, RegistryChange,
    RegistryError, Rename, RepoRecord, RepoRef, RepoRegistryCob, Retired, Spindle, deregister_repo,
    mark_repo_deleted, publish_repo, register_repo, rename_repo, retire_repo, set_repo_policy,
    set_repo_spindle,
};
pub use social::{
    Artifact, Comment, IndexerAllow, IndexerBlocks, LabelDef, Manifest, Opening, Patch, Reaction,
    SocialBody, Ticket, social_collections,
};
pub use stored::{
    Editor, Stamp, StoredComment, StoredDeclaration, StoredManifest, StoredReaction, StoredTicket,
};

#[doc(hidden)]
pub mod fuzz {
    use knot_cob::ChangePayload;

    use crate::{BlocklistChange, CollaboratorsChange, MembersChange, RegistryChange};

    pub fn change_decode(data: &[u8]) {
        let _ = RegistryChange::decode(data);
        let _ = MembersChange::decode(data);
        let _ = BlocklistChange::decode(data);
        let _ = CollaboratorsChange::decode(data);
    }

    pub fn ref_parse(data: &[u8]) {
        let _ = knot_types::RefName::new(String::from_utf8_lossy(data))
            .ok()
            .and_then(|name| knot_cob::parse_cob_ref(&name));
    }
}
