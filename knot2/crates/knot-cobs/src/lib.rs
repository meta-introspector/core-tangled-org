mod social;
mod stored;
pub use knot_record::reaction::ReactionKind;

pub use social::{
    Artifact, Comment, IndexerAllow, IndexerBlocks, LabelDef, Manifest, Opening, Patch, Reaction,
    SocialBody, Ticket, social_collections,
};
pub use stored::{
    Editor, Stamp, StoredComment, StoredDeclaration, StoredManifest, StoredReaction, StoredTicket,
};

#[doc(hidden)]
pub mod fuzz {
    pub fn ref_parse(data: &[u8]) {
        let _ = knot_types::RefName::new(String::from_utf8_lossy(data))
            .ok()
            .and_then(|name| knot_cob::parse_cob_ref(&name));
    }
}
