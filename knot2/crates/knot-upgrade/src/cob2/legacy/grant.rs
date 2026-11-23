use std::collections::BTreeMap;

use knot_types::{AccountDid, UnixSeconds};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub subject: AccountDid,
    pub added_by: AccountDid,
    pub created_at: UnixSeconds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite(pub Grant);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    pub subject: AccountDid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accept {
    pub subject: AccountDid,
    pub verified_at: UnixSeconds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub added_by: AccountDid,
    pub created_at: UnixSeconds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantList {
    entries: BTreeMap<AccountDid, Entry>,
}

impl GrantList {
    pub fn empty() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    pub fn apply_change(mut self, change: &impl GrantChange) -> Self {
        match change.effect() {
            Effect::Admit(grant) => {
                self.entries
                    .entry(grant.subject.clone())
                    .or_insert_with(|| Entry {
                        added_by: grant.added_by.clone(),
                        created_at: grant.created_at,
                    });
            }
            Effect::Revoke(subject) => {
                self.entries.remove(subject);
            }
            Effect::Noop(_) => {}
        }
        self
    }

    pub fn would_change(&self, change: &impl GrantChange) -> bool {
        match change.effect() {
            Effect::Admit(grant) => !self.entries.contains_key(&grant.subject),
            Effect::Revoke(subject) => self.entries.contains_key(subject),
            Effect::Noop(_) => false,
        }
    }

    pub fn contains(&self, subject: &AccountDid) -> bool {
        self.entries.contains_key(subject)
    }

    pub fn get(&self, subject: &AccountDid) -> Option<&Entry> {
        self.entries.get(subject)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&AccountDid, &Entry)> {
        self.entries.iter()
    }
}

#[derive(Debug)]
pub enum Effect<'a> {
    Admit(&'a Grant),
    Revoke(&'a AccountDid),
    Noop(&'a AccountDid),
}

pub trait GrantChange {
    fn effect(&self) -> Effect<'_>;

    fn subject(&self) -> &AccountDid {
        match self.effect() {
            Effect::Admit(grant) => &grant.subject,
            Effect::Revoke(subject) | Effect::Noop(subject) => subject,
        }
    }
}

macro_rules! grant_change {
    ($($payload:ident($binding:ident) => $effect:expr),+ $(,)?) => {
        $(impl GrantChange for $payload {
            fn effect(&self) -> Effect<'_> {
                let $binding = self;
                $effect
            }
        })+
    };
}

grant_change! {
    Grant(grant) => Effect::Admit(grant),
    Invite(invite) => Effect::Admit(&invite.0),
    Accept(accept) => Effect::Noop(&accept.subject),
    Removal(removal) => Effect::Revoke(&removal.subject),
}

macro_rules! grant_cob {
    (
        change = $change:ident,
        ops = { $($variant:ident($payload:ident)),+ $(,)? },
        cob = $cob:ident,
        state = $state:ident,
        type_name = $type_name:literal $(,)?
    ) => {
        #[derive(Debug, Clone, PartialEq, Eq, ::serde::Serialize, ::serde::Deserialize)]
        #[serde(tag = "op", content = "data", rename_all = "snake_case")]
        pub enum $change {
            $($variant($crate::cob2::legacy::grant::$payload)),+
        }

        impl $crate::cob2::legacy::grant::GrantChange for $change {
            fn effect(&self) -> $crate::cob2::legacy::grant::Effect<'_> {
                match self {
                    $($change::$variant(op) => $crate::cob2::legacy::grant::GrantChange::effect(op)),+
                }
            }
        }

        impl ::knot_cob::ChangePayload for $change {
            const TYPE: &'static str = $type_name;
        }

        impl ::knot_cob::KnotAuthored for $change {}

        pub type $state = $crate::cob2::legacy::grant::GrantList;

        pub struct $cob;

        impl ::knot_cob::Evaluate for $cob {
            type State = $state;
            type Change = $change;

            const HISTORY: ::knot_cob::HistoryModel = ::knot_cob::HistoryModel::Linear;

            fn initial() -> Self::State {
                $crate::cob2::legacy::grant::GrantList::empty()
            }

            fn apply(
                state: Self::State,
                change: Self::Change,
                _author: &::knot_types::ActorId,
            ) -> Self::State {
                state.apply_change(&change)
            }
        }

        impl ::knot_cob::Checkpoint for $cob {
            const SNAPSHOT_STRIDE: ::knot_cob::SnapshotStride =
                ::knot_cob::SnapshotStride::new(256);
            fn checkpoint_size(state: &Self::State) -> ::knot_cob::StateSize {
                ::knot_cob::StateSize::new(state.len())
            }
        }

        #[cfg(test)]
        #[test]
        fn the_change_declares_its_lexicon_type_and_applies_through_the_cob() {
            use ::knot_cob::{ChangePayload, Evaluate};

            let did = |value: &str| ::knot_types::AccountDid::new(value).unwrap();
            let change = $change::Add($crate::cob2::legacy::grant::Grant {
                subject: did("did:plc:nel"),
                added_by: did("did:plc:olaren"),
                created_at: ::knot_types::UnixSeconds::new(9),
            });
            let actor = ::knot_types::ActorId::from_secp256k1(&[0x02; 33]);
            assert_eq!($change::TYPE, $type_name);
            assert_eq!(
                $change::decode(&change.encode().unwrap()).unwrap(),
                change,
            "Change must decode from dag-cbor as itself, or its replay builds another grant list"
            );
            assert_eq!(
                $cob::apply($cob::initial(), change, &actor).len(),
                1,
            "Cob's `apply` has to write the change's subject into its grant list"
            );
        }
    };
}

pub(crate) use grant_cob;

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::MembersChange;
    use super::*;

    const ALPHABET: &[u8; 4] = b"giar";

    fn did(suffix: &str) -> AccountDid {
        AccountDid::new(format!("did:plc:{suffix}")).unwrap()
    }

    fn change(op: u8, subject: &str, added_by: &str, at: i64) -> MembersChange {
        let grant = Grant {
            subject: did(subject),
            added_by: did(added_by),
            created_at: UnixSeconds::new(at),
        };
        match op {
            b'g' => MembersChange::Add(grant),
            b'i' => MembersChange::Invite(Invite(grant)),
            b'a' => MembersChange::Accept(Accept {
                subject: grant.subject,
                verified_at: grant.created_at,
            }),
            _ => MembersChange::Remove(Removal {
                subject: grant.subject,
            }),
        }
    }

    fn fold(changes: Vec<MembersChange>) -> GrantList {
        changes
            .iter()
            .fold(GrantList::empty(), GrantList::apply_change)
    }

    fn entry(added_by: &str, at: i64) -> Option<Entry> {
        Some(Entry {
            added_by: did(added_by),
            created_at: UnixSeconds::new(at),
        })
    }

    fn history() -> GrantList {
        fold(vec![
            change(b'g', "granted", "olaren", 1),
            change(b'i', "invited", "olaren", 1),
            change(b'g', "regranted", "olaren", 1),
            change(b'g', "regranted", "teq", 5),
            change(b'i', "reinvited", "olaren", 1),
            change(b'i', "reinvited", "teq", 5),
            change(b'i', "granted_over_invite", "olaren", 1),
            change(b'g', "granted_over_invite", "teq", 5),
            change(b'g', "invited_over_grant", "olaren", 1),
            change(b'i', "invited_over_grant", "teq", 5),
            change(b'a', "unoffered", "olaren", 7),
            change(b'a', "accepted_early", "olaren", 7),
            change(b'i', "accepted_early", "olaren", 9),
            change(b'i', "invite_then_accept", "olaren", 1),
            change(b'a', "invite_then_accept", "olaren", 7),
            change(b'g', "grant_then_accept", "olaren", 1),
            change(b'a', "grant_then_accept", "olaren", 7),
            change(b'i', "accepted_twice", "olaren", 1),
            change(b'a', "accepted_twice", "olaren", 7),
            change(b'a', "accepted_twice", "olaren", 9),
            change(b'i', "removed", "olaren", 1),
            change(b'a', "removed", "olaren", 7),
            change(b'r', "removed", "olaren", 0),
            change(b'i', "reinvite_after_remove", "olaren", 1),
            change(b'a', "reinvite_after_remove", "olaren", 7),
            change(b'r', "reinvite_after_remove", "olaren", 0),
            change(b'i', "reinvite_after_remove", "teq", 11),
            change(b'g', "readd_after_remove", "olaren", 1),
            change(b'a', "readd_after_remove", "olaren", 7),
            change(b'r', "readd_after_remove", "olaren", 0),
            change(b'g', "readd_after_remove", "olaren", 11),
        ])
    }

    #[test]
    fn replay_keeps_the_first_admission_until_a_removal_clears_it() {
        let list = history();
        [
            ("nobody", None),
            ("granted", entry("olaren", 1)),
            ("invited", entry("olaren", 1)),
            ("regranted", entry("olaren", 1)),
            ("reinvited", entry("olaren", 1)),
            ("granted_over_invite", entry("olaren", 1)),
            ("invited_over_grant", entry("olaren", 1)),
            ("unoffered", None),
            ("accepted_early", entry("olaren", 9)),
            ("invite_then_accept", entry("olaren", 1)),
            ("grant_then_accept", entry("olaren", 1)),
            ("accepted_twice", entry("olaren", 1)),
            ("removed", None),
            ("reinvite_after_remove", entry("teq", 11)),
            ("readd_after_remove", entry("olaren", 11)),
        ]
        .into_iter()
        .for_each(|(subject, expected)| {
            assert_eq!(
                list.get(&did(subject)).cloned(),
                expected,
                "the first admission sets an entry's provenance, and only a removal clears it: \
                    {subject}"
            );
        });
        assert!(
            list.entries().all(|(subject, _)| list.contains(subject)),
            "every entry on the grant list is a member, and pending isn't a state an entry can end up in"
        );
        assert!(
            !fold(vec![]).contains(&did("nel")),
            "an empty change log doesn't admit anybody"
        );
    }

    #[test]
    fn a_legacy_invite_admits_and_apply_skips_its_acceptance() {
        let invited = GrantList::empty().apply_change(&change(b'i', "nel", "olaren", 1));
        assert_eq!(
            invited.get(&did("nel")).cloned(),
            entry("olaren", 1),
            "an invite replayed out of a live change log is a membership now, not an offer"
        );
        let accepted = invited
            .clone()
            .apply_change(&change(b'a', "nel", "olaren", 7));
        assert_eq!(
            (
                accepted,
                invited.would_change(&change(b'a', "nel", "olaren", 7))
            ),
            (invited.clone(), false),
            "an acceptance from the consent model mustn't change the grant list or append a \
                change"
        );
    }

    #[derive(Serialize)]
    struct EntryBeforeConsent {
        added_by: AccountDid,
        created_at: UnixSeconds,
    }

    #[derive(Serialize)]
    struct EntryUnderConsent {
        offer: &'static str,
        added_by: AccountDid,
        created_at: UnixSeconds,
        verified_at: UnixSeconds,
    }

    #[test]
    fn a_checkpoint_stays_byte_stable_and_still_reads_the_consent_era_fields() {
        let before = serde_ipld_dagcbor::to_vec(&EntryBeforeConsent {
            added_by: did("olaren"),
            created_at: UnixSeconds::new(7),
        })
        .unwrap();
        assert_eq!(
            before,
            serde_ipld_dagcbor::to_vec(&entry("olaren", 7).unwrap()).unwrap(),
            "a checkpoint written before the consent model must still match its own digest"
        );
        let under_consent = serde_ipld_dagcbor::to_vec(&EntryUnderConsent {
            offer: "invited",
            added_by: did("olaren"),
            created_at: UnixSeconds::new(7),
            verified_at: UnixSeconds::new(9),
        })
        .unwrap();
        assert_eq!(
            serde_ipld_dagcbor::from_slice::<Entry>(&under_consent).unwrap(),
            entry("olaren", 7).unwrap(),
            "a checkpoint written under the consent model has to keep decoding, or a live knot \
                loses its grant list on upgrade"
        );
        let mixed = history();
        let reread: GrantList =
            serde_ipld_dagcbor::from_slice(&serde_ipld_dagcbor::to_vec(&mixed).unwrap()).unwrap();
        assert_eq!(
            reread, mixed,
            "the checkpoint is the grant list's encoding, so it has to decode back into the same list"
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        #[test]
        fn would_change_agrees_with_replay_over_the_whole_alphabet(
            ops in prop::collection::vec((0u8..4, 0u8..3), 0..12),
            (op, who) in (0u8..4, 0u8..3),
        ) {
            let list = fold(
                ops.iter()
                    .enumerate()
                    .map(|(index, (op, who))| {
                        let at = index as i64 + 1;
                        change(ALPHABET[*op as usize], &format!("s{who}"), "olaren", at)
                    })
                    .collect(),
            );
            let next = change(ALPHABET[op as usize], &format!("s{who}"), "olaren", 99);
            prop_assert_eq!(
                list.would_change(&next),
                list.clone().apply_change(&next) != list,
                "the append-time predicate and the replay disagree on {:?}",
                next
            );
        }
    }
}
