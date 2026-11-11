mod artifact;
mod blocklist;
mod collaborators;
mod comment;
mod grant;
mod import;
mod indexers;
mod label;
mod manifest;
mod members;
mod pull;
mod reaction;
mod registry;
mod social;
mod stored;
mod ticket;
pub use artifact::{Artifact, ArtifactChange, ArtifactCob};
pub use blocklist::{Blocklist, BlocklistChange, BlocklistCob};
pub use indexers::{
    IndexerAllow, IndexerAllowChange, IndexerAllowCob, IndexerBlocks, IndexerBlocksChange,
    IndexerBlocksCob,
};
pub use label::{LabelDef, LabelDefChange, LabelDefCob};
pub use manifest::{Manifest, ManifestChange, ManifestCob};

pub use collaborators::{Collaborators, CollaboratorsChange, CollaboratorsCob};
pub use comment::{Comment, CommentChange, CommentCob, stored_subject};
pub use grant::{Accept, Effect, Entry, Grant, GrantChange, GrantList, Invite, Removal};
pub use import::{ImportError, verify_cob_ref};
pub use members::{Members, MembersChange, MembersCob};
pub use pull::{Patch, PatchChange, PatchCob};
pub use reaction::{Reaction, ReactionChange, ReactionCob, ReactionKind};
pub use registry::{
    Deregistration, Policy, Publish, Registration, RegistrationField, Registry, RegistryChange,
    RegistryError, Rename, RepoRecord, RepoRef, RepoRegistryCob, Retired, Spindle, deregister_repo,
    mark_repo_deleted, publish_repo, register_repo, rename_repo, retire_repo, set_repo_policy,
    set_repo_spindle,
};
pub use social::{
    AnyBody, AnySocialChange, Creation, Editing, Emission, Erasure, Opening, SettleError, Settled,
    Social, SocialBody, SocialChange, SocialCob, SocialObject, SocialState, decode_social,
};
pub use stored::{
    Editor, Stamp, StoredComment, StoredDeclaration, StoredManifest, StoredReaction, StoredTicket,
};
pub use ticket::{
    Ticket, TicketChange, TicketCob, history_model_of, reserves_erased_key, settle_stored,
    social_collections, social_root_address, social_state, validate_stored,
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
        let _ = crate::decode_social(data);
        let _ = crate::CommentChange::decode(data);
        let _ = crate::ReactionChange::decode(data);
        let _ = crate::LabelDefChange::decode(data);
        let _ = crate::PatchChange::decode(data);
        let _ = crate::ManifestChange::decode(data);
        let _ = crate::IndexerAllowChange::decode(data);
        let _ = crate::IndexerBlocksChange::decode(data);
        let _ = crate::ArtifactChange::decode(data);
    }

    pub fn ref_parse(data: &[u8]) {
        let _ = knot_types::RefName::new(String::from_utf8_lossy(data))
            .ok()
            .and_then(|name| knot_cob::parse_cob_ref(&name));
    }
}
