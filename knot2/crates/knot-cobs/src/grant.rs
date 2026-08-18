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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Offer {
    #[default]
    Granted,
    Invited,
}

impl Offer {
    fn is_granted(&self) -> bool {
        matches!(self, Self::Granted)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default, skip_serializing_if = "Offer::is_granted")]
    pub offer: Offer,
    pub added_by: AccountDid,
    pub created_at: UnixSeconds,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verified_at: Option<UnixSeconds>,
}

impl Entry {
    pub fn standing(&self) -> Standing {
        Standing::of(self.offer, self.created_at, self.verified_at)
    }

    pub fn effective_since(&self) -> Option<EffectiveSince> {
        match (self.offer, self.verified_at) {
            (Offer::Granted, _) => Some(EffectiveSince(self.created_at)),
            (Offer::Invited, verified_at) => verified_at.map(EffectiveSince),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct EffectiveSince(UnixSeconds);

impl EffectiveSince {
    pub fn seconds(self) -> UnixSeconds {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roster {
    entries: BTreeMap<AccountDid, Entry>,
}

impl Roster {
    pub fn empty() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    pub fn apply_change(mut self, change: &impl GrantChange) -> Self {
        match change.effect() {
            Effect::Admit(offer, grant) => {
                self.entries
                    .entry(grant.subject.clone())
                    .or_insert_with(|| Entry {
                        offer,
                        added_by: grant.added_by.clone(),
                        created_at: grant.created_at,
                        verified_at: None,
                    });
            }
            Effect::Accept(accept) => {
                if let Some(entry) = self.entries.get_mut(&accept.subject) {
                    entry.verified_at.get_or_insert(accept.verified_at);
                }
            }
            Effect::Revoke(subject) => {
                self.entries.remove(subject);
            }
        }
        self
    }

    pub fn would_change(&self, change: &impl GrantChange) -> bool {
        match change.effect() {
            Effect::Admit(_, grant) => !self.entries.contains_key(&grant.subject),
            Effect::Accept(accept) => self
                .entries
                .get(&accept.subject)
                .is_some_and(|entry| entry.verified_at.is_none()),
            Effect::Revoke(subject) => self.entries.contains_key(subject),
        }
    }

    pub fn standing(&self, subject: &AccountDid) -> Option<Standing> {
        self.entries.get(subject).map(Entry::standing)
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Invited,
    Accepted { verified_at: UnixSeconds },
    Grandfathered { granted_at: UnixSeconds },
}

impl Standing {
    pub fn of(offer: Offer, created_at: UnixSeconds, verified_at: Option<UnixSeconds>) -> Self {
        match (verified_at, offer) {
            (Some(verified_at), _) => Self::Accepted { verified_at },
            (None, Offer::Invited) => Self::Invited,
            (None, Offer::Granted) => Self::Grandfathered {
                granted_at: created_at,
            },
        }
    }

    pub fn is_effective(self) -> bool {
        match self {
            Self::Invited => false,
            Self::Accepted { .. } | Self::Grandfathered { .. } => true,
        }
    }
}

#[derive(Debug)]
pub enum Effect<'a> {
    Admit(Offer, &'a Grant),
    Accept(&'a Accept),
    Revoke(&'a AccountDid),
}

impl Effect<'_> {
    pub fn announcement(&self) -> Option<Announcement> {
        match self {
            Self::Admit(Offer::Granted, _) | Self::Accept(_) => Some(Announcement::Effective),
            Self::Admit(Offer::Invited, _) => None,
            Self::Revoke(_) => Some(Announcement::Cleared),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Announcement {
    Effective,
    Cleared,
}

pub trait GrantChange {
    fn effect(&self) -> Effect<'_>;

    fn subject(&self) -> &AccountDid {
        match self.effect() {
            Effect::Admit(_, grant) => &grant.subject,
            Effect::Accept(accept) => &accept.subject,
            Effect::Revoke(subject) => subject,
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
    Grant(grant) => Effect::Admit(Offer::Granted, grant),
    Invite(invite) => Effect::Admit(Offer::Invited, &invite.0),
    Accept(accept) => Effect::Accept(accept),
    Removal(removal) => Effect::Revoke(&removal.subject),
}

macro_rules! roster_cob {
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
            $($variant($crate::grant::$payload)),+
        }

        impl $crate::grant::GrantChange for $change {
            fn effect(&self) -> $crate::grant::Effect<'_> {
                match self {
                    $($change::$variant(op) => $crate::grant::GrantChange::effect(op)),+
                }
            }
        }

        impl ::knot_cob::ChangePayload for $change {
            const TYPE: &'static str = $type_name;
        }

        pub type $state = $crate::grant::Roster;

        pub struct $cob;

        impl ::knot_cob::Evaluate for $cob {
            type State = $state;
            type Change = $change;

            const HISTORY: ::knot_cob::HistoryModel = ::knot_cob::HistoryModel::Linear;

            fn initial() -> Self::State {
                $crate::grant::Roster::empty()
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
        fn the_change_declares_its_lexicon_type_and_folds_through_the_cob() {
            use ::knot_cob::{ChangePayload, Evaluate};

            let did = |value: &str| ::knot_types::AccountDid::new(value).unwrap();
            let change = $change::Add($crate::grant::Grant {
                subject: did("did:plc:nel"),
                added_by: did("did:plc:olaren"),
                created_at: ::knot_types::UnixSeconds::new(9),
            });
            let actor = ::knot_types::ActorId::from_secp256k1(&[0x02; 33]);
            assert_eq!($change::TYPE, $type_name);
            assert_eq!(
                $change::decode(&change.encode().unwrap()).unwrap(),
                change,
                "a change must decode from dag-cbor as itself, or replay folds a different roster"
            );
            assert_eq!(
                $cob::apply($cob::initial(), change, &actor).len(),
                1,
                "the cob's fold has to write the change's subject into the roster"
            );
        }
    };
}

pub(crate) use roster_cob;

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::Offer::{Granted, Invited};
    use super::*;
    use crate::MembersChange;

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

    fn fold(changes: Vec<MembersChange>) -> Roster {
        changes.iter().fold(Roster::empty(), Roster::apply_change)
    }

    fn entry(offer: Offer, added_by: &str, at: i64, verified: Option<i64>) -> Option<Entry> {
        Some(Entry {
            offer,
            added_by: did(added_by),
            created_at: UnixSeconds::new(at),
            verified_at: verified.map(UnixSeconds::new),
        })
    }

    fn grandfathered(at: i64) -> Standing {
        Standing::Grandfathered {
            granted_at: UnixSeconds::new(at),
        }
    }

    fn accepted(at: i64) -> Standing {
        Standing::Accepted {
            verified_at: UnixSeconds::new(at),
        }
    }

    fn history() -> Roster {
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
    fn a_fold_keeps_the_first_offer_and_the_first_acceptance_until_a_removal_clears_them() {
        let roster = history();
        [
            ("nobody", None),
            ("granted", entry(Granted, "olaren", 1, None)),
            ("invited", entry(Invited, "olaren", 1, None)),
            ("regranted", entry(Granted, "olaren", 1, None)),
            ("reinvited", entry(Invited, "olaren", 1, None)),
            ("granted_over_invite", entry(Invited, "olaren", 1, None)),
            ("invited_over_grant", entry(Granted, "olaren", 1, None)),
            ("unoffered", None),
            ("accepted_early", entry(Invited, "olaren", 9, None)),
            ("invite_then_accept", entry(Invited, "olaren", 1, Some(7))),
            ("grant_then_accept", entry(Granted, "olaren", 1, Some(7))),
            ("accepted_twice", entry(Invited, "olaren", 1, Some(7))),
            ("removed", None),
            ("reinvite_after_remove", entry(Invited, "teq", 11, None)),
            ("readd_after_remove", entry(Granted, "olaren", 11, None)),
        ]
        .into_iter()
        .for_each(|(subject, expected)| {
            assert_eq!(
                roster.get(&did(subject)).cloned(),
                expected,
                "the first offer sets an entry's provenance, and only a removal clears it: \
                 {subject}"
            );
        });
    }

    #[test]
    fn a_standing_is_effective_exactly_when_it_has_a_since_key_to_page_on() {
        let roster = history();
        [
            ("granted", grandfathered(1), Some(1)),
            ("invited", Standing::Invited, None),
            ("grant_then_accept", accepted(7), Some(1)),
            ("invite_then_accept", accepted(7), Some(7)),
        ]
        .into_iter()
        .for_each(|(subject, standing, since)| {
            let entry = roster.get(&did(subject)).unwrap();
            assert_eq!(
                (entry.standing(), entry.effective_since().map(EffectiveSince::seconds)),
                (standing, since.map(UnixSeconds::new)),
                "effective_since comes from the offer, so accepting mustn't shift {subject} in \
                 a page a reader is already walking"
            );
        });
        roster.entries().for_each(|(subject, entry)| {
            assert_eq!(
                entry.effective_since().is_some(),
                entry.standing().is_effective(),
                "a listing that pages on the since-key must serve exactly the rows the acl \
                 grants on, so the two readings of {subject} have to agree"
            );
        });
        assert_eq!(
            fold(vec![]).standing(&did("nel")),
            None,
            "a standing for nel out of an empty change log"
        );
    }

    #[derive(Serialize)]
    struct EntryBeforeConsent {
        added_by: AccountDid,
        created_at: UnixSeconds,
    }

    #[test]
    fn a_checkpoint_keeps_the_old_entries_byte_stable_and_reads_them_as_grandfathered() {
        let before = serde_ipld_dagcbor::to_vec(&EntryBeforeConsent {
            added_by: did("olaren"),
            created_at: UnixSeconds::new(7),
        })
        .unwrap();
        assert_eq!(
            before,
            serde_ipld_dagcbor::to_vec(&entry(Granted, "olaren", 7, None).unwrap()).unwrap(),
            "a checkpoint written before the consent model must still match its own digest"
        );
        let decoded: Entry = serde_ipld_dagcbor::from_slice(&before).unwrap();
        assert_eq!(
            decoded.standing(),
            grandfathered(7),
            "an entry from before invites existed must decode as grandfathered, not an acceptance"
        );
        let mixed = history();
        let reread: Roster =
            serde_ipld_dagcbor::from_slice(&serde_ipld_dagcbor::to_vec(&mixed).unwrap()).unwrap();
        assert_eq!(
            reread, mixed,
            "a checkpoint is the roster's own encoding, so an outstanding invite has to come \
             back out of one or the knot reads it as the grant it never was"
        );
    }

    #[test]
    fn an_invite_emits_no_announcement_and_the_other_three_set_a_direction() {
        [
            (b'g', Some(Announcement::Effective)),
            (b'a', Some(Announcement::Effective)),
            (b'r', Some(Announcement::Cleared)),
            (b'i', None),
        ]
        .into_iter()
        .for_each(|(op, announcement)| {
            let signed = change(op, "nel", "olaren", 1);
            assert_eq!(
                GrantChange::effect(&signed).announcement(),
                announcement,
                "spindle opens a repository off an announcement, so {signed:?} would let in an \
                 account that never signed"
            );
        });
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        #[test]
        fn would_change_agrees_with_the_fold_over_the_whole_alphabet(
            ops in prop::collection::vec((0u8..4, 0u8..3), 0..12),
            (op, who) in (0u8..4, 0u8..3),
        ) {
            let roster = fold(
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
                roster.would_change(&next),
                roster.clone().apply_change(&next) != roster,
                "the append-time predicate and the fold disagree on {:?}",
                next
            );
        }
    }
}
