use super::grant::{Accept, Effect, Grant, GrantChange, GrantList, Invite, Removal};
use knot_cob::{
    ChangePayload, Checkpoint, Evaluate, HistoryModel, KnotAuthored, SnapshotStride, StateSize,
};
use knot_types::ActorId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
pub enum CollaboratorsChange {
    Add(Grant),
    Invite(Invite),
    Accept(Accept),
    Remove(Removal),
}

impl GrantChange for CollaboratorsChange {
    fn effect(&self) -> Effect<'_> {
        match self {
            Self::Add(op) => op.effect(),
            Self::Invite(op) => op.effect(),
            Self::Accept(op) => op.effect(),
            Self::Remove(op) => op.effect(),
        }
    }
}

impl ChangePayload for CollaboratorsChange {
    const TYPE: &'static str = knot_record::grant::COLLABORATOR_COLLECTION;
}

impl KnotAuthored for CollaboratorsChange {}

pub struct CollaboratorsCob;

impl Evaluate for CollaboratorsCob {
    type State = GrantList;
    type Change = CollaboratorsChange;

    const HISTORY: HistoryModel = HistoryModel::Linear;

    fn initial() -> GrantList {
        GrantList::empty()
    }

    fn apply(state: GrantList, change: CollaboratorsChange, _author: &ActorId) -> GrantList {
        state.apply_change(&change)
    }
}

impl Checkpoint for CollaboratorsCob {
    const SNAPSHOT_STRIDE: SnapshotStride = SnapshotStride::new(256);

    fn checkpoint_size(state: &GrantList) -> StateSize {
        StateSize::new(state.len())
    }
}
