mod blocklist;
mod collaborators;
mod comment;
mod grant;
mod import;
mod issue;
mod label;
mod members;
mod pull;
mod reaction;
mod registry;
mod social;
pub use blocklist::{Blocklist, BlocklistChange, BlocklistCob};
pub use label::{
    DefRef, LabelDef, LabelDefChange, LabelDefCob, LabelOp, LabelOpChange, LabelOpCob, LabelVerb,
    OpOperand, OperandValue,
};

pub use collaborators::{Collaborators, CollaboratorsChange, CollaboratorsCob};
pub use comment::{Comment, CommentChange, CommentCob};
pub use grant::{Accept, Effect, Entry, Grant, GrantChange, Invite, Removal, Roll};
pub use import::{ImportError, verify_cob_ref};
pub use issue::{
    Issue, IssueChange, IssueCob, IssueStateChange, IssueStateCob, Transition, social_collections,
    social_state,
};
pub use members::{Members, MembersChange, MembersCob};
pub use pull::{Pull, PullChange, PullCob, PullStatusChange, PullStatusCob, StatusTransition};
pub use reaction::{Reaction, ReactionChange, ReactionCob, ReactionKind};
pub use registry::{
    Policy, Registration, RegistrationField, Registry, RegistryChange, RegistryError, Rename,
    RepoRecord, RepoRef, RepoRegistryCob, deregister_repo, register_repo, rename_repo,
    set_repo_policy,
};
pub use social::{
    AnyBody, AnySocialChange, Creation, Editing, Emission, Erasure, Opening, Social, SocialBody,
    SocialChange, SocialCob, SocialObject, SocialState, decode_social,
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
        let _ = crate::PullChange::decode(data);
        let _ = crate::PullStatusChange::decode(data);
        let _ = crate::LabelOpChange::decode(data);
    }

    pub fn ref_parse(data: &[u8]) {
        let _ = knot_cob::parse_cob_ref(&String::from_utf8_lossy(data));
    }
}
