//! The old store's per-repo social COB model, kept to read COB history.

use std::fmt::Debug;
use std::marker::PhantomData;

use knot_cob::{
    Append, Authored, Authorize, ChangePayload, Checkpoint, Emits, Evaluate, HistoryModel,
    SnapshotStride, StateSize, WriteContext,
};
use knot_cobs::Opening;
use knot_record::ticket::TicketState;
use knot_types::{
    AccountDid, ActorId, Blocked, Decision, LabelKey, RecordAddress, RecordCid, RecordCollection,
    SubjectNumber, TypeName, UnixSeconds,
};
use serde::de::{DeserializeOwned, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Creation {
    pub address: RecordAddress,
    pub author: AccountDid,
    pub number: SubjectNumber,
    pub parent: Option<RecordAddress>,
    pub created_at: UnixSeconds,
    pub produces: RecordCid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Editing {
    pub author: AccountDid,
    pub from: RecordCid,
    pub produces: RecordCid,
    pub edited_at: UnixSeconds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Erasure {
    pub author: AccountDid,
    pub from: RecordCid,
    pub erased_at: UnixSeconds,
}

pub trait SocialBody:
    Serialize + DeserializeOwned + Debug + Clone + PartialEq + Eq + Sized
{
    const COLLECTION: &'static str;
    const OPENING: Opening;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
pub enum SocialChange<B> {
    Open { creation: Creation, body: B },
    Edit { editing: Editing, body: B },
    Erase { erasure: Erasure },
}

pub trait Social {
    fn emission(&self) -> Emission<'_>;
}

impl<B> Social for SocialChange<B> {
    fn emission(&self) -> Emission<'_> {
        match self {
            Self::Open { creation, .. } => Emission::Open(creation),
            Self::Edit { editing, .. } => Emission::Edit(editing),
            Self::Erase { erasure } => Emission::Erase(erasure),
        }
    }
}

impl<B> Authored for SocialChange<B> {
    fn author(&self) -> &AccountDid {
        self.emission().author()
    }
}

impl<B: SocialBody> ChangePayload for SocialChange<B> {
    const TYPE: &'static str = B::COLLECTION;

    fn address(&self) -> Option<RecordAddress> {
        match self {
            Self::Open { creation, .. } => Some(creation.address.clone()),
            Self::Edit { .. } | Self::Erase { .. } => None,
        }
    }

    fn emits(&self) -> Emits {
        match self.emission().produces() {
            Some(produces) => Emits::Version(produces),
            None => Emits::Tombstone,
        }
    }

    fn collection() -> Option<RecordCollection> {
        Some(collection_of::<B>())
    }

    fn stamped_at(&self) -> Option<UnixSeconds> {
        Some(self.emission().at())
    }
}

pub struct SocialCob<B>(PhantomData<B>);

impl<B: SocialBody> SocialCob<B> {
    pub fn collection() -> RecordCollection {
        collection_of::<B>()
    }
}

fn collection_of<B: SocialBody>() -> RecordCollection {
    RecordCollection::new(B::COLLECTION).expect("Social collection is valid NSID")
}

impl<B: SocialBody> Evaluate for SocialCob<B> {
    type State = SocialState;
    type Change = SocialChange<B>;

    const HISTORY: HistoryModel = HistoryModel::Convergent;

    fn initial() -> Self::State {
        SocialState::Unopened
    }

    fn apply(state: Self::State, change: Self::Change, _author: &ActorId) -> Self::State {
        state.apply(&change)
    }
}

impl<B: SocialBody> Checkpoint for SocialCob<B> {
    const SNAPSHOT_STRIDE: SnapshotStride = SnapshotStride::new(64);

    fn checkpoint_size(_state: &Self::State) -> StateSize {
        StateSize::new(1)
    }
}

impl<B: SocialBody> Authorize for SocialCob<B> {
    fn may_create(cx: &WriteContext<'_>) -> Decision {
        B::OPENING.decide(cx.permission())
    }

    fn may_append(cx: &WriteContext<'_>, state: &Self::State, change: &Self::Change) -> Append {
        state.decide(B::OPENING, cx, change)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub state: TicketState,
    #[serde(default)]
    pub tangled_labels: Option<Vec<LabelKey>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignees: Option<Vec<AccountDid>>,
}

impl SocialBody for Ticket {
    const COLLECTION: &'static str = knot_record::ticket::TICKET_COLLECTION;
    const OPENING: Opening = Opening::Contribution;
}

pub type TicketChange = SocialChange<Ticket>;
pub type TicketCob = SocialCob<Ticket>;

pub(super) fn is_social(type_name: &TypeName) -> bool {
    knot_cobs::social_collections()
        .iter()
        .any(|collection| collection.as_str() == type_name.as_str())
}

/// A social COB's root change, read only for its address.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
pub(super) enum Root {
    Open { creation: Creation },
    Edit {},
    Erase {},
}

impl ChangePayload for Root {
    const TYPE: &'static str = "org.tangled.legacy.social";

    fn address(&self) -> Option<RecordAddress> {
        match self {
            Self::Open { creation } => Some(creation.address.clone()),
            Self::Edit {} | Self::Erase {} => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emission<'a> {
    Open(&'a Creation),
    Edit(&'a Editing),
    Erase(&'a Erasure),
}

impl<'a> Emission<'a> {
    pub const fn author(self) -> &'a AccountDid {
        match self {
            Self::Open(creation) => &creation.author,
            Self::Edit(editing) => &editing.author,
            Self::Erase(erasure) => &erasure.author,
        }
    }

    pub const fn from(self) -> Option<RecordCid> {
        match self {
            Self::Open(_) => None,
            Self::Edit(editing) => Some(editing.from),
            Self::Erase(erasure) => Some(erasure.from),
        }
    }

    pub const fn produces(self) -> Option<RecordCid> {
        match self {
            Self::Open(creation) => Some(creation.produces),
            Self::Edit(editing) => Some(editing.produces),
            Self::Erase(_) => None,
        }
    }

    pub const fn at(self) -> UnixSeconds {
        match self {
            Self::Open(creation) => creation.created_at,
            Self::Edit(editing) => editing.edited_at,
            Self::Erase(erasure) => erasure.erased_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocialObject {
    address: RecordAddress,
    author: AccountDid,
    number: SubjectNumber,
    parent: Option<RecordAddress>,
    created_at: UnixSeconds,
    editor: AccountDid,
    updated_at: UnixSeconds,
    version: Option<RecordCid>,
}

impl SocialObject {
    pub const fn address(&self) -> &RecordAddress {
        &self.address
    }

    pub const fn author(&self) -> &AccountDid {
        &self.author
    }

    pub const fn number(&self) -> SubjectNumber {
        self.number
    }

    pub const fn parent(&self) -> Option<&RecordAddress> {
        self.parent.as_ref()
    }

    pub const fn created_at(&self) -> UnixSeconds {
        self.created_at
    }

    pub const fn editor(&self) -> &AccountDid {
        &self.editor
    }

    pub const fn updated_at(&self) -> UnixSeconds {
        self.updated_at
    }

    pub const fn version(&self) -> Option<RecordCid> {
        self.version
    }

    pub const fn is_erased(&self) -> bool {
        self.version.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocialState {
    #[default]
    Unopened,
    Live(Box<SocialObject>),
}
impl SocialState {
    pub fn object(&self) -> Option<&SocialObject> {
        match self {
            Self::Unopened => None,
            Self::Live(object) => Some(object.as_ref()),
        }
    }

    pub fn apply(self, change: &impl Social) -> Self {
        match (self, change.emission()) {
            (Self::Unopened, Emission::Open(creation)) => Self::Live(Box::new(SocialObject {
                address: creation.address.clone(),
                author: creation.author.clone(),
                number: creation.number,
                parent: creation.parent.clone(),
                created_at: creation.created_at,
                editor: creation.author.clone(),
                updated_at: creation.created_at,
                version: Some(creation.produces),
            })),
            (Self::Unopened, Emission::Edit(_) | Emission::Erase(_)) => Self::Unopened,
            (Self::Live(object), Emission::Open(_)) => Self::Live(object),
            (Self::Live(object), emission) if emission.from() != object.version => {
                Self::Live(object)
            }
            (Self::Live(object), emission) => Self::Live(Box::new(SocialObject {
                editor: emission.author().clone(),
                updated_at: emission.at(),
                version: emission.produces(),
                ..*object
            })),
        }
    }

    pub fn decide(&self, opening: Opening, cx: &WriteContext<'_>, change: &impl Social) -> Append {
        let Self::Live(object) = self else {
            return Append::Deny;
        };
        let emission = change.emission();
        let permission = cx.permission();
        let own = object.author == *cx.actor() && matches!(permission.blocked(), Blocked::No);
        let permitted = match emission {
            Emission::Open(_) => false,
            Emission::Edit(_) => opening.admits_edit(permission, own),
            Emission::Erase(_) => opening.admits_erase(permission, own),
        };
        match (permitted, object.version) {
            (false, _) | (true, None) => Append::Deny,
            (true, Some(current)) if emission.from() != Some(current) => Append::Stale { current },
            (true, Some(_)) => Append::Allow,
        }
    }
}

const MAX_BODY_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnyBody;

// I know, I know, `IgnoredAny` exists.
// However it traverses nested values, and this is user input, and I don't want to traverse
// forever from malicious input.
impl<'de> Deserialize<'de> for AnyBody {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Bounded(MAX_BODY_DEPTH)
            .deserialize(deserializer)
            .map(|()| Self)
    }
}

struct Bounded(usize);

impl Bounded {
    fn deeper<E: serde::de::Error>(self) -> Result<Self, E> {
        self.0
            .checked_sub(1)
            .map(Self)
            .ok_or_else(|| E::custom(format!("Body nests deeper than {MAX_BODY_DEPTH} levels")))
    }
}

impl<'de> DeserializeSeed<'de> for Bounded {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Bounded {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Record body nested at most {MAX_BODY_DEPTH} levels deep")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_i128<E>(self, _: i128) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u128<E>(self, _: u128) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_bytes<E>(self, _: &[u8]) -> Result<(), E> {
        Ok(())
    }

    fn visit_none<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_some<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        self.deserialize(deserializer)
    }

    fn visit_newtype_struct<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<(), D::Error> {
        self.deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let inner = self.deeper::<A::Error>()?.0;
        std::iter::from_fn(|| seq.next_element_seed(Bounded(inner)).transpose())
            .try_for_each(|element| element)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let inner = self.deeper::<A::Error>()?.0;
        std::iter::from_fn(|| {
            map.next_entry_seed(Bounded(inner), Bounded(inner))
                .transpose()
        })
        .try_for_each(|entry| entry.map(|((), ())| ()))
    }
}

pub type AnySocialChange = SocialChange<AnyBody>;

pub fn decode_social(payload: &[u8]) -> Result<AnySocialChange, knot_cob::PayloadError> {
    knot_cob::decode_payload(payload)
}
