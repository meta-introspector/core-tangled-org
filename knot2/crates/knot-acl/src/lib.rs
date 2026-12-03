use std::collections::BTreeSet;

use knot_index::{CollaborationConsent, Index, MemberStatus, Resolved};
use knot_types::{
    AccountDid, AdmissionPolicy, Blocked, ContributionPermission, ContributionPolicy, Membership,
    OwnerDid, RepoDid, RepoPolicy, RepoRole,
};

pub use knot_types::Decision;

mod lfs;
mod repos;
mod viewer;

pub use lfs::{Lfs, RepoLfs, RepoLfsWriter, StillAllowed};
pub use repos::{
    ContributeGrant, LeaseRefreshAccess, PushGrant, ReadGrant, Recheck, Repos, Social,
    can_attach_private_import, fork_import_grant, lease_refresh_access, owns, privately_hosted,
    publicly_readable, push_grant, read_grant, read_grant_by_path, read_grant_with_lease,
    still_pushes,
};
pub use viewer::{
    Admitted, IndexerRefused, ListedIndexer, Member, NamedSpindle, Viewer, knot_indexer,
};

pub trait Acl {
    fn is_admin(&self, who: &AccountDid) -> bool;
    fn admission(&self) -> AdmissionPolicy;
    fn is_blocked(&self, who: &AccountDid) -> Resolved<bool>;
    fn repo_owner(&self, repo: &RepoDid) -> Resolved<Option<OwnerDid>>;
}

fn confirmed(resolved: Resolved<bool>) -> bool {
    matches!(resolved, Resolved::Ready(true))
}

fn ownership(acl: &impl Acl, who: &AccountDid, repo: &RepoDid) -> Resolved<bool> {
    acl.repo_owner(repo)
        .map(|owner| owner.is_some_and(|owner| owner.is(who)))
}

fn owns_repo(acl: &impl Acl, who: &AccountDid, repo: &RepoDid) -> bool {
    confirmed(ownership(acl, who, repo))
}

fn not_blocked(acl: &impl Acl, who: &AccountDid) -> bool {
    acl.is_admin(who) || matches!(acl.is_blocked(who), Resolved::Ready(false))
}

pub fn can_admin_knot(acl: &impl Acl, who: &AccountDid) -> Decision {
    Decision::allow_if(acl.is_admin(who))
}

fn closed_to_outsiders(acl: &impl Acl) -> bool {
    matches!(acl.admission(), AdmissionPolicy::Closed)
}

pub fn needs_membership(acl: &impl Acl, who: &AccountDid) -> bool {
    !acl.is_admin(who) && closed_to_outsiders(acl)
}

pub fn can_create_repo(acl: &impl Acl, membership: &MemberStatus<'_>) -> Decision {
    let who = membership.subject();
    Decision::allow_if(
        acl.is_admin(who)
            || (not_blocked(acl, who) && (!closed_to_outsiders(acl) || membership.granted())),
    )
}

pub fn can_push(acl: &impl Acl, consent: &CollaborationConsent<'_>) -> Decision {
    let who = consent.subject();
    Decision::allow_if(
        not_blocked(acl, who) && (owns_repo(acl, who, consent.repo()) || consent.granted()),
    )
}

pub fn can_manage_collaborators(acl: &impl Acl, who: &AccountDid, repo: &RepoDid) -> Decision {
    Decision::allow_if(not_blocked(acl, who) && owns_repo(acl, who, repo))
}

pub fn can_set_contribution_policy(acl: &impl Acl, who: &AccountDid, repo: &RepoDid) -> Decision {
    Decision::allow_if(not_blocked(acl, who) && (acl.is_admin(who) || owns_repo(acl, who, repo)))
}

pub fn can_delete_repo(acl: &impl Acl, who: &AccountDid, repo: &RepoDid) -> Decision {
    Decision::allow_if(not_blocked(acl, who) && (acl.is_admin(who) || owns_repo(acl, who, repo)))
}

pub struct RepoAccess<'a> {
    collaboration: &'a CollaborationConsent<'a>,
    membership: &'a MemberStatus<'a>,
    policy: &'a RepoPolicy,
}

impl<'a> RepoAccess<'a> {
    pub fn of(
        collaboration: &'a CollaborationConsent<'a>,
        membership: &'a MemberStatus<'a>,
        policy: &'a RepoPolicy,
    ) -> Option<Self> {
        let one_subject = collaboration.subject() == membership.subject();
        let one_repo = collaboration.repo() == policy.repo();
        (one_subject && one_repo).then_some(Self {
            collaboration,
            membership,
            policy,
        })
    }

    pub const fn subject(&self) -> &'a AccountDid {
        self.collaboration.subject()
    }

    pub const fn repo(&self) -> &'a RepoDid {
        self.collaboration.repo()
    }

    pub const fn policy(&self) -> ContributionPolicy {
        self.policy.policy()
    }
}

pub fn repo_role(acl: &impl Acl, access: &RepoAccess) -> Resolved<RepoRole> {
    let who = access.subject();
    ownership(acl, who, access.repo()).map(|owns| {
        match (
            owns,
            access.collaboration.granted(),
            acl.is_admin(who),
            access.membership.granted(),
        ) {
            (true, ..) => RepoRole::Owner,
            (_, true, ..) => RepoRole::Collaborator,
            (.., true, member) => RepoRole::KnotAdmin(Membership::of(member)),
            (.., true) => RepoRole::Member,
            _ => RepoRole::Stranger,
        }
    })
}

pub fn permission_of(acl: &impl Acl, access: &RepoAccess) -> Resolved<ContributionPermission> {
    let blocked = if not_blocked(acl, access.subject()) {
        Blocked::No
    } else {
        Blocked::Yes
    };
    repo_role(acl, access).map(|role| ContributionPermission::new(blocked, role, access.policy()))
}

pub fn can_contribute(acl: &impl Acl, access: &RepoAccess) -> Resolved<Decision> {
    permission_of(acl, access).map(ContributionPermission::contributes)
}

pub fn can_moderate(acl: &impl Acl, access: &RepoAccess) -> Resolved<Decision> {
    permission_of(acl, access).map(ContributionPermission::moderates)
}

pub struct KnotAcl<'a> {
    admins: &'a BTreeSet<AccountDid>,
    policy: AdmissionPolicy,
    index: &'a Index,
}

impl<'a> KnotAcl<'a> {
    pub fn new(
        admins: &'a BTreeSet<AccountDid>,
        policy: AdmissionPolicy,
        index: &'a Index,
    ) -> Self {
        Self {
            admins,
            policy,
            index,
        }
    }
}

impl Acl for KnotAcl<'_> {
    fn is_admin(&self, who: &AccountDid) -> bool {
        self.admins.contains(who)
    }

    fn admission(&self) -> AdmissionPolicy {
        self.policy
    }

    fn is_blocked(&self, who: &AccountDid) -> Resolved<bool> {
        self.index.is_blocked(who)
    }

    fn repo_owner(&self, repo: &RepoDid) -> Resolved<Option<OwnerDid>> {
        self.index.owner_of(repo)
    }
}

#[cfg(test)]
mod tests {
    use knot_types::OfferedKey;

    use super::*;

    fn acc(suffix: &str) -> AccountDid {
        AccountDid::new(format!("did:plc:{suffix}")).unwrap()
    }

    fn owner(suffix: &str) -> OwnerDid {
        OwnerDid::new(format!("did:plc:{suffix}")).unwrap()
    }

    fn repo(suffix: &str) -> RepoDid {
        RepoDid::new(format!("did:plc:{suffix}")).unwrap()
    }

    fn joined(who: &AccountDid) -> MemberStatus<'_> {
        MemberStatus::assumed((), who, true)
    }

    fn outside(who: &AccountDid) -> MemberStatus<'_> {
        MemberStatus::assumed((), who, false)
    }

    fn collaborating<'a>(repo: &'a RepoDid, who: &'a AccountDid) -> CollaborationConsent<'a> {
        CollaborationConsent::assumed(repo, who, true)
    }

    fn ungranted<'a>(repo: &'a RepoDid, who: &'a AccountDid) -> CollaborationConsent<'a> {
        CollaborationConsent::assumed(repo, who, false)
    }

    struct Fake {
        admins: BTreeSet<AccountDid>,
        admission: AdmissionPolicy,
        blocked: Resolved<bool>,
        owner: Resolved<Option<OwnerDid>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                admins: BTreeSet::new(),
                admission: AdmissionPolicy::Closed,
                blocked: Resolved::Ready(false),
                owner: Resolved::Warming,
            }
        }

        fn admin(mut self, who: &str) -> Self {
            self.admins.insert(acc(who));
            self
        }

        fn open(mut self) -> Self {
            self.admission = AdmissionPolicy::Open;
            self
        }

        fn blocked(mut self, resolved: Resolved<bool>) -> Self {
            self.blocked = resolved;
            self
        }

        fn owner(mut self, resolved: Resolved<Option<OwnerDid>>) -> Self {
            self.owner = resolved;
            self
        }
    }

    impl Acl for Fake {
        fn is_admin(&self, who: &AccountDid) -> bool {
            self.admins.contains(who)
        }

        fn admission(&self) -> AdmissionPolicy {
            self.admission
        }

        fn is_blocked(&self, _who: &AccountDid) -> Resolved<bool> {
            self.blocked.clone()
        }

        fn repo_owner(&self, _repo: &RepoDid) -> Resolved<Option<OwnerDid>> {
            self.owner.clone()
        }
    }

    fn access_of<'a>(
        collaboration: &'a CollaborationConsent<'a>,
        membership: &'a MemberStatus<'a>,
        policy: &'a RepoPolicy,
    ) -> RepoAccess<'a> {
        RepoAccess::of(collaboration, membership, policy)
            .expect("one access is one subject on one repo")
    }

    fn policy_for(repo: &RepoDid, policy: ContributionPolicy) -> RepoPolicy {
        RepoPolicy::new(repo.clone(), policy)
    }

    fn allowed(decision: Resolved<Decision>) -> bool {
        matches!(decision, Resolved::Ready(Decision::Allow))
    }

    #[test]
    fn an_admin_who_doesnt_own_and_doesnt_collaborate_gets_exactly_the_moderation_verbs() {
        let acl = Fake::new()
            .admin("nel")
            .owner(Resolved::Ready(Some(owner("olaren"))));
        let who = acc("nel");
        let target = repo("anemone");
        let collaboration = ungranted(&target, &who);
        let membership = outside(&who);
        let anyone = policy_for(&target, ContributionPolicy::Anyone);
        let members = policy_for(&target, ContributionPolicy::Members);
        let collaborators = policy_for(&target, ContributionPolicy::Collaborators);

        assert_eq!(
            repo_role(&acl, &access_of(&collaboration, &membership, &anyone)),
            Resolved::Ready(RepoRole::KnotAdmin(Membership::Outsider))
        );
        assert!(
            allowed(can_moderate(
                &acl,
                &access_of(&collaboration, &membership, &anyone)
            )),
            "Operator may take down what it publishes"
        );
        assert!(
            !allowed(can_contribute(
                &acl,
                &access_of(&collaboration, &membership, &collaborators)
            )),
            "moderating somebody's repo doesn't make admin one of its authors"
        );
        assert!(!allowed(can_contribute(
            &acl,
            &access_of(&collaboration, &membership, &members)
        )));
        assert!(
            allowed(can_contribute(
                &acl,
                &access_of(&collaboration, &membership, &anyone)
            )),
            "under Anyone admin contributes on the same footing as strangers"
        );
        assert!(
            !can_push(&acl, &collaboration).is_allowed(),
            "Admin carve-out stops at moderation. It never reaches git"
        );
        assert!(!can_manage_collaborators(&acl, &who, &target).is_allowed());

        let membership = joined(&who);
        assert_eq!(
            repo_role(&acl, &access_of(&collaboration, &membership, &members)),
            Resolved::Ready(RepoRole::KnotAdmin(Membership::Member)),
            "Admin set doesn't strip somebody of membership they also have"
        );
    }

    #[test]
    fn ownership_outranks_collaboration_outranks_the_admin_set_outranks_membership() {
        let target = repo("anemone");
        let who = acc("nel");
        type Case = (&'static str, Fake, bool, bool, Resolved<RepoRole>);
        let cases: Vec<Case> = vec![
            (
                "an_owner_who_is_also_a_collaborator_reads_as_the_owner",
                Fake::new()
                    .admin("nel")
                    .owner(Resolved::Ready(Some(owner("nel")))),
                true,
                true,
                Resolved::Ready(RepoRole::Owner),
            ),
            (
                "a_collaborator_in_the_admin_set_reads_as_a_collaborator",
                Fake::new()
                    .admin("nel")
                    .owner(Resolved::Ready(Some(owner("olaren")))),
                true,
                false,
                Resolved::Ready(RepoRole::Collaborator),
            ),
            (
                "a_member_who_never_collaborated_reads_as_a_member",
                Fake::new().owner(Resolved::Ready(Some(owner("olaren")))),
                false,
                true,
                Resolved::Ready(RepoRole::Member),
            ),
            (
                "nobody_at_all_reads_as_a_stranger",
                Fake::new().owner(Resolved::Ready(Some(owner("olaren")))),
                false,
                false,
                Resolved::Ready(RepoRole::Stranger),
            ),
            (
                "warming_ownership_answers_warming_rather_than_a_demoted_role",
                Fake::new(),
                false,
                false,
                Resolved::Warming,
            ),
        ];
        let anyone = policy_for(&target, ContributionPolicy::Anyone);
        cases
            .iter()
            .for_each(|(label, acl, collaborates, member, expected)| {
                let collaboration = CollaborationConsent::assumed(&target, &who, *collaborates);
                let membership = MemberStatus::assumed((), &who, *member);
                let access = access_of(&collaboration, &membership, &anyone);
                assert_eq!(repo_role(acl, &access), *expected, "{label}");
            });
    }

    #[test]
    fn the_blocklist_decides_admission_not_identity() {
        let target = repo("anemone");
        let who = acc("nel");
        let collaboration = collaborating(&target, &who);
        let membership = joined(&who);
        [Resolved::Ready(true), Resolved::Warming]
            .into_iter()
            .for_each(|blocked| {
                let acl = Fake::new()
                    .blocked(blocked)
                    .owner(Resolved::Ready(Some(owner("olaren"))));
                let anyone = policy_for(&target, ContributionPolicy::Anyone);
                let access = access_of(&collaboration, &membership, &anyone);
                assert_eq!(
                    repo_role(&acl, &access),
                    Resolved::Ready(RepoRole::Collaborator),
                    "Blocklist decides admission, not who somebody is"
                );
                assert!(
                    !allowed(can_contribute(&acl, &access)),
                    "Blocked subject doesn't write, whatever policy runs underneath"
                );
            });
    }

    #[test]
    fn one_access_is_one_subject_on_one_repo() {
        let target = repo("anemone");
        let elsewhere = repo("barnacle");
        let (nel, olaren) = (acc("nel"), acc("olaren"));
        let collaboration = collaborating(&target, &nel);
        let here = policy_for(&target, ContributionPolicy::Anyone);
        let there = policy_for(&elsewhere, ContributionPolicy::Anyone);
        assert!(
            RepoAccess::of(&collaboration, &joined(&olaren), &here).is_none(),
            "Role read off two subjects' consents would authorize account nobody consented to"
        );
        assert!(
            RepoAccess::of(&collaboration, &joined(&nel), &there).is_none(),
            "Access built from another repo's policy would authorize repository policy never named"
        );
        assert!(RepoAccess::of(&collaboration, &joined(&nel), &here).is_some());
    }

    #[test]
    fn an_admin_administers_and_creates_but_doesnt_push_arbitrary_repos() {
        let acl = Fake::new()
            .admin("nel")
            .owner(Resolved::Ready(Some(owner("olaren"))));
        let (nel, squid) = (acc("nel"), repo("squid"));
        assert_eq!(can_admin_knot(&acl, &nel), Decision::Allow);
        assert_eq!(can_create_repo(&acl, &outside(&nel)), Decision::Allow);
        assert_eq!(
            can_push(&acl, &ungranted(&squid, &nel)),
            Decision::Deny,
            "Knot admin can't push to somebody else's repo"
        );
    }

    #[test]
    fn decisions() {
        type Case = (&'static str, Fake, fn(&Fake) -> Decision, Decision);
        let cases: Vec<Case> = vec![
            (
                "a_member_creates_repos",
                Fake::new(),
                |acl| can_create_repo(acl, &joined(&acc("olaren"))),
                Decision::Allow,
            ),
            (
                "a_member_cant_administer_the_knot",
                Fake::new(),
                |acl| can_admin_knot(acl, &acc("olaren")),
                Decision::Deny,
            ),
            (
                "an_open_knot_lets_an_outsider_create",
                Fake::new().open(),
                |acl| can_create_repo(acl, &outside(&acc("teq"))),
                Decision::Allow,
            ),
            (
                "an_open_knot_doesnt_widen_push",
                Fake::new()
                    .open()
                    .owner(Resolved::Ready(Some(owner("nel")))),
                |acl| can_push(acl, &ungranted(&repo("squid"), &acc("teq"))),
                Decision::Deny,
            ),
            (
                "a_blocked_account_cant_create",
                Fake::new().open().blocked(Resolved::Ready(true)),
                |acl| can_create_repo(acl, &joined(&acc("squid"))),
                Decision::Deny,
            ),
            (
                "an_admin_is_immune_to_the_blocklist",
                Fake::new()
                    .open()
                    .admin("nel")
                    .blocked(Resolved::Ready(true)),
                |acl| can_create_repo(acl, &outside(&acc("nel"))),
                Decision::Allow,
            ),
            (
                "the_repo_owner_pushes",
                Fake::new().owner(Resolved::Ready(Some(owner("nel")))),
                |acl| can_push(acl, &ungranted(&repo("squid"), &acc("nel"))),
                Decision::Allow,
            ),
            (
                "a_collaborator_pushes_without_owning",
                Fake::new().owner(Resolved::Ready(Some(owner("nel")))),
                |acl| can_push(acl, &collaborating(&repo("squid"), &acc("olaren"))),
                Decision::Allow,
            ),
            (
                "push_allows_on_a_confirmed_collaborator_while_the_registry_warms",
                Fake::new().owner(Resolved::Warming),
                |acl| can_push(acl, &collaborating(&repo("squid"), &acc("olaren"))),
                Decision::Allow,
            ),
            (
                "push_allows_a_confirmed_owner_with_no_acceptance_behind_them",
                Fake::new().owner(Resolved::Ready(Some(owner("nel")))),
                |acl| can_push(acl, &ungranted(&repo("squid"), &acc("nel"))),
                Decision::Allow,
            ),
            (
                "push_denies_when_ownership_is_warming_and_not_a_collaborator",
                Fake::new().owner(Resolved::Warming),
                |acl| can_push(acl, &ungranted(&repo("squid"), &acc("nel"))),
                Decision::Deny,
            ),
            (
                "push_denies_an_unregistered_repo",
                Fake::new().owner(Resolved::Ready(None)),
                |acl| can_push(acl, &ungranted(&repo("squid"), &acc("nel"))),
                Decision::Deny,
            ),
            (
                "push_matches_a_did_web_owner_across_authority_case",
                Fake::new().owner(Resolved::Ready(Some(
                    OwnerDid::new("did:web:OYSTER.cafe").unwrap(),
                ))),
                |acl| {
                    can_push(
                        acl,
                        &ungranted(
                            &repo("squid"),
                            &AccountDid::new("did:web:oyster.cafe").unwrap(),
                        ),
                    )
                },
                Decision::Allow,
            ),
            (
                "push_denies_a_did_plc_owner_whose_case_differs",
                Fake::new().owner(Resolved::Ready(Some(OwnerDid::new("did:plc:ABC").unwrap()))),
                |acl| {
                    can_push(
                        acl,
                        &ungranted(&repo("squid"), &AccountDid::new("did:plc:abc").unwrap()),
                    )
                },
                Decision::Deny,
            ),
            (
                "manage_collaborators_fails_closed_while_ownership_is_warming",
                Fake::new().owner(Resolved::Warming),
                |acl| can_manage_collaborators(acl, &acc("olaren"), &repo("squid")),
                Decision::Deny,
            ),
            (
                "an_admin_is_authorized_before_the_projection_warms",
                Fake::new().admin("nel"),
                |acl| can_admin_knot(acl, &acc("nel")),
                Decision::Allow,
            ),
            (
                "an_admin_creates_before_the_projection_warms",
                Fake::new().admin("nel"),
                |acl| can_create_repo(acl, &outside(&acc("nel"))),
                Decision::Allow,
            ),
            (
                "an_admin_deletes_a_repo_before_the_registry_warms",
                Fake::new().admin("nel").owner(Resolved::Warming),
                |acl| can_delete_repo(acl, &acc("nel"), &repo("squid")),
                Decision::Allow,
            ),
        ];
        cases.iter().for_each(|(label, acl, eval, expected)| {
            assert_eq!(eval(acl), *expected, "{label}");
        });
    }

    #[test]
    fn a_blocked_owner_cannot_push_or_invite() {
        let acl = Fake::new()
            .owner(Resolved::Ready(Some(owner("squid"))))
            .blocked(Resolved::Ready(true));
        let (squid, anemone) = (acc("squid"), repo("anemone"));
        assert_eq!(
            can_push(&acl, &ungranted(&anemone, &squid)),
            Decision::Deny,
            "ban overrides ownership on write path"
        );
        assert_eq!(
            can_manage_collaborators(&acl, &squid, &anemone),
            Decision::Deny
        );
    }

    #[test]
    fn a_warming_blocklist_fails_create_and_push_closed() {
        let acl = Fake::new()
            .open()
            .blocked(Resolved::Warming)
            .owner(Resolved::Ready(Some(owner("squid"))));
        let (squid, anemone) = (acc("squid"), repo("anemone"));
        assert_eq!(
            can_create_repo(&acl, &joined(&squid)),
            Decision::Deny,
            "an unresolved blocklist could contain the ban, so create must fail closed"
        );
        assert_eq!(can_push(&acl, &ungranted(&anemone, &squid)), Decision::Deny);
    }

    #[test]
    fn a_stranger_is_denied_everything() {
        let acl = Fake::new().owner(Resolved::Ready(Some(owner("nel"))));
        let (teq, squid) = (acc("teq"), repo("squid"));
        assert_eq!(can_admin_knot(&acl, &teq), Decision::Deny);
        assert_eq!(can_create_repo(&acl, &outside(&teq)), Decision::Deny);
        assert_eq!(can_push(&acl, &ungranted(&squid, &teq)), Decision::Deny);
    }

    #[test]
    fn a_fully_warming_index_denies_every_index_backed_decision() {
        let acl = Fake::new();
        let (olaren, nel, squid) = (acc("olaren"), acc("nel"), repo("squid"));
        assert_eq!(can_create_repo(&acl, &outside(&olaren)), Decision::Deny);
        assert_eq!(can_push(&acl, &ungranted(&squid, &nel)), Decision::Deny);
    }

    #[test]
    fn is_allowed_reports_the_verdict() {
        assert!(Decision::Allow.is_allowed());
        assert!(!Decision::Deny.is_allowed());
    }

    #[test]
    fn only_the_repo_owner_manages_collaborators() {
        let acl = Fake::new()
            .admin("nel")
            .owner(Resolved::Ready(Some(owner("olaren"))));
        assert_eq!(
            can_manage_collaborators(&acl, &acc("olaren"), &repo("squid")),
            Decision::Allow,
            "repo owner manages its own collaborators"
        );
        assert_eq!(
            can_manage_collaborators(&acl, &acc("lyna"), &repo("squid")),
            Decision::Deny,
            "collaborator cannot manage collaborator set"
        );
        assert_eq!(
            can_manage_collaborators(&acl, &acc("nel"), &repo("squid")),
            Decision::Deny,
            "a knot admin's authority stops at the knot, and this repo answers to olaren"
        );
    }

    #[test]
    fn repo_deletion_is_the_owner_or_a_knot_admin() {
        let acl = Fake::new()
            .admin("nel")
            .owner(Resolved::Ready(Some(owner("olaren"))));
        assert_eq!(
            can_delete_repo(&acl, &acc("olaren"), &repo("squid")),
            Decision::Allow,
            "repo owner deletes its own repo"
        );
        assert_eq!(
            can_delete_repo(&acl, &acc("nel"), &repo("squid")),
            Decision::Allow,
            "knot admin deletes any repo"
        );
        assert_eq!(
            can_delete_repo(&acl, &acc("lyna"), &repo("squid")),
            Decision::Deny,
            "collaborator cannot delete the repo"
        );
    }

    mod integration {
        use super::*;
        use knot_cob::{CobHome, CobStore, KnotAuthored};
        use knot_cobs::{
            BlocklistChange, CollaboratorsChange, Grant, MembersChange, Registration,
            RegistryChange,
        };
        use knot_git::{Layout, Repo};
        use knot_runtime::{K256Signer, SeededEntropy};
        use knot_types::{KnotId, RepoName, RepoRkey, ServiceDid, UnixSeconds};
        use std::path::PathBuf;

        fn knot_home() -> CobHome {
            CobHome::from(&KnotId::new("did:web:knot.nel.pet").unwrap())
        }

        fn grant(subject: &str, at: i64) -> Grant {
            Grant {
                subject: acc(subject),
                added_by: acc("nel"),
                created_at: UnixSeconds::new(at),
            }
        }

        fn registration(
            owner_id: &str,
            key: &str,
            repo_did: &knot_types::RepoDid,
            at: i64,
        ) -> Registration {
            Registration::new(
                owner(owner_id),
                RepoRkey::new(key).unwrap(),
                RepoName::new(key).unwrap(),
                repo_did.clone(),
                UnixSeconds::new(at),
                ContributionPolicy::default(),
                knot_types::Visibility::default(),
                None,
            )
        }

        fn world() -> (tempfile::TempDir, PathBuf, Layout, K256Signer) {
            let dir = tempfile::tempdir().unwrap();
            let meta_path = dir.path().join("meta");
            Repo::create(&meta_path).unwrap();
            let layout = Layout::new(dir.path().join("repos"));
            let signer = K256Signer::generate(&SeededEntropy::new(1));
            (dir, meta_path, layout, signer)
        }

        fn seed<P: KnotAuthored>(
            store: &CobStore,
            home: &CobHome,
            change: &P,
            signer: &K256Signer,
            at: UnixSeconds,
        ) {
            store.create(home, change, signer, at).unwrap();
        }

        async fn creates(index: &Index, acl: &KnotAcl<'_>, who: &AccountDid) -> Decision {
            can_create_repo(acl, &index.member_status(who))
        }

        async fn pushes(
            index: &Index,
            acl: &KnotAcl<'_>,
            repo: &RepoDid,
            who: &AccountDid,
        ) -> Decision {
            can_push(acl, &index.collaboration_consent(repo, who))
        }

        #[tokio::test]
        async fn the_enforcer_decides_over_a_real_rebuilt_index() {
            let (_dir, meta_path, layout, signer) = world();
            let at = UnixSeconds::new;

            let meta = Repo::open(&meta_path).unwrap();
            let store = CobStore::new(&meta);
            let squid = repo("squid");
            seed(
                &store,
                &knot_home(),
                &MembersChange::Add(grant("olaren", 1)),
                &signer,
                at(1),
            );
            seed(
                &store,
                &knot_home(),
                &RegistryChange::Register(registration("nel", "anemone", &squid, 1)),
                &signer,
                at(1),
            );
            let git = layout.create(&squid).unwrap();
            seed(
                &CobStore::new(&git),
                &CobHome::from(&squid),
                &CollaboratorsChange::Add(grant("lyna", 1)),
                &signer,
                at(1),
            );

            let index = Index::new(&meta_path, layout.clone());
            index.rebuild().unwrap();
            index.ensure_collaborators(&squid).unwrap();
            let admins = BTreeSet::from([acc("nel")]);
            let acl = KnotAcl::new(&admins, AdmissionPolicy::Closed, &index);

            assert_eq!(can_admin_knot(&acl, &acc("nel")), Decision::Allow);
            assert_eq!(creates(&index, &acl, &acc("nel")).await, Decision::Allow);
            assert_eq!(
                pushes(&index, &acl, &squid, &acc("nel")).await,
                Decision::Allow,
                "nel owns squid in the registry"
            );

            assert_eq!(can_admin_knot(&acl, &acc("olaren")), Decision::Deny);
            assert_eq!(creates(&index, &acl, &acc("olaren")).await, Decision::Allow);
            assert_eq!(
                pushes(&index, &acl, &squid, &acc("olaren")).await,
                Decision::Deny,
                "member who is neither owner nor collaborator cannot push"
            );

            assert_eq!(
                pushes(&index, &acl, &squid, &acc("lyna")).await,
                Decision::Allow,
                "lyna collaborates on squid"
            );
            assert_eq!(creates(&index, &acl, &acc("lyna")).await, Decision::Deny);

            assert_eq!(
                pushes(&index, &acl, &squid, &acc("teq")).await,
                Decision::Deny
            );
            assert_eq!(creates(&index, &acl, &acc("teq")).await, Decision::Deny);

            let cold = Index::new(&meta_path, layout);
            let cold_acl = KnotAcl::new(&admins, AdmissionPolicy::Closed, &cold);
            assert_eq!(
                can_admin_knot(&cold_acl, &acc("nel")),
                Decision::Allow,
                "admin is config, answered before any rebuild"
            );
            assert_eq!(
                pushes(&cold, &cold_acl, &squid, &acc("nel")).await,
                Decision::Deny,
                "before rebuild owner lookup is warming, so push fails closed"
            );
            assert_eq!(
                creates(&cold, &cold_acl, &acc("olaren")).await,
                Decision::Deny
            );
        }

        #[tokio::test]
        async fn a_held_push_over_a_roster_that_cant_be_read_is_unavailable_except_to_its_owner() {
            let (_dir, meta_path, layout, signer) = world();
            let at = UnixSeconds::new;
            let squid = repo("squid");
            seed(
                &CobStore::new(&Repo::open(&meta_path).unwrap()),
                &knot_home(),
                &RegistryChange::Register(
                    registration("nel", "anemone", &squid, 1)
                        .with_visibility(knot_types::Visibility::Private),
                ),
                &signer,
                at(1),
            );
            let git = layout.create(&squid).unwrap();
            let roster = CobStore::new(&git);
            seed(
                &roster,
                &CobHome::from(&squid),
                &CollaboratorsChange::Add(grant("lyna", 1)),
                &signer,
                at(1),
            );
            let admins = BTreeSet::new();
            let warm = Index::new(&meta_path, layout.clone());
            warm.rebuild().unwrap();
            warm.ensure_collaborators(&squid).unwrap();
            let warm_acl = KnotAcl::new(&admins, AdmissionPolicy::Closed, &warm);
            let read = ReadGrant::internal(squid.clone());
            let held = |who: &str| push_grant(&warm_acl, &warm, &read, &acc(who)).unwrap();
            let (owner, collaborator) = (held("nel"), held("lyna"));

            // a second create on the roster makes the list unreadable to a cold index
            seed(
                &roster,
                &CobHome::from(&squid),
                &CollaboratorsChange::Add(grant("teq", 1)),
                &signer,
                at(2),
            );
            let cold = Index::new(&meta_path, layout);
            cold.rebuild().unwrap();
            let cold_acl = KnotAcl::new(&admins, AdmissionPolicy::Closed, &cold);
            assert_eq!(
                still_pushes(&cold_acl, &cold, &owner),
                Recheck::Allowed,
                "an owner's push doesn't wait on the collaborator list"
            );
            assert_eq!(
                still_pushes(&cold_acl, &cold, &collaborator),
                Recheck::Unavailable,
                "an unreadable list can't say a collaborator lost the right"
            );
            assert_eq!(
                still_pushes(&warm_acl, &warm, &collaborator),
                Recheck::Allowed
            );
        }

        #[tokio::test]
        async fn a_private_repo_reads_as_missing_to_everyone_but_its_members() {
            let (_dir, meta_path, layout, signer) = world();
            let at = UnixSeconds::new;

            let meta = Repo::open(&meta_path).unwrap();
            let store = CobStore::new(&meta);
            let squid = repo("squid");
            let limpet = repo("limpet");
            let registry = store
                .create(
                    &knot_home(),
                    &RegistryChange::Register(
                        registration("nel", "anemone", &squid, 1)
                            .with_visibility(knot_types::Visibility::Private),
                    ),
                    &signer,
                    at(1),
                )
                .unwrap();
            store
                .update(
                    &knot_home(),
                    registry.object,
                    &RegistryChange::Register(registration("nel", "barnacle", &limpet, 1)),
                    &signer,
                    at(1),
                )
                .unwrap();
            let git = layout.create(&squid).unwrap();
            let collaborators = CobStore::new(&git);
            let roster = collaborators
                .create(
                    &CobHome::from(&squid),
                    &CollaboratorsChange::Add(grant("lyna", 1)),
                    &signer,
                    at(1),
                )
                .unwrap();
            collaborators
                .update(
                    &CobHome::from(&squid),
                    roster.object,
                    &CollaboratorsChange::Add(grant("teq", 1)),
                    &signer,
                    at(1),
                )
                .unwrap();
            seed(
                &store,
                &knot_home(),
                &BlocklistChange::Add(grant("teq", 1)),
                &signer,
                at(1),
            );

            let index = Index::new(&meta_path, layout.clone());
            index.rebuild().unwrap();
            index.ensure_collaborators(&squid).unwrap();
            let reads = |repo: &RepoDid, viewer: Viewer| {
                read_grant(&index, repo.clone(), &viewer).map(|grant| grant.is_some())
            };

            assert_eq!(reads(&squid, Viewer::of(acc("nel"))), Resolved::Ready(true));
            assert_eq!(
                reads(&squid, Viewer::of(acc("lyna"))),
                Resolved::Ready(true)
            );
            for stranger in [Viewer::anonymous(), Viewer::of(acc("olaren"))] {
                assert_eq!(
                    reads(&squid, stranger),
                    reads(&repo("nobody"), Viewer::anonymous()),
                    "a stranger can't tell a private repo from a missing one"
                );
            }
            assert_eq!(
                reads(&squid, Viewer::of(acc("teq"))),
                Resolved::Ready(true),
                "reads follow the collaborator records, a knot ban takes people off those instead"
            );
            assert_eq!(
                reads(&limpet, Viewer::anonymous()),
                Resolved::Ready(true),
                "public repos stay open to anyone"
            );

            let offered = |seed: u8| OfferedKey::from_bytes(vec![seed]);
            let lease = knot_index::KeyTtl::DEFAULT.lease_from(at(0));
            for (who, seed) in [("nel", 1), ("lyna", 2), ("teq", 3), ("olaren", 4)] {
                index.keys().record(&acc(who), vec![offered(seed)], lease);
            }
            // a stranger can publish anyone's public key
            index
                .keys()
                .record(&acc("olaren"), vec![offered(1), offered(4)], lease);
            let reads_by_key =
                |repo: &RepoDid, key: OfferedKey| reads(repo, Viewer::keyed(key, at(0)));
            assert_eq!(reads_by_key(&squid, offered(2)), Resolved::Ready(true));
            assert_eq!(
                reads_by_key(&squid, offered(1)),
                Resolved::Ready(true),
                "the owner's key reads even when a stranger publishes it too"
            );
            for stranger in [offered(4), offered(9)] {
                assert_eq!(
                    reads_by_key(&squid, stranger),
                    reads(&repo("nobody"), Viewer::anonymous()),
                    "a key nobody on the repo publishes can't tell a private repo from a missing one"
                );
            }
            assert_eq!(
                reads_by_key(&limpet, offered(9)),
                Resolved::Ready(true),
                "public repos stay open to any key"
            );
            assert_eq!(
                reads(&squid, Viewer::keyed(offered(2), at(7_200))),
                Resolved::Ready(false),
                "a lapsed key lease reads as a stranger"
            );

            let cold = Index::new(&meta_path, layout);
            cold.rebuild().unwrap();
            assert_eq!(
                read_grant(&cold, squid.clone(), &Viewer::of(acc("lyna")))
                    .map(|grant| grant.is_some()),
                Resolved::Ready(false),
                "collaborators not loaded yet read as a stranger, never as warming"
            );
        }

        #[tokio::test]
        async fn a_token_bound_to_one_repo_reads_no_other_private_repo() {
            let (_dir, meta_path, layout, signer) = world();
            let at = UnixSeconds::new;
            let meta = Repo::open(&meta_path).unwrap();
            let store = CobStore::new(&meta);
            let (squid, urchin, limpet) = (repo("squid"), repo("urchin"), repo("limpet"));
            let spindle = ServiceDid::from(acc("spindle"));
            let private = |key: &str, repo: &RepoDid| {
                Registration::new(
                    owner("nel"),
                    RepoRkey::new(key).unwrap(),
                    RepoName::new(key).unwrap(),
                    repo.clone(),
                    at(1),
                    ContributionPolicy::default(),
                    knot_types::Visibility::Private,
                    Some(spindle.clone()),
                )
            };
            let registry = store
                .create(
                    &knot_home(),
                    &RegistryChange::Register(private("anemone", &squid)),
                    &signer,
                    at(1),
                )
                .unwrap();
            for change in [
                RegistryChange::Register(private("barnacle", &urchin)),
                RegistryChange::Register(registration("nel", "coral", &limpet, 1)),
            ] {
                store
                    .update(&knot_home(), registry.object, &change, &signer, at(1))
                    .unwrap();
            }
            for repo in [&squid, &urchin] {
                layout.create(repo).unwrap();
            }
            let index = Index::new(&meta_path, layout);
            index.rebuild().unwrap();
            for repo in [&squid, &urchin] {
                index.ensure_collaborators(repo).unwrap();
            }
            let reads = |repo: &RepoDid, viewer: &Viewer| {
                read_grant(&index, repo.clone(), viewer).map(|grant| grant.is_some())
            };

            let bound = Viewer::bound(acc("nel"), squid.clone());
            assert_eq!(reads(&squid, &bound), Resolved::Ready(true));
            assert_eq!(
                reads(&urchin, &bound),
                reads(&repo("nobody"), &Viewer::anonymous()),
                "the owner's token for squid reads urchin like a stranger"
            );
            assert_eq!(
                reads(&limpet, &bound),
                Resolved::Ready(true),
                "public repos stay open to it"
            );

            let knot_wide = Viewer::of(acc("nel"));
            assert_eq!(reads(&squid, &knot_wide), Resolved::Ready(true));
            assert_eq!(reads(&urchin, &knot_wide), Resolved::Ready(true));

            let ci = Viewer::spindle(spindle.clone(), squid.clone());
            assert_eq!(reads(&squid, &ci), Resolved::Ready(true));
            assert_eq!(
                reads(&urchin, &ci),
                Resolved::Ready(false),
                "a spindle bound to squid can't read urchin, though urchin names it too"
            );
        }

        #[test]
        fn a_private_fork_job_needs_a_private_destination_whose_owner_still_reads_the_source() {
            use knot_types::Visibility::{Private, Public};

            let (_dir, meta_path, layout, signer) = world();
            let at = UnixSeconds::new;
            let meta = Repo::open(&meta_path).unwrap();
            let store = CobStore::new(&meta);
            let source = repo("squid");
            let private = repo("limpet");
            let public = repo("snail");
            let home = knot_home();
            let registry = store
                .create(
                    &home,
                    &RegistryChange::Register(
                        registration("nel", "squid", &source, 1).with_visibility(Private),
                    ),
                    &signer,
                    at(1),
                )
                .unwrap();
            for registration in [
                registration("lyna", "limpet", &private, 2).with_visibility(Private),
                registration("lyna", "snail", &public, 3),
            ] {
                store
                    .update(
                        &home,
                        registry.object,
                        &RegistryChange::Register(registration),
                        &signer,
                        at(3),
                    )
                    .unwrap();
            }
            let git = layout.create(&source).unwrap();
            let collaborators = CobStore::new(&git);
            let home = CobHome::from(&source);
            let roster = collaborators
                .create(
                    &home,
                    &CollaboratorsChange::Add(grant("lyna", 1)),
                    &signer,
                    at(1),
                )
                .unwrap();
            let index = Index::new(&meta_path, layout);
            index.rebuild().unwrap();
            index.ensure_collaborators(&source).unwrap();
            let private_destination = ReadGrant::internal(private);
            let public_destination = ReadGrant::internal(public.clone());
            let grant = |source: &RepoDid, destination| {
                fork_import_grant(&index, source.clone(), destination)
            };
            assert_eq!(
                grant(&source, &private_destination),
                Resolved::Ready(Some((ReadGrant::internal(source.clone()), Private)))
            );
            assert_eq!(grant(&source, &public_destination), Resolved::Ready(None));
            assert_eq!(
                grant(&public, &private_destination),
                Resolved::Ready(Some((ReadGrant::internal(public.clone()), Public)))
            );

            collaborators
                .update(
                    &home,
                    roster.object,
                    &CollaboratorsChange::Remove(knot_cobs::Removal {
                        subject: acc("lyna"),
                    }),
                    &signer,
                    at(4),
                )
                .unwrap();
            index.refresh_collaborators(&source).unwrap();
            assert_eq!(grant(&source, &private_destination), Resolved::Ready(None));
        }

        #[tokio::test]
        async fn a_repo_re_registered_under_a_second_owner_grants_push_only_to_the_later_owner() {
            let (_dir, meta_path, layout, signer) = world();
            let at = UnixSeconds::new;

            let squid = repo("squid");
            layout.create(&squid).unwrap();

            let meta = Repo::open(&meta_path).unwrap();
            let store = CobStore::new(&meta);
            let created = store
                .create(
                    &knot_home(),
                    &RegistryChange::Register(registration("nel", "anemone", &squid, 1)),
                    &signer,
                    at(1),
                )
                .unwrap();
            store
                .update(
                    &knot_home(),
                    created.object,
                    &RegistryChange::Register(registration("olaren", "fork", &squid, 2)),
                    &signer,
                    at(2),
                )
                .unwrap();

            let index = Index::new(&meta_path, layout);
            index.rebuild().unwrap();
            let admins = BTreeSet::new();
            let acl = KnotAcl::new(&admins, AdmissionPolicy::Closed, &index);

            assert_eq!(
                pushes(&index, &acl, &squid, &acc("nel")).await,
                Decision::Deny,
                "re-register moves repo wholesale, so displaced owner loses push"
            );
            assert_eq!(
                pushes(&index, &acl, &squid, &acc("olaren")).await,
                Decision::Allow,
                "linear causal order gives later registrant deterministic ownership"
            );
        }

        #[tokio::test]
        async fn a_collaborator_on_an_unregistered_repo_cant_push_after_a_real_rebuild() {
            let (_dir, meta_path, layout, signer) = world();
            let at = UnixSeconds::new;

            let squid = repo("squid");
            let git = layout.create(&squid).unwrap();
            seed(
                &CobStore::new(&git),
                &CobHome::from(&squid),
                &CollaboratorsChange::Add(grant("lyna", 1)),
                &signer,
                at(1),
            );

            let index = Index::new(&meta_path, layout);
            index.rebuild().unwrap();
            let admins = BTreeSet::new();
            let acl = KnotAcl::new(&admins, AdmissionPolicy::Closed, &index);
            assert_eq!(
                pushes(&index, &acl, &squid, &acc("lyna")).await,
                Decision::Deny,
                "rebuild materializes collaborators only for registered repos, so a collaborator COB on an unregistered repo never warms and never grants a push"
            );
        }
    }
}
