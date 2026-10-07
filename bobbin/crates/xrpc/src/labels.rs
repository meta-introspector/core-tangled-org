use std::sync::Arc;

use bobbin_edge_index::{LabelEntry, LabelIndex, LabelTarget, LabelVal, ModerationLabel};
use bobbin_runtime::Clock;
use bobbin_types::com_atproto::label::Label;
use bobbin_types::ids::SubjectRef;
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::uri::UriValue;

use crate::datetime_of;

const LABEL_VERSION: i64 = 1;

#[derive(Clone)]
pub struct Moderation {
    index: Arc<LabelIndex>,
    labeler: Did<DefaultStr>,
    clock: Arc<dyn Clock>,
}

impl Moderation {
    pub fn new(index: Arc<LabelIndex>, labeler: Did<DefaultStr>, clock: Arc<dyn Clock>) -> Self {
        Self {
            index,
            labeler,
            clock,
        }
    }

    pub(crate) fn labels(&self, subject: &SubjectRef) -> Vec<Label<DefaultStr>> {
        let (target, subject) = match subject {
            SubjectRef::Did(did) => (LabelTarget::Account(did), UriValue::Did(did.clone())),
            SubjectRef::Uri(uri) => (LabelTarget::Record(uri), UriValue::At(uri.clone())),
            SubjectRef::Global => return Vec::new(),
        };
        self.index
            .labels(target, self.clock.now_unix_micros())
            .into_iter()
            .filter(|entry| client_facing(entry.val))
            .filter_map(|entry| self.view(&subject, entry))
            .collect()
    }

    fn view(&self, subject: &UriValue<DefaultStr>, entry: LabelEntry) -> Option<Label<DefaultStr>> {
        let cts = datetime_of(entry.cts)?;
        Some(Label {
            src: self.labeler.clone(),
            uri: subject.clone(),
            cid: entry.cid.map(|cid| cid.to_string().into()),
            val: self.index.val_str(entry.val).into(),
            cts,
            exp: entry.exp.and_then(datetime_of),
            neg: None,
            sig: None,
            ver: Some(LABEL_VERSION),
            extra_data: None,
        })
    }
}

fn client_facing(val: LabelVal) -> bool {
    matches!(
        val,
        LabelVal::Moderation(ModerationLabel::Hide | ModerationLabel::Warn)
    )
}
