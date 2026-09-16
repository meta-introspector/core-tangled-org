use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use serde::Deserialize;

use crate::stream::{Cursor, FeedHandler, Outcome};

const COLLABORATOR_UPDATE_NSID: &str = "sh.tangled.repo.collaboratorUpdate";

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
    if frame.nsid.as_str() == COLLABORATOR_UPDATE_NSID
        && let Some(repo) = frame.event.repo
    {
        handler.repo_roster_changed(&repo);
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

    const COLLABORATOR: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.repo.collaboratorUpdate",
        "event":{"op":"remove","subject":"did:plc:limpet","repo":"did:plc:scallop"},"created":6521339806120}"#;
    const COLLABORATOR_OLD: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.repo.collaboratorUpdate",
        "event":{"op":"remove","subject":"did:plc:limpet","repo":"did:plc:scallop"},"created":7}"#;
    const COLLABORATOR_UNDATED: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.repo.collaboratorUpdate",
        "event":{"op":"remove","subject":"did:plc:limpet","repo":"did:plc:scallop"},"created":0}"#;
    const COLLABORATOR_NO_REPO: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.repo.collaboratorUpdate",
        "event":{"op":"remove","subject":"did:plc:limpet"},"created":7}"#;
    const REF: &str = r#"{"rkey":"3mug","nsid":"sh.tangled.git.refUpdate",
        "event":{"ref":"refs/heads/main"},"created":9}"#;
    const GARBLED: &str = r#"{"nsid":"sh.tangled.repo.collaboratorUpdate"}"#;
    const NOT_AN_NSID: &str = r#"{"rkey":"3mug","nsid":"not an nsid at all",
        "event":{"op":"add","subject":"did:plc:limpet"},"created":7}"#;

    #[test]
    fn each_legacy_frame_moves_cursor_and_calls_handler() {
        let cases: [(&str, &str, i64, bool, i64, &[&str]); 7] = [
            (
                "collaborator update",
                COLLABORATOR,
                0,
                true,
                6521339806120,
                &["did:plc:scallop"],
            ),
            ("unrelated ref update", REF, 4, true, 9, &[]),
            (
                "older collaborator update",
                COLLABORATOR_OLD,
                100,
                true,
                100,
                &["did:plc:scallop"],
            ),
            (
                "collaborator update naming no repo",
                COLLABORATOR_NO_REPO,
                0,
                true,
                7,
                &[],
            ),
            ("garbled frame", GARBLED, 3, false, 3, &[]),
            ("undated frame", COLLABORATOR_UNDATED, 5, false, 5, &[]),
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
