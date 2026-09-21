use std::collections::BTreeMap;

use knot_record::label::{LABEL_DEF_COLLECTION, LABEL_OP_COLLECTION};
use serde::{Deserialize, Serialize};

pub use knot_record::label::{DefRef, LabelVerb, OperandValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelDef;

crate::social_cob! {
    body = LabelDef,
    change = LabelDefChange,
    cob = LabelDefCob,
    collection = LABEL_DEF_COLLECTION,
    opening = crate::Opening::Ownership,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelOp {
    pub operands: Vec<OpOperand>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpOperand {
    pub key: DefRef,
    pub value: OperandValue,
    pub verb: LabelVerb,
    pub multiple: bool,
}

impl LabelOp {
    pub fn applications(
        record: &knot_record::label::LabelOpRecord,
        defs: &BTreeMap<DefRef, knot_record::label::Def>,
    ) -> Result<Self, knot_record::label::LabelError> {
        record.vetted_against(defs)?;
        let applied = |operand: &knot_record::label::LabelOperand, verb: LabelVerb| OpOperand {
            key: operand.key().clone(),
            value: operand.value().clone(),
            verb,
            multiple: defs
                .get(operand.key())
                .is_some_and(|def| def.multiple()),
        };
        Ok(Self {
            operands: record
                .adds()
                .iter()
                .map(|operand| applied(operand, LabelVerb::Add))
                .chain(
                    record
                        .deletes()
                        .iter()
                        .map(|operand| applied(operand, LabelVerb::Delete)),
                )
                .collect(),
        })
    }
}

crate::social_cob! {
    body = LabelOp,
    change = LabelOpChange,
    cob = LabelOpCob,
    collection = LABEL_OP_COLLECTION,
    opening = crate::Opening::Triage,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SocialChange;
    use crate::social::seeded;
    use knot_cob::ChangePayload;
    use knot_record::label::label_def_collection;
    use knot_types::{
        AccountDid, AtUri, LabelKey, RecordAddress, RecordCid, UnixSeconds, dag_cbor_cid,
    };

    fn def_address(key: &str) -> RecordAddress {
        RecordAddress::new(
            label_def_collection(),
            knot_types::RecordRkey::composed(LabelKey::new(key).unwrap()),
        )
    }

    fn open(key: &str) -> SocialChange<LabelDef> {
        SocialChange::Open {
            creation: seeded(def_address(key), None),
            body: LabelDef,
        }
    }

    fn operand(key: &str, value: &str) -> knot_record::label::LabelOperand {
        knot_record::label::LabelOperand::new(
            DefRef::parse(
                &AtUri::new_owned(format!(
                    "at://did:plc:system/sh.tangled.label.definition/{key}"
                ))
                .unwrap(),
            )
            .unwrap(),
            knot_record::label::OperandValue::new(value).unwrap(),
        )
    }

    fn defined(key: &str, multiple: bool) -> (DefRef, knot_record::label::Def) {
        (
            DefRef::parse(
                &AtUri::new_owned(format!(
                    "at://did:plc:system/sh.tangled.label.definition/{key}"
                ))
                .unwrap(),
            )
            .unwrap(),
            knot_record::label::Def::new(
                knot_record::label::LabelName::new(key).unwrap(),
                knot_record::label::LabelValue::Text(knot_record::label::TextConstraint::free(
                    knot_record::label::LabelFormat::Any,
                )),
                vec![knot_record::issue::issue_collection()],
                None,
                multiple,
            )
            .unwrap(),
        )
    }

    fn op_record(
        repo: &str,
        subject: &str,
        adds: Vec<knot_record::label::LabelOperand>,
        deletes: Vec<knot_record::label::LabelOperand>,
    ) -> knot_record::label::LabelOpRecord {
        knot_record::label::LabelOpRecord::new(
            knot_types::RepoDid::new(repo).unwrap(),
            RecordAddress::parse_at_uri(&AtUri::new_owned(subject).unwrap())
                .unwrap()
                .1,
            adds,
            deletes,
            UnixSeconds::new(2),
            AccountDid::new("did:plc:nel").unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn def_opens_on_the_slug_the_owner_composed() {
        let change = open("wont-fix.2");
        assert_eq!(
            change.address().as_ref(),
            Some(&def_address("wont-fix.2")),
            "Def's address is the collection and the slug"
        );
        assert_eq!(
            LabelDefChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "A def change round trips"
        );
    }

    #[test]
    fn op_lists_the_operands_in_application_order() {
        let record = op_record(
            "did:plc:system",
            "at://did:plc:system/sh.tangled.repo.issue/3lubrptx57d33",
            vec![
                operand("wontfix", "null"),
                operand("assignee", "did:plc:nel"),
            ],
            vec![operand("wontfix", "null")],
        );
        let defs: BTreeMap<_, _> =
            [defined("wontfix", false), defined("assignee", true)].into();
        let change = SocialChange::Open {
            creation: seeded(
                RecordAddress::new(
                    knot_record::label::label_op_collection(),
                    knot_types::RecordRkey::new("3lubrptx57d22").unwrap(),
                ),
                Some(RecordAddress::new(
                    knot_record::issue::issue_collection(),
                    knot_types::RecordRkey::new("3lubrptx57d33").unwrap(),
                )),
            ),
            body: LabelOp::applications(&record, &defs).unwrap(),
        };
        let SocialChange::Open { body: op, .. } = &change else {
            panic!("The change opens a label op");
        };
        assert_eq!(
            op.operands,
            vec![
                OpOperand {
                    key: operand("wontfix", "x").key().clone(),
                    value: knot_record::label::OperandValue::new("null").unwrap(),
                    verb: LabelVerb::Add,
                    multiple: false,
                },
                OpOperand {
                    key: operand("assignee", "x").key().clone(),
                    value: knot_record::label::OperandValue::new("did:plc:nel").unwrap(),
                    verb: LabelVerb::Add,
                    multiple: true,
                },
                OpOperand {
                    key: operand("wontfix", "x").key().clone(),
                    value: knot_record::label::OperandValue::new("null").unwrap(),
                    verb: LabelVerb::Delete,
                    multiple: false,
                },
            ],
            "Adds stand before deletes, and each operand's multiple comes from the cited def"
        );
        assert_eq!(
            LabelOpChange::decode(&change.encode().unwrap()).unwrap(),
            change,
            "An op change round trips with every operand"
        );
    }

    #[test]
    fn erased_op_round_trips_like_every_social_change() {
        let erased = SocialChange::Erase {
            erasure: crate::Erasure {
                author: AccountDid::new("did:plc:nel").unwrap(),
                from: RecordCid::new(dag_cbor_cid(b"kelp")).unwrap(),
                erased_at: knot_types::UnixSeconds::new(2),
            },
        };
        assert_eq!(
            LabelOpChange::decode(&erased.encode().unwrap()).unwrap(),
            erased
        );
    }
}
