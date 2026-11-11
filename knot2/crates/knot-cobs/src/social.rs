use std::fmt::Debug;
use std::marker::PhantomData;

use knot_cob::{
    Append, Approved, Authored, Authorize, ChangePayload, Checkpoint, CobHome, CobStore, Emits,
    Evaluate, HistoryModel, Materialized, Record, SnapshotStride, StateSize, WriteContext,
};
use knot_runtime::Signer;
use knot_types::{
    AccountDid, ActorId, Blocked, CobId, ContributionPermission, ContributionPolicy, Decision,
    RecordAddress, RecordBody, RecordCid, RecordCollection, RepoDid, RepoRole, SubjectNumber,
    UnixSeconds,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    Contribution,
    Reaction,
    Moderation,
    Ownership,
    Triage,
    Collaboration,
    // owner and collaborators add, only the owner changes or removes
    Allowlist,
}

impl Opening {
    pub fn decide(self, permission: ContributionPermission) -> Decision {
        match self {
            Self::Contribution | Self::Reaction => permission.contributes(),
            Self::Moderation => Decision::allow_if(
                permission.contributes().is_allowed() || permission.moderates().is_allowed(),
            ),
            Self::Ownership => Decision::allow_if(
                permission.blocked() == Blocked::No && matches!(permission.role(), RepoRole::Owner),
            ),
            Self::Triage | Self::Collaboration | Self::Allowlist => Decision::allow_if(
                permission.blocked() == Blocked::No
                    && matches!(permission.role(), RepoRole::Owner | RepoRole::Collaborator),
            ),
        }
    }

    pub fn admits_edit(self, permission: ContributionPermission, own: bool) -> bool {
        match self {
            Self::Contribution | Self::Reaction | Self::Moderation => {
                (own && permission.contributes().is_allowed())
                    || permission.moderates().is_allowed()
            }
            Self::Ownership | Self::Allowlist => Self::Ownership.decide(permission).is_allowed(),
            Self::Collaboration => Self::Collaboration.decide(permission).is_allowed(),
            Self::Triage => false,
        }
    }

    pub fn admits_erase(self, permission: ContributionPermission, own: bool) -> bool {
        match self {
            Self::Contribution => permission.moderates().is_allowed(),
            Self::Reaction | Self::Moderation | Self::Triage => {
                own || permission.moderates().is_allowed()
            }
            Self::Ownership | Self::Allowlist => Self::Ownership.decide(permission).is_allowed(),
            Self::Collaboration => Self::Collaboration.decide(permission).is_allowed(),
        }
    }
}

pub trait SocialBody:
    Serialize + DeserializeOwned + Debug + Clone + PartialEq + Eq + Sized
{
    const COLLECTION: &'static str;
    const OPENING: Opening;
    const RESERVES_ERASED_KEY: bool = true;
    fn from_stored(body: &RecordBody) -> Result<Self, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    AtSeed,
    Superseded,
}

#[derive(Debug, thiserror::Error)]
pub enum SettleError {
    #[error(transparent)]
    Cob(#[from] knot_cob::CobError),
    #[error("{0}")]
    Stored(String),
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn settle<B: SocialBody>(
    store: &CobStore,
    home: &CobHome,
    repo: &RepoDid,
    signer: &dyn Signer,
    existing: Option<CobId>,
    creation: Creation,
    record: RecordBody,
    edits: Vec<(Editing, RecordBody)>,
) -> Result<Settled, SettleError> {
    let created_at = creation.created_at;
    let body = B::from_stored(&record).map_err(SettleError::Stored)?;
    let permission =
        ContributionPermission::new(Blocked::No, RepoRole::Owner, ContributionPolicy::Anyone);
    let author = creation.author.clone();
    let cx = WriteContext::new(&author, repo, permission);
    let versions: Vec<RecordCid> = std::iter::once(creation.produces)
        .chain(edits.iter().map(|(editing, _)| editing.produces))
        .collect();
    let object = match existing {
        None => {
            let materialized = Materialized {
                change: SocialChange::Open { creation, body },
                record: Record::version(record),
            };
            let approved = Approved::signed_by(&cx, materialized)?;
            store
                .create_approved::<SocialCob<B>>(home, &approved, signer, created_at)?
                .object
        }
        Some(object) => object,
    };
    let current = store
        .get::<SocialCob<B>>(object)?
        .state()
        .object()
        .and_then(|live| live.version());
    let Some(at) = versions
        .iter()
        .rposition(|version| Some(*version) == current)
    else {
        return Ok(Settled::Superseded);
    };
    for (editing, record) in edits.into_iter().skip(at) {
        let edited_at = editing.edited_at;
        let editor = editing.author.clone();
        let cx = WriteContext::new(&editor, repo, permission);
        let materialized = Materialized {
            change: SocialChange::Edit {
                editing,
                body: B::from_stored(&record).map_err(SettleError::Stored)?,
            },
            record: Record::version(record),
        };
        let approved = Approved::signed_by(&cx, materialized)?;
        store.append_approved::<SocialCob<B>>(home, object, &approved, signer, edited_at)?;
    }
    Ok(Settled::AtSeed)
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

#[macro_export]
macro_rules! social_cob {
    (
        body = $body:ty,
        change = $change:ident,
        cob = $cob:ident,
        collection = $collection:expr,
        opening = $opening:expr,
        $(reserves_erased_key = $reserves_erased_key:expr,)?
        stored = $stored:path $(,)?
    ) => {
        impl $crate::SocialBody for $body {
            const COLLECTION: &'static str = $collection;
            const OPENING: $crate::Opening = $opening;
            $(const RESERVES_ERASED_KEY: bool = $reserves_erased_key;)?

            fn from_stored(body: &knot_types::RecordBody) -> Result<Self, String> {
                $stored(body)
            }
        }

        pub type $change = $crate::SocialChange<$body>;
        pub type $cob = $crate::SocialCob<$body>;
    };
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

#[cfg(test)]
pub(crate) fn seeded(address: RecordAddress, parent: Option<RecordAddress>) -> Creation {
    Creation {
        address,
        author: AccountDid::new("did:plc:nel").unwrap(),
        number: SubjectNumber::FIRST,
        parent,
        created_at: UnixSeconds::new(1),
        produces: knot_types::RecordBody::new(vec![0x64, b'k', b'e', b'l', b'p'])
            .unwrap()
            .cid(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_types::{Blocked, RecordBody, RecordRkey, RepoRole};
    use proptest::prelude::*;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NoteBody {
        text: String,
    }

    fn note_stored(_: &RecordBody) -> Result<NoteBody, String> {
        Ok(NoteBody {
            text: String::new(),
        })
    }

    social_cob! {
        body = NoteBody,
        change = NoteChange,
        cob = NoteCob,
        collection = "org.tangled.test.note",
        opening = Opening::Contribution,
        stored = note_stored,
    }

    fn who(suffix: u8) -> AccountDid {
        AccountDid::new(format!("did:plc:a{suffix}")).unwrap()
    }

    fn version(seed: u8) -> RecordCid {
        RecordBody::new(vec![seed]).unwrap().cid()
    }

    fn address() -> RecordAddress {
        RecordAddress::new(
            NoteCob::collection(),
            RecordRkey::new("3lubrptx57d22").unwrap(),
        )
    }

    fn creation(author: u8, seed: u8) -> Creation {
        Creation {
            address: address(),
            author: who(author),
            number: SubjectNumber::FIRST,
            parent: None,
            created_at: UnixSeconds::new(1),
            produces: version(seed),
        }
    }

    fn opened(author: u8, seed: u8) -> AnySocialChange {
        AnySocialChange::Open {
            creation: creation(author, seed),
            body: AnyBody,
        }
    }

    fn edited(author: u8, from: u8, seed: u8, at: i64) -> AnySocialChange {
        AnySocialChange::Edit {
            editing: Editing {
                author: who(author),
                from: version(from),
                produces: version(seed),
                edited_at: UnixSeconds::new(at),
            },
            body: AnyBody,
        }
    }

    fn erased(author: u8, from: u8, at: i64) -> AnySocialChange {
        AnySocialChange::Erase {
            erasure: Erasure {
                author: who(author),
                from: version(from),
                erased_at: UnixSeconds::new(at),
            },
        }
    }

    fn replayed(changes: &[AnySocialChange]) -> SocialState {
        changes
            .iter()
            .fold(SocialState::Unopened, |state, change| state.apply(change))
    }

    #[test]
    fn a_change_before_the_root_leaves_the_object_unopened() {
        assert_eq!(replayed(&[edited(1, 1, 2, 2)]), SocialState::Unopened);
        assert_eq!(replayed(&[erased(1, 1, 2)]), SocialState::Unopened);
        assert!(
            replayed(&[opened(1, 1), edited(1, 1, 2, 2)])
                .object()
                .is_some_and(|object| object.version() == Some(version(2))),
            "the state follows the version the latest change produced"
        );
    }

    #[test]
    fn a_second_root_never_moves_an_object_that_is_already_open() {
        let once = replayed(&[opened(1, 1)]);
        let twice = replayed(&[opened(1, 1), opened(2, 9)]);
        assert_eq!(
            once, twice,
            "The address the root fixed, and the author that mr root named, both outlive any later root"
        );
    }

    #[test]
    fn an_erasure_clears_the_version_and_keeps_the_authorship() {
        let state = replayed(&[opened(1, 1), erased(1, 1, 5)]);
        let object = state.object().expect("Erased object still exists");
        assert!(object.is_erased());
        assert_eq!(object.author(), &who(1));
        assert_eq!(object.number(), SubjectNumber::FIRST);
    }

    #[test]
    fn an_edit_made_from_an_older_version_never_reaches_the_state() {
        let live = replayed(&[opened(1, 1), edited(1, 1, 2, 2)]);
        let stale = replayed(&[opened(1, 1), edited(1, 1, 2, 2), edited(1, 1, 3, 3)]);
        assert_eq!(
            live, stale,
            "the projection ought to pin the version Edit states it was made from"
        );
    }

    #[test]
    fn only_one_of_two_changes_from_a_shared_version_is_stored() {
        assert!(
            replayed(&[opened(1, 1), erased(1, 1, 2), edited(1, 1, 3, 3)])
                .object()
                .is_some_and(SocialObject::is_erased),
            "Edit from version erasure retired doesn't republish the record"
        );
        assert_eq!(
            replayed(&[opened(1, 1), edited(1, 1, 3, 3), erased(1, 1, 2)])
                .object()
                .and_then(SocialObject::version),
            Some(version(3)),
            "Erasure chasing version that already moved is stale"
        );
    }

    #[test]
    fn the_wire_mirror_decodes_what_a_typed_change_encodes() {
        let typed = NoteChange::Open {
            creation: creation(1, 1),
            body: NoteBody {
                text: "kelp".to_owned(),
            },
        };
        let bytes = typed.encode().unwrap();
        assert_eq!(
            decode_social(&bytes).unwrap().emission(),
            typed.emission(),
            "Indexer reads the same schema the writer wrote, not some copy of it"
        );
        assert_eq!(
            NoteChange::decode(&bytes).unwrap(),
            typed,
            "Typed round trip keeps the body the wire mirror drops"
        );
    }

    #[test]
    fn a_social_change_stamps_itself_with_the_time_it_declares() {
        let erasure = NoteChange::Erase {
            erasure: Erasure {
                author: who(1),
                from: version(1),
                erased_at: UnixSeconds::new(9),
            },
        };
        assert_eq!(
            erasure.stamped_at(),
            Some(UnixSeconds::new(9)),
            "Engine stamps the erasure with the signed clock, not the payload's"
        );
        assert_eq!(erasure.emits(), Emits::Tombstone);
        assert_eq!(NoteChange::collection(), Some(NoteCob::collection()));
        assert_eq!(NoteChange::type_name().as_str(), NoteBody::COLLECTION);
    }

    fn permission(role: RepoRole, blocked: Blocked) -> knot_types::ContributionPermission {
        knot_types::ContributionPermission::new(
            blocked,
            role,
            knot_types::ContributionPolicy::Anyone,
        )
    }

    fn decide(
        opening: Opening,
        state: &SocialState,
        actor: u8,
        permission: knot_types::ContributionPermission,
        change: &AnySocialChange,
    ) -> Append {
        let actor = who(actor);
        let repo = knot_types::RepoDid::new("did:plc:squid").unwrap();
        state.decide(
            opening,
            &WriteContext::new(&actor, &repo, permission),
            change,
        )
    }

    #[test]
    fn the_blocklist_outranks_an_edit_of_an_account_s_own_object() {
        let live = replayed(&[opened(1, 1)]);
        let edit = edited(1, 1, 2, 2);
        let erase = erased(1, 1, 2);
        assert_eq!(
            decide(
                Opening::Contribution,
                &live,
                1,
                permission(RepoRole::Stranger, Blocked::No),
                &edit
            ),
            Append::Allow,
            "Author who isn't blocked edits the text said author wrote"
        );
        assert_eq!(
            decide(
                Opening::Contribution,
                &live,
                1,
                permission(RepoRole::Stranger, Blocked::Yes),
                &edit
            ),
            Append::Deny,
            "Banned account doesn't rewrite the text this knot publishes for the account"
        );
        assert_eq!(
            decide(
                Opening::Contribution,
                &live,
                1,
                permission(RepoRole::Stranger, Blocked::Yes),
                &erase
            ),
            Append::Deny,
            "Banned account doesn't erase text either; erasure is moderation action"
        );
        assert_eq!(
            decide(
                Opening::Contribution,
                &live,
                1,
                permission(RepoRole::Owner, Blocked::Yes),
                &erase
            ),
            Append::Deny,
            "Blocklist denies owner's retraction too"
        );
    }

    #[test]
    fn only_a_moderator_erases_contributed_text() {
        use knot_types::{ContributionPermission, ContributionPolicy};
        let live = replayed(&[opened(1, 1)]);
        let erase = erased(1, 1, 2);
        let open = ContributionPermission::new(
            Blocked::No,
            RepoRole::Stranger,
            ContributionPolicy::Anyone,
        );
        assert_eq!(
            decide(Opening::Contribution, &live, 1, open, &edited(1, 1, 2, 2)),
            Append::Allow,
            "Stranger still edits the text they wrote"
        );
        assert_eq!(
            decide(Opening::Contribution, &live, 1, open, &erase),
            Append::Deny,
            "But erasing it is a collaborator's call, even under an open policy"
        );
        assert_eq!(
            decide(Opening::Reaction, &live, 1, open, &erase),
            Append::Allow,
            "A reaction is still the stranger's to take back"
        );
        assert_eq!(
            decide(Opening::Reaction, &live, 2, open, &erase),
            Append::Deny,
            "Not somebody else's reaction, though"
        );
        let collaborator = ContributionPermission::new(
            Blocked::No,
            RepoRole::Collaborator,
            ContributionPolicy::Collaborators,
        );
        assert_eq!(
            decide(Opening::Contribution, &live, 2, collaborator, &erase),
            Append::Allow,
            "Collaborator erases anyone's text"
        );
        let banned = ContributionPermission::new(
            Blocked::Yes,
            RepoRole::Stranger,
            ContributionPolicy::Anyone,
        );
        assert_eq!(
            decide(Opening::Contribution, &live, 1, banned, &erase),
            Append::Deny,
            "A blocked account mustn't write anything, retraction included"
        );
    }

    #[test]
    fn openings_decide_from_role_policy_and_block() {
        use knot_types::{ContributionPolicy, Membership};
        [
            (
                Opening::Contribution,
                RepoRole::KnotAdmin(Membership::Outsider),
                ContributionPolicy::Collaborators,
                Blocked::No,
                Decision::Deny,
                "an admin can't open an issue on a collaborators-only repo",
            ),
            (
                Opening::Moderation,
                RepoRole::KnotAdmin(Membership::Outsider),
                ContributionPolicy::Collaborators,
                Blocked::No,
                Decision::Allow,
                "But closes one",
            ),
            (
                Opening::Moderation,
                RepoRole::Stranger,
                ContributionPolicy::Collaborators,
                Blocked::No,
                Decision::Deny,
                "Policy that shut the author out of editing shuts them out of transitions too",
            ),
            (
                Opening::Moderation,
                RepoRole::Stranger,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Allow,
                "And a contributor opens one",
            ),
            (
                Opening::Moderation,
                RepoRole::Owner,
                ContributionPolicy::Anyone,
                Blocked::Yes,
                Decision::Deny,
                "Blocklist outranks both roles",
            ),
            (
                Opening::Ownership,
                RepoRole::Owner,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Allow,
                "Owner defines repository labels",
            ),
            (
                Opening::Ownership,
                RepoRole::Owner,
                ContributionPolicy::Anyone,
                Blocked::Yes,
                Decision::Deny,
                "Blocklist outranks the owner's label defs too",
            ),
            (
                Opening::Ownership,
                RepoRole::KnotAdmin(Membership::Outsider),
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "an admin moderates labels and leaves authoring to the owner",
            ),
            (
                Opening::Ownership,
                RepoRole::Collaborator,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "a collaborator writes code and issues, and the owner writes the label set",
            ),
            (
                Opening::Collaboration,
                RepoRole::Collaborator,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Allow,
                "a collaborator adds to the label set",
            ),
            (
                Opening::Collaboration,
                RepoRole::Stranger,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "an open contribution policy doesn't let a stranger add labels",
            ),
            (
                Opening::Collaboration,
                RepoRole::Collaborator,
                ContributionPolicy::Anyone,
                Blocked::Yes,
                Decision::Deny,
                "a blocked collaborator adds nothing",
            ),
            (
                Opening::Triage,
                RepoRole::Collaborator,
                ContributionPolicy::Collaborators,
                Blocked::No,
                Decision::Allow,
                "a collaborator applies labels, the appview's repo:push rule",
            ),
            (
                Opening::Triage,
                RepoRole::Stranger,
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "an open contribution policy accepts issues and rejects label ops",
            ),
            (
                Opening::Triage,
                RepoRole::KnotAdmin(Membership::Outsider),
                ContributionPolicy::Anyone,
                Blocked::No,
                Decision::Deny,
                "repo:push is owner or collaborator, and a knot admin is neither",
            ),
        ]
        .into_iter()
        .for_each(|(opening, role, policy, blocked, expected, why)| {
            let permission = knot_types::ContributionPermission::new(blocked, role, policy);
            assert_eq!(opening.decide(permission), expected, "{why}");
        });
    }

    #[test]
    fn an_allowlist_takes_a_collaborators_entry_but_only_the_owner_changes_it() {
        let live = replayed(&[opened(2, 1)]);
        let owner = permission(RepoRole::Owner, Blocked::No);
        let collaborator = permission(RepoRole::Collaborator, Blocked::No);
        assert!(Opening::Allowlist.decide(collaborator).is_allowed());
        assert!(
            !Opening::Allowlist
                .decide(permission(RepoRole::Stranger, Blocked::No))
                .is_allowed()
        );
        assert_eq!(
            decide(
                Opening::Allowlist,
                &live,
                2,
                collaborator,
                &edited(2, 1, 2, 2)
            ),
            Append::Deny,
            "the collaborator who added an entry can't update it"
        );
        assert_eq!(
            decide(Opening::Allowlist, &live, 1, owner, &edited(1, 1, 2, 2)),
            Append::Allow
        );
        assert_eq!(
            decide(Opening::Allowlist, &live, 2, collaborator, &erased(2, 1, 2)),
            Append::Deny
        );
    }

    #[test]
    fn edit_and_erasure_belong_to_author_or_moderator() {
        let live = replayed(&[opened(1, 1)]);
        let open = opened(2, 5);
        let good = permission(RepoRole::Stranger, Blocked::No);
        let collaborator = permission(RepoRole::Collaborator, Blocked::No);
        [
            (
                good,
                edited(2, 1, 2, 2),
                Append::Deny,
                "Stranger doesn't edit somebody else's text",
            ),
            (
                good,
                erased(2, 1, 2),
                Append::Deny,
                "Stranger doesn't erase text either; erasure needs moderator",
            ),
            (
                collaborator,
                erased(2, 1, 2),
                Append::Allow,
                "Collaborator takes down the text the repository publishes",
            ),
            (
                collaborator,
                edited(2, 1, 2, 2),
                Append::Allow,
                "And rewrites it, with the collaborator as the new version's editor",
            ),
        ]
        .into_iter()
        .for_each(|(permission, change, expected, why)| {
            assert_eq!(
                decide(Opening::Contribution, &live, 2, permission, &change),
                expected,
                "{why}"
            );
        });
        assert_eq!(
            decide(Opening::Contribution, &live, 1, good, &open),
            Append::Deny,
            "Root, and only root, opens object"
        );
        assert_eq!(
            decide(
                Opening::Contribution,
                &SocialState::Unopened,
                1,
                good,
                &edited(1, 1, 2, 2)
            ),
            Append::Deny,
            "An object no one opened doesn't take appends"
        );
    }

    #[test]
    fn label_openings_decide_who_edits_and_erases() {
        use knot_types::Membership;
        let live = replayed(&[opened(1, 1)]);
        let owner = permission(RepoRole::Owner, Blocked::No);
        let admin = permission(RepoRole::KnotAdmin(Membership::Outsider), Blocked::No);
        let collaborator = permission(RepoRole::Collaborator, Blocked::No);
        let stranger = permission(RepoRole::Stranger, Blocked::No);
        [
            (
                Opening::Ownership,
                1,
                owner,
                edited(1, 1, 2, 2),
                Append::Allow,
                "Owner rewrites repository label defs",
            ),
            (
                Opening::Ownership,
                1,
                admin,
                edited(1, 1, 2, 2),
                Append::Deny,
                "an admin moderates labels and leaves authoring to the owner",
            ),
            (
                Opening::Ownership,
                1,
                owner,
                erased(1, 1, 2),
                Append::Allow,
                "Owner deletes a def and accompanying slug",
            ),
            (
                Opening::Ownership,
                2,
                owner,
                edited(1, 1, 2, 2),
                Append::Allow,
                "Whoever owns the repository edits, and a former owner who authored the \
                 def doesn't",
            ),
            (
                Opening::Collaboration,
                1,
                collaborator,
                edited(1, 1, 2, 2),
                Append::Allow,
                "a collaborator rewrites the def they added",
            ),
            (
                Opening::Collaboration,
                1,
                collaborator,
                erased(1, 1, 2),
                Append::Allow,
                "a collaborator erases the def they added",
            ),
            (
                Opening::Collaboration,
                2,
                owner,
                erased(1, 1, 2),
                Append::Allow,
                "the owner erases a def a collaborator added",
            ),
            (
                Opening::Triage,
                1,
                collaborator,
                edited(1, 1, 2, 2),
                Append::Deny,
                "A label op stays as written, author included",
            ),
            (
                Opening::Triage,
                1,
                collaborator,
                erased(1, 1, 2),
                Append::Allow,
                "Author retracts the label op",
            ),
            (
                Opening::Triage,
                1,
                admin,
                erased(1, 1, 2),
                Append::Allow,
                "An admin retracts a label op too, moderating the label set",
            ),
            (
                Opening::Triage,
                2,
                stranger,
                erased(1, 1, 2),
                Append::Deny,
                "A stranger doesn't retract a label op",
            ),
        ]
        .into_iter()
        .for_each(|(opening, actor, permission, change, expected, why)| {
            assert_eq!(
                decide(opening, &live, actor, permission, &change),
                expected,
                "{why}"
            );
        });
    }

    #[test]
    fn an_edit_from_a_version_that_moved_on_reads_the_current_one() {
        let live = replayed(&[opened(1, 1), edited(1, 1, 2, 2)]);
        let good = permission(RepoRole::Stranger, Blocked::No);
        assert_eq!(
            decide(Opening::Contribution, &live, 1, good, &edited(1, 1, 3, 3)),
            Append::Stale {
                current: version(2)
            },
            "Loser of the race reads the version it has to rebase onto"
        );
        assert_eq!(
            decide(Opening::Contribution, &live, 1, good, &edited(1, 2, 3, 3)),
            Append::Allow
        );
        let erased_state = replayed(&[opened(1, 1), erased(1, 1, 2)]);
        assert_eq!(
            decide(
                Opening::Contribution,
                &erased_state,
                1,
                good,
                &edited(1, 1, 3, 3)
            ),
            Append::Deny,
            "Erased object doesn't leave any version to edit from"
        );
    }

    fn changes() -> impl Strategy<Value = Vec<AnySocialChange>> {
        proptest::collection::vec((0u8..3, 0u8..4, 1u8..5, 1u8..5), 0..8).prop_map(|ops| {
            std::iter::once(opened(0, 0))
                .chain(
                    ops.into_iter()
                        .enumerate()
                        .map(|(index, (op, author, from, seed))| {
                            let at = index as i64 + 2;
                            match op {
                                0 => opened(author, seed),
                                1 => edited(author, from, seed, at),
                                _ => erased(author, from, at),
                            }
                        }),
                )
                .collect()
        })
    }

    #[derive(Serialize)]
    struct Nest(Vec<Nest>);

    fn nested(depth: usize) -> Nest {
        (0..depth).fold(Nest(Vec::new()), |inner, _| Nest(vec![inner]))
    }

    #[test]
    fn the_wire_mirror_rejects_a_body_nested_past_the_depth_it_will_walk() {
        let wire = |depth: usize| {
            serde_ipld_dagcbor::to_vec(&SocialChange::Open {
                creation: creation(1, 1),
                body: nested(depth),
            })
            .unwrap()
        };
        assert!(
            decode_social(&wire(MAX_BODY_DEPTH - 1)).is_ok(),
            "Body within the bound decodes. Its nesting is the indexer's to ignore"
        );
        assert!(
            decode_social(&wire(MAX_BODY_DEPTH + 8)).is_err(),
            "Body past bound is refused instead of walked recursively"
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

        #[test]
        fn replayed_changes_match_the_first_pass_state(changes in changes()) {
            let once = replayed(&changes);
            let doubled: Vec<AnySocialChange> = changes
                .iter()
                .flat_map(|change| [change.clone(), change.clone()])
                .collect();
            prop_assert_eq!(
                once,
                replayed(&doubled),
                "Replayed change set gives the state the first pass reached"
            );
        }

        #[test]
        fn author_is_fixed_at_root_whatever_follows(changes in changes()) {
            prop_assume!(changes.len() > 1);
            let whole = replayed(&changes);
            let prefix = replayed(&changes[..changes.len().saturating_sub(1)]);
            prop_assert_eq!(
                prefix.object().map(SocialObject::author),
                whole.object().map(SocialObject::author),
                "author is fixed at the root. Later changes don't move it"
            );
        }
    }
}
