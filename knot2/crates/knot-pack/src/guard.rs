use std::sync::Arc;

use knot_git::{RefClass, Repo};
use knot_messages::{Catalog, ErrorKey};

use crate::{ReceiveCommand, ReceiveGuard, RefDecision};

pub struct PushGuard {
    pub messages: Arc<Catalog>,
}

impl ReceiveGuard for PushGuard {
    fn authorize(&self, _staged: &Repo, commands: &[ReceiveCommand]) -> Vec<RefDecision> {
        commands
            .iter()
            .map(|command| self.decide(command))
            .collect()
    }
}

impl PushGuard {
    fn decide(&self, command: &ReceiveCommand) -> RefDecision {
        let Some(name) = command.name() else {
            return RefDecision::Reject(
                self.messages
                    .reject
                    .cob_verification
                    .line(|ErrorKey::Error| crate::receive::invalid_refname(command.refname())),
            );
        };
        match RefClass::of(name) {
            RefClass::Public => RefDecision::Allow,
            RefClass::Cob if command.is_delete() => {
                RefDecision::Reject(self.messages.reject.cob_delete.text())
            }
            RefClass::Cob => RefDecision::Reject(self.messages.reject.cob_retired.text()),
            RefClass::Checkpoint => {
                RefDecision::Reject(self.messages.reject.checkpoint_reserved.text())
            }
            RefClass::Hidden => RefDecision::Reject(self.messages.reject.hidden_reserved.text()),
            RefClass::Atproto => RefDecision::Reject(self.messages.reject.atproto_reserved.text()),
            RefClass::Tngl => RefDecision::Reject(self.messages.reject.tngl_reserved.text()),
        }
    }
}
