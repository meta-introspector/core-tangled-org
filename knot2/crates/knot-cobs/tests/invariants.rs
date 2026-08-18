mod common;

use common::{
    account, at, build_members, cob_ref, fixture, forked_members, forked_members_object, grant,
    home, members_store, owner_of, registration, registry_with, rkey, signer, write_cob_commit,
};
use knot_cob::{ChangePayload, CobError, CobHome, CobId, CobStore, Evaluate};
use knot_cobs::{
    Accept, CollaboratorsChange, ImportError, Invite, MembersChange, MembersCob, RegistryChange,
    RegistryError, Removal, RepoRef, RepoRegistryCob, Standing, deregister_repo, register_repo,
    verify_cob_ref,
};
use knot_git::RefUpdate;
use knot_runtime::Signer;
use knot_types::{ActorId, OwnerDid, RepoDid, TypeName};
use proptest::prelude::*;
use serde::Serialize;

#[test]
fn forked_acl_is_rejected_not_merged() {
    let forked = forked_members(
        1,
        (MembersChange::Add(grant("seed", "seed", 1)), 1),
        (
            MembersChange::Remove(Removal {
                subject: account("nel"),
            }),
            2,
        ),
        (MembersChange::Add(grant("nel", "olaren", 3)), 3),
        (MembersChange::Add(grant("teq", "teq", 4)), 4),
    );
    assert!(
        matches!(forked, Err(CobError::ForkedHistory { .. })),
        "forked ACL is refused regardless of which branch a merge would favor"
    );
}

fn accepted(subject: &str, seconds: i64) -> MembersChange {
    MembersChange::Accept(Accept {
        subject: account(subject),
        verified_at: at(seconds),
    })
}

#[test]
fn only_invited_accounts_gain_standing_and_first_verification_wins() {
    let uninvited = build_members(
        3,
        &[
            (MembersChange::Add(grant("olaren", "olaren", 1)), 1),
            (accepted("nel", 2), 2),
        ],
    );
    assert!(
        uninvited.standing(&account("nel")).is_none(),
        "nel has a standing from an acceptance the knot never offered"
    );

    let twice = build_members(
        4,
        &[
            (MembersChange::Add(grant("nel", "olaren", 1)), 1),
            (accepted("nel", 2), 2),
            (accepted("nel", 9), 9),
        ],
    );
    assert_eq!(
        twice.get(&account("nel")).unwrap().verified_at,
        Some(at(2)),
        "a refold keeps the first verification time, and a later acceptance can't move it"
    );
}

#[test]
fn linear_member_semantics() {
    let readd = build_members(
        2,
        &[
            (MembersChange::Add(grant("nel", "olaren", 1)), 1),
            (
                MembersChange::Remove(Removal {
                    subject: account("nel"),
                }),
                2,
            ),
            (MembersChange::Add(grant("nel", "teq", 3)), 3),
        ],
    );
    assert!(
        readd.standing(&account("nel")).is_some(),
        "linear re-add after a remove is a legitimate decision and takes effect"
    );

    let stale_remove = build_members(
        20,
        &[
            (MembersChange::Add(grant("nel", "olaren", 5)), 5),
            (
                MembersChange::Remove(Removal {
                    subject: account("nel"),
                }),
                2,
            ),
        ],
    );
    assert!(
        stale_remove.standing(&account("nel")).is_none(),
        "in a linear chain Remove is Add's child, so it applies last even with an older timestamp"
    );

    let signed_by_one = build_members(1, &[(MembersChange::Add(grant("nel", "olaren", 9)), 1)]);
    assert_eq!(
        signed_by_one.get(&account("nel")).unwrap().added_by,
        account("olaren"),
        "added_by is whatever the payload claims, unrelated to who signed"
    );
    let signed_by_another =
        build_members(99, &[(MembersChange::Add(grant("nel", "olaren", 9)), 1)]);
    assert_eq!(
        signed_by_one, signed_by_another,
        "a different signing key over an identical payload yields identical state"
    );

    let once = build_members(
        10,
        &[
            (MembersChange::Add(grant("nel", "nel", 1)), 1),
            (
                MembersChange::Remove(Removal {
                    subject: account("nel"),
                }),
                2,
            ),
        ],
    );
    let twice = build_members(
        10,
        &[
            (MembersChange::Add(grant("nel", "nel", 1)), 1),
            (
                MembersChange::Remove(Removal {
                    subject: account("nel"),
                }),
                2,
            ),
            (
                MembersChange::Remove(Removal {
                    subject: account("nel"),
                }),
                3,
            ),
        ],
    );
    assert_eq!(once, twice, "replaying a remove is idempotent");
    assert!(once.is_empty());

    let created_at = build_members(
        13,
        &[
            (MembersChange::Add(grant("nel", "olaren", 100)), 1),
            (
                MembersChange::Remove(Removal {
                    subject: account("nel"),
                }),
                2,
            ),
            (MembersChange::Add(grant("nel", "teq", 50)), 3),
        ],
    );
    let entry = created_at.get(&account("nel")).unwrap();
    assert_eq!(entry.added_by, account("teq"), "last linear Add wins");
    assert_eq!(
        entry.created_at,
        at(50),
        "the later Add's created_at takes effect even though it is older than an earlier entry's"
    );
}

#[test]
fn verify_rejects_a_change_with_a_forged_signature() {
    let (_dir, repo) = fixture();
    let nsid = MembersChange::type_name();
    let owner = owner_of(32);
    let payload = MembersChange::Add(grant("nel", "nel", 1)).encode().unwrap();
    let root = write_cob_commit(&repo, &nsid, &payload, &[], &owner, 1);
    let object = CobId::new(root);
    repo.update_ref(&RefUpdate::Create {
        name: cob_ref(&nsid, object),
        new: root,
    })
    .unwrap();

    let store = CobStore::new(&repo);
    assert!(
        store.get::<MembersCob>(object).is_ok(),
        "read path materializes without checking signatures, by design"
    );
    assert!(
        matches!(
            store.verify::<MembersCob>(&home(), object, &owner),
            Err(CobError::UnverifiedChange { .. })
        ),
        "import verification catches forged signature the read path trusts"
    );
}

#[derive(Serialize)]
struct WireRegister<'a> {
    op: &'a str,
    data: WireRegistration<'a>,
}

#[derive(Serialize)]
struct WireRegistration<'a> {
    owner: &'a str,
    rkey: &'a str,
    name: &'a str,
    repo: &'a str,
    created_at: i64,
}

fn encode_register(rkey: &str, name: &str) -> Vec<u8> {
    serde_ipld_dagcbor::to_vec(&WireRegister {
        op: "register",
        data: WireRegistration {
            owner: "did:plc:nel",
            rkey,
            name,
            repo: "did:plc:squid",
            created_at: 1,
        },
    })
    .unwrap()
}

#[test]
fn malformed_repo_name_or_rkey_is_rejected_at_decode() {
    assert!(
        RegistryChange::decode(&encode_register("anemone", "anemone")).is_ok(),
        "control: well-formed wire payload decodes"
    );
    assert!(
        RegistryChange::decode(&encode_register("anemone", "../../etc/passwd")).is_err(),
        "traversal repo name fails newtype validation during decode, never reaching a ref"
    );
    assert!(
        RegistryChange::decode(&encode_register("anemone", "refs/heads/main")).is_err(),
        "name with path separators is rejected at decode"
    );
    assert!(
        RegistryChange::decode(&encode_register("not a record key", "anemone")).is_err(),
        "rkey outside record-key grammar is rejected at decode"
    );
    assert!(
        RegistryChange::decode(&encode_register("..", "anemone")).is_err(),
        "reserved '..' rkey is rejected at decode"
    );
}

#[test]
fn registry_handler_guards() {
    let (_dir, repo) = fixture();
    let key = signer(70);
    let store = CobStore::new(&repo);
    let object = registry_with(&repo, &key, "anemone", "squid");
    let nel = || OwnerDid::new("did:plc:nel").unwrap();
    let squid = || RepoDid::new("did:plc:squid").unwrap();

    let already = register_repo(
        &store,
        &home(),
        object,
        registration("olaren", "fork", "squid", 2),
        &key,
        at(2),
    );
    assert!(
        matches!(already, Err(RegistryError::AlreadyRegistered { .. })),
        "a repo DID already registered elsewhere cannot be claimed again"
    );

    let unregistered = deregister_repo(
        &store,
        &home(),
        object,
        RepoRef {
            owner: nel(),
            rkey: rkey("barnacle"),
        },
        squid(),
        &key,
        at(3),
    );
    assert!(matches!(
        unregistered,
        Err(RegistryError::NotRegistered { .. })
    ));

    let mismatch = deregister_repo(
        &store,
        &home(),
        object,
        RepoRef {
            owner: nel(),
            rkey: rkey("anemone"),
        },
        RepoDid::new("did:plc:whelk").unwrap(),
        &key,
        at(4),
    );
    assert!(
        matches!(mismatch, Err(RegistryError::RepoMismatch { .. })),
        "deregister whose expected repo doesn't match the keyed one is refused"
    );
    assert_eq!(
        store
            .get::<RepoRegistryCob>(object)
            .unwrap()
            .into_state()
            .resolve(&nel(), &rkey("anemone")),
        Some(&squid()),
        "a refused deregister left the registration intact"
    );

    register_repo(
        &store,
        &home(),
        object,
        registration("nel", "barnacle", "whelk", 5),
        &key,
        at(5),
    )
    .unwrap();
    assert_eq!(
        store
            .get::<RepoRegistryCob>(object)
            .unwrap()
            .into_state()
            .owner_of(&RepoDid::new("did:plc:whelk").unwrap()),
        Some(nel()),
        "a fresh repo DID lands"
    );

    deregister_repo(
        &store,
        &home(),
        object,
        RepoRef {
            owner: nel(),
            rkey: rkey("anemone"),
        },
        squid(),
        &key,
        at(6),
    )
    .unwrap();
    let after_deregister = store.get::<RepoRegistryCob>(object).unwrap().into_state();
    assert!(
        after_deregister.resolve(&nel(), &rkey("anemone")).is_none(),
        "a matching deregister removes the keyed repo"
    );
    assert_eq!(
        after_deregister.resolve(&nel(), &rkey("barnacle")),
        Some(&RepoDid::new("did:plc:whelk").unwrap()),
        "deregistering one repo leaves its sibling resolving"
    );
}

#[test]
fn add_member_handler_lands_a_grant() {
    let (_dir, repo) = fixture();
    let key = signer(81);
    let store = CobStore::new(&repo);
    let created = store
        .create(
            &home(),
            &MembersChange::Add(grant("nel", "nel", 1)),
            &key,
            at(1),
        )
        .unwrap();

    store
        .update_with_checkpointed::<MembersCob, CobError>(
            &home(),
            created.object,
            &key,
            at(2),
            |_| Ok(MembersChange::Add(grant("olaren", "nel", 2))),
        )
        .unwrap();

    let members = store
        .get::<MembersCob>(created.object)
        .unwrap()
        .into_state();
    assert!(members.standing(&account("olaren")).is_some());
}

#[test]
fn verify_cob_ref_boundary_cases() {
    let (_dir, repo, key, object) = members_store(
        90,
        &[
            (MembersChange::Add(grant("nel", "nel", 1)), 1),
            (MembersChange::Add(grant("olaren", "nel", 2)), 2),
        ],
    );
    let store = CobStore::new(&repo);
    let owner = ActorId::from_secp256k1(key.public_key().as_bytes());
    let refname = cob_ref(&MembersChange::type_name(), object);

    assert!(
        store.verify::<MembersCob>(&home(), object, &owner).is_ok(),
        "every change is validly signed by the owning key"
    );
    assert!(
        matches!(
            store.verify::<MembersCob>(&home(), object, &owner_of(31)),
            Err(CobError::UnverifiedChange { .. })
        ),
        "a change not authored by the claimed owner is refused at import"
    );

    assert_eq!(
        verify_cob_ref(&store, &home(), &refname, &owner).unwrap(),
        object,
        "a genuine object verifies through the namespace dispatcher"
    );
    assert!(matches!(
        verify_cob_ref(&store, &home(), &refname, &owner_of(91)),
        Err(ImportError::Cob(CobError::UnverifiedChange { .. }))
    ));

    let elsewhere = CobHome::from(&RepoDid::new("did:plc:limpet").unwrap());
    assert!(
        matches!(
            verify_cob_ref(&store, &elsewhere, &refname, &owner),
            Err(ImportError::Cob(CobError::UnverifiedChange { .. }))
        ),
        "an object pushed under a different repo home is refused at import"
    );

    assert!(matches!(
        verify_cob_ref(
            &store,
            &home(),
            &knot_types::RefName::new("refs/heads/main").unwrap(),
            &owner,
        ),
        Err(ImportError::NotCobRef(_))
    ));

    let stray = cob_ref(&TypeName::new("sh.tangled.test.unknown").unwrap(), object);
    assert!(matches!(
        verify_cob_ref(&store, &home(), &stray, &owner),
        Err(ImportError::UnknownType(_))
    ));

    let collaborators = store
        .create(
            &home(),
            &CollaboratorsChange::Add(grant("lyna", "nel", 1)),
            &key,
            at(1),
        )
        .unwrap()
        .object;
    let collab_ref = cob_ref(&CollaboratorsChange::type_name(), collaborators);
    assert_eq!(
        verify_cob_ref(&store, &home(), &collab_ref, &owner).unwrap(),
        collaborators,
        "the dispatcher routes a second namespace to its own resolver, not a hardcoded type"
    );

    let (_forked_dir, forked_repo, forked) = forked_members_object(
        95,
        (MembersChange::Add(grant("seed", "seed", 1)), 1),
        (MembersChange::Add(grant("nel", "olaren", 2)), 2),
        (
            MembersChange::Remove(Removal {
                subject: account("nel"),
            }),
            3,
        ),
        (MembersChange::Add(grant("teq", "teq", 4)), 4),
    );
    let forked_store = CobStore::new(&forked_repo);
    let forked_ref = cob_ref(&MembersChange::type_name(), forked);
    assert!(
        matches!(
            verify_cob_ref(&forked_store, &home(), &forked_ref, &owner_of(95)),
            Err(ImportError::Cob(CobError::ForkedHistory { .. }))
        ),
        "forked linear history is refused at import alongside the signature check"
    );
}

fn knot_signed(op: u8, subject: &str, when: i64) -> MembersChange {
    match op {
        0 => MembersChange::Invite(Invite(grant(subject, "olaren", when))),
        1 => MembersChange::Remove(Removal {
            subject: account(subject),
        }),
        _ => MembersChange::Add(grant(subject, "olaren", when)),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn only_a_grant_grandfathers_and_only_an_acceptance_verifies(
        ops in prop::collection::vec((0u8..3, 0u8..3), 1..24)
    ) {
        let author = ActorId::from_secp256k1(&[0x02; 33]);
        let folded = ops
            .iter()
            .enumerate()
            .fold(MembersCob::initial(), |state, (step, (op, who))| {
                let change = knot_signed(*op, &format!("s{who}"), step as i64 + 1);
                MembersCob::apply(state, change, &author)
            });

        let unearned: Vec<(u8, Option<Standing>)> = (0u8..3)
            .map(|who| (who, folded.standing(&account(&format!("s{who}")))))
            .filter(|(who, standing)| match standing {
                Some(Standing::Accepted { .. }) => true,
                Some(Standing::Grandfathered { .. }) => {
                    !ops.iter().any(|(op, subject)| *op == 2 && subject == who)
                }
                _ => false,
            })
            .collect();
        prop_assert!(
            unearned.is_empty(),
            "standings the knot signed for on its own: {unearned:?}"
        );
    }
}
