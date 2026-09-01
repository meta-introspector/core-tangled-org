use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use serde::Deserialize;

use crate::stream::{Cursor, FeedHandler, Outcome};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RosterUpdate {
    KnotMember,
    RepoCollaborator,
}

impl RosterUpdate {
    const KINDS: [Self; 2] = [Self::KnotMember, Self::RepoCollaborator];

    const fn nsid(self) -> &'static str {
        match self {
            Self::KnotMember => "sh.tangled.knot.memberUpdate",
            Self::RepoCollaborator => "sh.tangled.repo.collaboratorUpdate",
        }
    }

    fn of(nsid: &Nsid<DefaultStr>) -> Option<Self> {
        Self::KINDS
            .into_iter()
            .find(|kind| kind.nsid() == nsid.as_str())
    }
}

#[derive(Deserialize)]
struct FrameWire {
    nsid: Nsid<DefaultStr>,
    event: EventWire,
    created: i64,
}

#[derive(Deserialize)]
struct EventWire {
    repo: Option<Did<DefaultStr>>,
}

pub(crate) fn dispatch(text: &str, handler: &dyn FeedHandler, cursor: &mut Cursor) -> Outcome {
    let Ok(frame) = serde_json::from_str::<FrameWire>(text) else {
        return Outcome::Idle;
    };
    if frame.created <= 0 {
        return Outcome::Idle;
    }
    cursor.advance(frame.created);
    match (RosterUpdate::of(&frame.nsid), frame.event.repo) {
        (Some(RosterUpdate::KnotMember), _) => handler.roster_changed(),
        (Some(RosterUpdate::RepoCollaborator), Some(repo)) => handler.repo_roster_changed(&repo),
        _ => {}
    }
    Outcome::Progressed
}

#[cfg(test)]
mod tests {
    use parking_lot::Mutex;

    use super::*;
    use crate::firehose::InviteOp;
    use crate::stream::Feed;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<String>>);

    impl FeedHandler for Recorder {
        fn roster_changed(&self) {
            self.0.lock().push("roster".to_owned());
        }

        fn repo_roster_changed(&self, repo: &Did<DefaultStr>) {
            self.0.lock().push(repo.as_ref().to_owned());
        }

        fn invite_op(&self, op: InviteOp) {
            self.0.lock().push(op.invitee.as_ref().to_owned());
        }
    }

    const MEMBER: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.knot.memberUpdate",
        "event":{"op":"add","subject":"did:plc:limpet"},"created":6521339806120}"#;
    const MEMBER_OLD: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.knot.memberUpdate",
        "event":{"op":"add","subject":"did:plc:limpet"},"created":7}"#;
    const MEMBER_UNDATED: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.knot.memberUpdate",
        "event":{"op":"add","subject":"did:plc:limpet"},"created":0}"#;
    const COLLABORATOR: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.repo.collaboratorUpdate",
        "event":{"op":"remove","subject":"did:plc:limpet","repo":"did:plc:scallop"},"created":7}"#;
    const REF: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.git.refUpdate",
        "event":{"ref":"refs/heads/main"},"created":9}"#;
    const GARBLED: &str = r#"{"nsid":"sh.tangled.knot.memberUpdate"}"#;
    const NOT_AN_NSID: &str = r#"{"rkey":"3mug","nsid":"not an nsid at all",
        "event":{"op":"add","subject":"did:plc:limpet"},"created":7}"#;

    #[test]
    fn each_legacy_frame_moves_cursor_and_calls_handler() {
        let cases: [(&str, &str, i64, bool, i64, &[&str]); 7] = [
            ("member update", MEMBER, 0, true, 6521339806120, &["roster"]),
            (
                "collaborator update",
                COLLABORATOR,
                0,
                true,
                7,
                &["did:plc:scallop"],
            ),
            ("unrelated ref update", REF, 4, true, 9, &[]),
            (
                "older member update",
                MEMBER_OLD,
                100,
                true,
                100,
                &["roster"],
            ),
            ("garbled frame", GARBLED, 3, false, 3, &[]),
            ("undated frame", MEMBER_UNDATED, 5, false, 5, &[]),
            ("frame with a junk nsid", NOT_AN_NSID, 3, false, 3, &[]),
        ];

        cases
            .into_iter()
            .for_each(|(case, frame, start, news, wanted, calls)| {
                let handler = Recorder::default();
                let mut cursor = Cursor::at(Feed::Legacy, start);

                let outcome = dispatch(frame, &handler, &mut cursor);

                assert_eq!(
                    matches!(outcome, Outcome::Progressed),
                    news,
                    "whether {case} progressed"
                );
                assert_eq!(cursor.seq(), wanted, "cursor after {case}");
                assert_eq!(cursor.feed(), Feed::Legacy, "feed after {case}");
                assert_eq!(*handler.0.lock(), calls, "handler calls from {case}");
            });
    }
}
