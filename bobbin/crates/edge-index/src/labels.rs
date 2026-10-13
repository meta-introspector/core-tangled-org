use std::str::FromStr;
use std::sync::Arc;

use bobbin_runtime::{RuntimeHasher, UnixMicros};
use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use jacquard_common::types::string::AtUri;
use jacquard_common::types::uri::UriValue;
use lasso::{Spur, ThreadedRodeo};
use scc::HashMap as SccMap;
use smallvec::SmallVec;

use crate::{AuthorId, EdgeStore, ParsedCid, SourceId};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ModerationLabel {
    Takedown,
    Suspend,
    Hide,
    Warn,
}

impl ModerationLabel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Takedown => "!takedown",
            Self::Suspend => "!suspend",
            Self::Hide => "!hide",
            Self::Warn => "!warn",
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("`{0}` isn't a moderation label")]
pub struct UnknownLabel(String);

impl FromStr for ModerationLabel {
    type Err = UnknownLabel;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "!takedown" => Ok(Self::Takedown),
            "!suspend" => Ok(Self::Suspend),
            "!hide" => Ok(Self::Hide),
            "!warn" => Ok(Self::Warn),
            other => Err(UnknownLabel(other.to_owned())),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum LabelTarget<'a> {
    Account(&'a Did<DefaultStr>),
    Record(&'a AtUri<DefaultStr>),
}

#[derive(Debug, thiserror::Error)]
#[error("label subject `{0}` is neither an at-uri nor a did")]
pub struct UnsupportedTarget(String);

impl<'a> TryFrom<&'a UriValue<DefaultStr>> for LabelTarget<'a> {
    type Error = UnsupportedTarget;

    fn try_from(uri: &'a UriValue<DefaultStr>) -> Result<Self, Self::Error> {
        match uri {
            UriValue::At(uri) => Ok(Self::Record(uri)),
            UriValue::Did(did) => Ok(Self::Account(did)),
            other => Err(UnsupportedTarget(other.as_str().to_owned())),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct IncomingLabel<'a> {
    pub target: LabelTarget<'a>,
    pub cid: Option<ParsedCid>,
    pub val: &'a str,
    pub neg: bool,
    pub cts: UnixMicros,
    pub exp: Option<UnixMicros>,
    pub seq: u64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum LabelSubject {
    Account(AuthorId),
    Record(SourceId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LabelVal {
    Moderation(ModerationLabel),
    Other(Spur),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LabelEntry {
    pub val: LabelVal,
    pub cid: Option<ParsedCid>,
    pub cts: UnixMicros,
    pub exp: Option<UnixMicros>,
    pub seq: u64,
}

impl LabelEntry {
    pub fn is_active(&self, now: UnixMicros) -> bool {
        self.exp.is_none_or(|exp| exp.raw() > now.raw())
    }

    fn same_label(&self, val: LabelVal, cid: Option<ParsedCid>) -> bool {
        self.val == val && self.cid == cid
    }
}

pub struct LabelIndex {
    edges: Arc<EdgeStore>,
    values: ThreadedRodeo<Spur, RuntimeHasher>,
    by_subject: SccMap<LabelSubject, SmallVec<[LabelEntry; 1]>, RuntimeHasher>,
}

impl LabelIndex {
    pub fn new(edges: Arc<EdgeStore>, hasher: RuntimeHasher) -> Self {
        Self {
            edges,
            values: ThreadedRodeo::with_hasher(hasher.clone()),
            by_subject: SccMap::with_hasher(hasher),
        }
    }

    pub fn apply(&self, label: IncomingLabel<'_>) {
        if label.neg {
            self.negate(label);
            return;
        }
        let subject = match label.target {
            LabelTarget::Account(did) => LabelSubject::Account(self.edges.intern_did(did.as_str())),
            LabelTarget::Record(uri) => LabelSubject::Record(self.edges.intern_source(uri)),
        };
        let entry = LabelEntry {
            val: self.intern_val(label.val),
            cid: label.cid,
            cts: label.cts,
            exp: label.exp,
            seq: label.seq,
        };
        let mut slot = self.by_subject.entry_sync(subject).or_default();
        let entries = slot.get_mut();
        match entries
            .iter_mut()
            .find(|e| e.same_label(entry.val, entry.cid))
        {
            Some(existing) => *existing = entry,
            None => entries.push(entry),
        }
    }

    fn negate(&self, label: IncomingLabel<'_>) {
        let Some(subject) = self.lookup_subject(label.target) else {
            return;
        };
        let Some(val) = self.lookup_val(label.val) else {
            return;
        };
        self.by_subject.update_sync(&subject, |_, entries| {
            entries.retain(|e| !e.same_label(val, label.cid));
        });
        self.by_subject
            .remove_if_sync(&subject, |entries| entries.is_empty());
    }

    pub fn reset(&self) {
        self.by_subject.clear_sync();
    }

    pub fn labels(&self, target: LabelTarget<'_>, now: UnixMicros) -> SmallVec<[LabelEntry; 1]> {
        self.lookup_subject(target)
            .map(|subject| self.active(subject, now))
            .unwrap_or_default()
    }

    pub fn account_labels(
        &self,
        did: &Did<DefaultStr>,
        now: UnixMicros,
    ) -> SmallVec<[LabelEntry; 1]> {
        self.edges
            .lookup_did(did.as_str())
            .map(|author| self.active(LabelSubject::Account(author), now))
            .unwrap_or_default()
    }

    pub fn record_labels(
        &self,
        uri: &AtUri<DefaultStr>,
        now: UnixMicros,
    ) -> SmallVec<[LabelEntry; 1]> {
        self.edges
            .lookup_source(uri)
            .map(|source| self.active(LabelSubject::Record(source), now))
            .unwrap_or_default()
    }

    pub fn val_str(&self, val: LabelVal) -> &str {
        match val {
            LabelVal::Moderation(label) => label.as_str(),
            LabelVal::Other(spur) => self.values.resolve(&spur),
        }
    }

    pub fn len(&self) -> usize {
        self.by_subject.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn active(&self, subject: LabelSubject, now: UnixMicros) -> SmallVec<[LabelEntry; 1]> {
        self.by_subject
            .read_sync(&subject, |_, entries| {
                entries
                    .iter()
                    .filter(|e| e.is_active(now))
                    .copied()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn lookup_subject(&self, target: LabelTarget<'_>) -> Option<LabelSubject> {
        match target {
            LabelTarget::Account(did) => self
                .edges
                .lookup_did(did.as_str())
                .map(LabelSubject::Account),
            LabelTarget::Record(uri) => self.edges.lookup_source(uri).map(LabelSubject::Record),
        }
    }

    fn intern_val(&self, val: &str) -> LabelVal {
        val.parse()
            .map(LabelVal::Moderation)
            .unwrap_or_else(|_| LabelVal::Other(self.values.get_or_intern(val)))
    }

    fn lookup_val(&self, val: &str) -> Option<LabelVal> {
        val.parse()
            .map(LabelVal::Moderation)
            .ok()
            .or_else(|| self.values.get(val).map(LabelVal::Other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOB_DID: &str = "did:plc:xbserj4jfuhzkbl3mszkvvrb";
    const REPO: &str = "at://did:plc:xbserj4jfuhzkbl3mszkvvrb/sh.tangled.repo/core-fork";
    const CID_A: &str = "bafyreidig2uqdayjcxqzmygs5wd2zmw4a4zgkhxoz3nsgqcbdahi5sww5m";
    const CID_B: &str = "bafyreihbflq2u4wx5rfguqrifzcae3yzf6mv3xu5i4rysyped5xg3zu3fm";

    fn index() -> LabelIndex {
        let hasher = RuntimeHasher::default();
        LabelIndex::new(Arc::new(EdgeStore::new(hasher.clone())), hasher)
    }

    fn uri(s: &str) -> AtUri<DefaultStr> {
        AtUri::new_owned(s).unwrap()
    }

    fn bob() -> Did<DefaultStr> {
        Did::new_owned(BOB_DID).unwrap()
    }

    fn label<'a>(target: LabelTarget<'a>, val: &'static str) -> IncomingLabel<'a> {
        IncomingLabel {
            target,
            cid: None,
            val,
            neg: false,
            cts: UnixMicros::new(1),
            exp: None,
            seq: 1,
        }
    }

    fn vals(index: &LabelIndex, entries: &[LabelEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| index.val_str(e.val).to_owned())
            .collect()
    }

    #[test]
    fn account_labels_accumulate_and_negate() {
        let index = index();
        let bob = bob();
        let now = UnixMicros::new(10);
        index.apply(label(LabelTarget::Account(&bob), "!warn"));
        index.apply(label(LabelTarget::Account(&bob), "spam"));
        assert_eq!(
            vals(&index, &index.account_labels(&bob, now)),
            ["!warn", "spam"]
        );

        index.apply(IncomingLabel {
            neg: true,
            ..label(LabelTarget::Account(&bob), "!warn")
        });
        assert_eq!(vals(&index, &index.account_labels(&bob, now)), ["spam"]);

        index.apply(IncomingLabel {
            neg: true,
            ..label(LabelTarget::Account(&bob), "spam")
        });
        assert!(index.account_labels(&bob, now).is_empty());
        assert!(index.is_empty());
    }

    #[test]
    fn reapplying_a_label_replaces_it() {
        let index = index();
        let bob = bob();
        index.apply(label(LabelTarget::Account(&bob), "!takedown"));
        index.apply(IncomingLabel {
            seq: 7,
            ..label(LabelTarget::Account(&bob), "!takedown")
        });
        let entries = index.account_labels(&bob, UnixMicros::new(10));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].seq, 7);
        assert_eq!(
            entries[0].val,
            LabelVal::Moderation(ModerationLabel::Takedown)
        );
    }

    #[test]
    fn record_labels_are_distinct_per_cid() {
        let index = index();
        let repo = uri(REPO);
        let now = UnixMicros::new(10);
        let a: ParsedCid = CID_A.parse().unwrap();
        let b: ParsedCid = CID_B.parse().unwrap();
        index.apply(IncomingLabel {
            cid: Some(a),
            ..label(LabelTarget::Record(&repo), "!takedown")
        });
        index.apply(IncomingLabel {
            cid: Some(b),
            ..label(LabelTarget::Record(&repo), "!takedown")
        });
        assert_eq!(index.record_labels(&repo, now).len(), 2);

        index.apply(IncomingLabel {
            cid: Some(a),
            neg: true,
            ..label(LabelTarget::Record(&repo), "!takedown")
        });
        let left = index.record_labels(&repo, now);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].cid, Some(b));
    }

    #[test]
    fn record_labels_share_the_edge_index_source_id() {
        let hasher = RuntimeHasher::default();
        let edges = Arc::new(EdgeStore::new(hasher.clone()));
        let index = LabelIndex::new(edges.clone(), hasher);
        let repo = uri(REPO);
        index.apply(label(LabelTarget::Record(&repo), "!takedown"));
        assert_eq!(edges.lookup_source(&repo), Some(edges.intern_source(&repo)));
    }

    #[test]
    fn expired_labels_are_inactive() {
        let index = index();
        let bob = bob();
        index.apply(IncomingLabel {
            exp: Some(UnixMicros::new(100)),
            ..label(LabelTarget::Account(&bob), "!suspend")
        });
        assert_eq!(index.account_labels(&bob, UnixMicros::new(99)).len(), 1);
        assert!(index.account_labels(&bob, UnixMicros::new(100)).is_empty());
    }

    #[test]
    fn negating_the_unknown_interns_nothing() {
        let index = index();
        let repo = uri(REPO);
        index.apply(IncomingLabel {
            neg: true,
            ..label(LabelTarget::Record(&repo), "brand-new")
        });
        assert!(index.edges.lookup_source(&repo).is_none());
        assert!(index.values.get("brand-new").is_none());
        assert!(index.is_empty());
    }

    #[test]
    fn moderation_labels_round_trip_through_from_str() {
        for label in [
            ModerationLabel::Takedown,
            ModerationLabel::Suspend,
            ModerationLabel::Hide,
            ModerationLabel::Warn,
        ] {
            assert_eq!(label.as_str().parse::<ModerationLabel>().unwrap(), label);
        }
        assert!("spam".parse::<ModerationLabel>().is_err());
    }

    #[test]
    fn targets_come_from_the_parsed_label_uri() {
        let record = UriValue::new_owned(REPO).unwrap();
        assert!(matches!(
            LabelTarget::try_from(&record),
            Ok(LabelTarget::Record(_))
        ));
        let account = UriValue::new_owned(BOB_DID).unwrap();
        assert!(matches!(
            LabelTarget::try_from(&account),
            Ok(LabelTarget::Account(_))
        ));
        let other = UriValue::new_owned("https://tangled.org").unwrap();
        assert!(LabelTarget::try_from(&other).is_err());
    }

    #[test]
    fn reset_drops_everything() {
        let index = index();
        let bob = bob();
        index.apply(label(LabelTarget::Account(&bob), "!warn"));
        index.reset();
        assert!(index.is_empty());
    }
}
