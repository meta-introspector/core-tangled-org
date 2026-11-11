use knot_types::{Blocked, ContributionPermission, Decision, RecordCollection, RepoRole};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    Contribution,
    Reaction,
    Moderation,
    Ownership,
    Triage,
    Collaboration,
    // owner and collaborators add, only the owner changes or removes
    Allowlist,
}

impl Opening {
    pub fn decide(self, permission: ContributionPermission) -> Decision {
        match self {
            Self::Contribution | Self::Reaction => permission.contributes(),
            Self::Moderation => Decision::allow_if(
                permission.contributes().is_allowed() || permission.moderates().is_allowed(),
            ),
            Self::Ownership => Decision::allow_if(
                permission.blocked() == Blocked::No && matches!(permission.role(), RepoRole::Owner),
            ),
            Self::Triage | Self::Collaboration | Self::Allowlist => Decision::allow_if(
                permission.blocked() == Blocked::No
                    && matches!(permission.role(), RepoRole::Owner | RepoRole::Collaborator),
            ),
        }
    }

    pub fn admits_edit(self, permission: ContributionPermission, own: bool) -> bool {
        match self {
            Self::Contribution | Self::Reaction | Self::Moderation => {
                (own && permission.contributes().is_allowed())
                    || permission.moderates().is_allowed()
            }
            Self::Ownership | Self::Allowlist => Self::Ownership.decide(permission).is_allowed(),
            Self::Collaboration => Self::Collaboration.decide(permission).is_allowed(),
            Self::Triage => false,
        }
    }

    pub fn admits_erase(self, permission: ContributionPermission, own: bool) -> bool {
        match self {
            Self::Contribution => permission.moderates().is_allowed(),
            Self::Reaction | Self::Moderation | Self::Triage => {
                own || permission.moderates().is_allowed()
            }
            Self::Ownership | Self::Allowlist => Self::Ownership.decide(permission).is_allowed(),
            Self::Collaboration => Self::Collaboration.decide(permission).is_allowed(),
        }
    }
}

/// A social collection: its NSID and who may open, edit and erase its records.
pub trait SocialBody {
    const COLLECTION: &'static str;
    const OPENING: Opening;

    fn collection() -> RecordCollection {
        RecordCollection::new(Self::COLLECTION).expect("a social collection is a valid nsid")
    }
}

macro_rules! social_bodies {
    ($($body:ident = $collection:expr, $opening:expr;)+) => {
        $(
            pub struct $body;

            impl SocialBody for $body {
                const COLLECTION: &'static str = $collection;
                const OPENING: Opening = $opening;
            }
        )+

        pub fn social_collections() -> [RecordCollection; [$(stringify!($body)),+].len()] {
            [$($body::collection()),+]
        }
    };
}

social_bodies! {
    Ticket = knot_record::ticket::TICKET_COLLECTION, Opening::Contribution;
    Comment = knot_record::comment::COMMENT_COLLECTION, Opening::Contribution;
    Reaction = knot_record::reaction::REACTION_COLLECTION, Opening::Reaction;
    LabelDef = knot_record::label::LABEL_DEF_COLLECTION, Opening::Collaboration;
    Patch = knot_record::pull::PATCH_COLLECTION, Opening::Contribution;
    Manifest = knot_record::manifest::MANIFEST_COLLECTION, Opening::Ownership;
    Artifact = knot_record::artifact::ARTIFACT_COLLECTION, Opening::Triage;
    IndexerAllow = knot_record::indexers::ALLOW_COLLECTION, Opening::Allowlist;
    IndexerBlocks = knot_record::indexers::BLOCKS_COLLECTION, Opening::Ownership;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openings_decide_from_role_policy_and_block() {
        use knot_types::{ContributionPolicy, Membership};
        [
            (
                Opening::Contribution,
                RepoRole::KnotAdmin(Membership::Outsider),
                ContributionPolicy::Collaborators,
                Blocked::No,
                Decision::Deny,
                "an admin can't open an issue on a collaborators-only repo",
            ),
            (
                Opening::Moderation,
                RepoRole::KnotAdmin(Membership::Outsider),
                ContributionPolicy::Collaborators,
                Blocked::No,
                Decision::Allow,
                "But closes one",
            ),
            (
                Opening::Moderation,
                RepoRole::Stranger,
                ContributionPolicy::Collaborators,
                Blocked::No,
                Decision::Deny,
                "Policy that shut the author out of editing shuts them out of transitions too",
            ),
            (
                Opening::Moderation,
                RepoRole::Stranger,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Allow,
                "And a contributor opens one",
            ),
            (
                Opening::Moderation,
                RepoRole::Owner,
                ContributionPolicy::Anyone,
                Blocked::Yes,
                Decision::Deny,
                "Blocklist outranks both roles",
            ),
            (
                Opening::Ownership,
                RepoRole::Owner,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Allow,
                "Owner defines repository labels",
            ),
            (
                Opening::Ownership,
                RepoRole::Owner,
                ContributionPolicy::Anyone,
                Blocked::Yes,
                Decision::Deny,
                "Blocklist outranks the owner's label defs too",
            ),
            (
                Opening::Ownership,
                RepoRole::KnotAdmin(Membership::Outsider),
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "an admin moderates labels and leaves authoring to the owner",
            ),
            (
                Opening::Ownership,
                RepoRole::Collaborator,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "a collaborator writes code and issues, and the owner writes the label set",
            ),
            (
                Opening::Collaboration,
                RepoRole::Collaborator,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Allow,
                "a collaborator adds to the label set",
            ),
            (
                Opening::Collaboration,
                RepoRole::Stranger,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "an open contribution policy doesn't let a stranger add labels",
            ),
            (
                Opening::Collaboration,
                RepoRole::Collaborator,
                ContributionPolicy::Anyone,
                Blocked::Yes,
                Decision::Deny,
                "a blocked collaborator adds nothing",
            ),
            (
                Opening::Triage,
                RepoRole::Collaborator,
                ContributionPolicy::Collaborators,
                Blocked::No,
                Decision::Allow,
                "a collaborator applies labels, the appview's repo:push rule",
            ),
            (
                Opening::Triage,
                RepoRole::Stranger,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "an open contribution policy accepts issues and rejects label ops",
            ),
            (
                Opening::Triage,
                RepoRole::KnotAdmin(Membership::Outsider),
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "repo:push is owner or collaborator, and a knot admin is neither",
            ),
        ]
        .into_iter()
        .for_each(|(opening, role, policy, blocked, expected, why)| {
            let permission = knot_types::ContributionPermission::new(blocked, role, policy);
            assert_eq!(opening.decide(permission), expected, "{why}");
        });
    }

    #[test]
    fn collaboration_edits_and_erasures_follow_the_role() {
        use knot_types::ContributionPolicy;
        let as_role =
            |role| ContributionPermission::new(Blocked::No, role, ContributionPolicy::Anyone);
        let collaborator = as_role(RepoRole::Collaborator);
        assert!(
            Opening::Collaboration.admits_edit(collaborator, true),
            "a collaborator rewrites the def they added"
        );
        assert!(
            Opening::Collaboration.admits_erase(collaborator, true),
            "a collaborator erases the def they added"
        );
        assert!(
            Opening::Collaboration.admits_erase(as_role(RepoRole::Owner), false),
            "the owner erases a def a collaborator added"
        );
    }

    #[test]
    fn an_allowlist_takes_a_collaborators_entry_but_only_the_owner_changes_it() {
        use knot_types::ContributionPolicy;
        let as_role =
            |role| ContributionPermission::new(Blocked::No, role, ContributionPolicy::Anyone);
        let owner = as_role(RepoRole::Owner);
        let collaborator = as_role(RepoRole::Collaborator);
        assert!(Opening::Allowlist.decide(collaborator).is_allowed());
        assert!(
            !Opening::Allowlist
                .decide(as_role(RepoRole::Stranger))
                .is_allowed()
        );
        assert!(
            !Opening::Allowlist.admits_edit(collaborator, true),
            "the collaborator who added an entry can't update it"
        );
        assert!(Opening::Allowlist.admits_edit(owner, false));
        assert!(!Opening::Allowlist.admits_erase(collaborator, true));
    }
}
