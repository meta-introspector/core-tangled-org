use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::RepoDid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdmissionPolicy {
    #[default]
    Closed,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContributionPolicy {
    #[default]
    Anyone,
    Collaborators,
    Members,
}

impl ContributionPolicy {
    pub const fn allows(self, role: RepoRole) -> bool {
        match (self, role) {
            (_, RepoRole::Owner | RepoRole::Collaborator) => true,
            (Self::Anyone, _) => true,
            (Self::Members, RepoRole::Member | RepoRole::KnotAdmin(Membership::Member)) => true,
            (Self::Members, RepoRole::KnotAdmin(Membership::Outsider) | RepoRole::Stranger) => {
                false
            }
            (Self::Collaborators, _) => false,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Anyone => "anyone",
            Self::Collaborators => "collaborators",
            Self::Members => "members",
        }
    }
}

impl fmt::Display for ContributionPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    #[default]
    Public,
    Private,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    No,
    Yes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContributionPermission {
    blocked: Blocked,
    role: RepoRole,
    policy: ContributionPolicy,
}

impl ContributionPermission {
    pub const fn new(blocked: Blocked, role: RepoRole, policy: ContributionPolicy) -> Self {
        Self {
            blocked,
            role,
            policy,
        }
    }

    pub const fn role(self) -> RepoRole {
        self.role
    }

    pub const fn policy(self) -> ContributionPolicy {
        self.policy
    }

    pub const fn blocked(self) -> Blocked {
        self.blocked
    }

    pub const fn contributes(self) -> Decision {
        match self.blocked {
            Blocked::Yes => Decision::Deny,
            Blocked::No => Decision::allow_if(self.policy.allows(self.role)),
        }
    }

    pub const fn moderates(self) -> Decision {
        match self.blocked {
            Blocked::Yes => Decision::Deny,
            Blocked::No => Decision::allow_if(self.role.moderates()),
        }
    }
}

impl fmt::Display for ContributionPermission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let listed = match self.blocked {
            Blocked::Yes => " on the blocklist",
            Blocked::No => "",
        };
        write!(
            f,
            "{}{listed}, where contribution policy is {}",
            self.role, self.policy
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoPolicy {
    repo: RepoDid,
    policy: ContributionPolicy,
}

impl RepoPolicy {
    pub const fn new(repo: RepoDid, policy: ContributionPolicy) -> Self {
        Self { repo, policy }
    }

    pub const fn repo(&self) -> &RepoDid {
        &self.repo
    }

    pub const fn policy(&self) -> ContributionPolicy {
        self.policy
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Membership {
    Member,
    Outsider,
}

impl Membership {
    pub const fn of(member: bool) -> Self {
        if member { Self::Member } else { Self::Outsider }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepoRole {
    Owner,
    Collaborator,
    KnotAdmin(Membership),
    Member,
    Stranger,
}

impl RepoRole {
    pub const fn moderates(self) -> bool {
        matches!(self, Self::Owner | Self::Collaborator | Self::KnotAdmin(_))
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Collaborator => "collaborator",
            Self::KnotAdmin(Membership::Member) => "knot admin on the member grant list",
            Self::KnotAdmin(Membership::Outsider) => "knot admin",
            Self::Member => "member",
            Self::Stranger => "stranger",
        }
    }
}

impl fmt::Display for RepoRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Decision {
    Allow,
    Deny,
}

impl Decision {
    pub const fn is_allowed(self) -> bool {
        matches!(self, Decision::Allow)
    }

    pub const fn allow_if(granted: bool) -> Self {
        if granted {
            Decision::Allow
        } else {
            Decision::Deny
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Blocked, ContributionPermission, ContributionPolicy, Membership, RepoRole};

    const EVERY_ROLE: [RepoRole; 6] = [
        RepoRole::Owner,
        RepoRole::Collaborator,
        RepoRole::KnotAdmin(Membership::Member),
        RepoRole::KnotAdmin(Membership::Outsider),
        RepoRole::Member,
        RepoRole::Stranger,
    ];

    #[test]
    fn a_knot_admin_moderates_without_being_a_maintainer_of_somebody_else_s_repo() {
        let outsider = RepoRole::KnotAdmin(Membership::Outsider);
        let enrolled = RepoRole::KnotAdmin(Membership::Member);
        assert!(
            outsider.moderates() && enrolled.moderates(),
            "admin carve-out exists for operator to moderate knot's text"
        );
        assert!(
            !matches!(outsider, RepoRole::Owner | RepoRole::Collaborator)
                && !matches!(enrolled, RepoRole::Owner | RepoRole::Collaborator),
            "Admin's authority stops at knot, and maintenance answers to owner"
        );
    }

    #[test]
    fn each_policy_allows_exactly_the_roles_beneath_it() {
        let cases: &[(ContributionPolicy, &[RepoRole])] = &[
            (ContributionPolicy::Anyone, &EVERY_ROLE),
            (
                ContributionPolicy::Members,
                &[
                    RepoRole::Owner,
                    RepoRole::Collaborator,
                    RepoRole::KnotAdmin(Membership::Member),
                    RepoRole::Member,
                ],
            ),
            (
                ContributionPolicy::Collaborators,
                &[RepoRole::Owner, RepoRole::Collaborator],
            ),
        ];
        let every = EVERY_ROLE;
        cases.iter().for_each(|(policy, admitted)| {
            every.iter().for_each(|role| {
                assert_eq!(
                    policy.allows(*role),
                    admitted.contains(role),
                    "{policy:?} disagrees about {role:?}"
                );
            });
        });
    }

    #[test]
    fn default_policy_accepts_strangers_text() {
        assert_eq!(
            ContributionPolicy::default(),
            ContributionPolicy::Anyone,
            "policies nobody chose open repos rather than walling them off"
        );
    }

    #[test]
    fn a_blocked_subject_doesnt_contribute_or_moderate_whatever_it_would_otherwise_be() {
        let every_role = EVERY_ROLE;
        let every_policy = [
            ContributionPolicy::Anyone,
            ContributionPolicy::Members,
            ContributionPolicy::Collaborators,
        ];
        every_policy.iter().for_each(|policy| {
            every_role.iter().for_each(|role| {
                let banned = ContributionPermission::new(Blocked::Yes, *role, *policy);
                assert!(
                    !banned.contributes().is_allowed(),
                    "Banned {role:?} doesn't write anything under {policy:?}"
                );
                assert!(
                    !banned.moderates().is_allowed(),
                    "Banned {role:?} doesn't moderate anything under {policy:?}"
                );
                let permission = ContributionPermission::new(Blocked::No, *role, *policy);
                assert_eq!(
                    permission.contributes().is_allowed(),
                    policy.allows(*role),
                    "Unbanned {role:?} contributes exactly as far as {policy:?} allows"
                );
                assert_eq!(
                    permission.moderates().is_allowed(),
                    role.moderates(),
                    "Unbanned {role:?} moderates exactly as its role allows"
                );
            });
        });
    }
}
