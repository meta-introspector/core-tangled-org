#![allow(dead_code)]

use std::path::PathBuf;

use knot_cob::{
    Approved, Authored, Authorize, ChangePayload, Checkpoint, CobHome, CobId, CobStore,
    KnotAuthored, Materialized, Record, WriteContext,
};
use knot_cobs::{
    CollaboratorsChange, Creation, Editing, Erasure, Grant, IssueChange, IssueCob,
    IssueStateChange, MembersChange, Registration, RegistryChange, Removal, Transition,
};
use knot_git::{Layout, Repo};
use knot_index::{Index, KeyBudget};
use knot_record::issue::IssueState;
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{
    AccountDid, Blocked, ContributionPermission, ContributionPolicy, KnotId, OwnerDid,
    RecordAddress, RecordBody, RecordCid, RecordCollection, RecordRkey, RepoDid, RepoName,
    RepoRkey, RepoRole, SubjectNumber, TypeName, UnixSeconds, dag_cbor_cid,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tempfile::TempDir;

pub fn acc(suffix: &str) -> AccountDid {
    AccountDid::new(format!("did:plc:{suffix}")).unwrap()
}

pub fn own(suffix: &str) -> OwnerDid {
    OwnerDid::new(format!("did:plc:{suffix}")).unwrap()
}

pub fn repo_did(suffix: &str) -> RepoDid {
    RepoDid::new(format!("did:plc:{suffix}")).unwrap()
}

pub fn rkey(value: &str) -> RepoRkey {
    RepoRkey::new(value).unwrap()
}

pub fn tid(value: &str) -> RecordRkey {
    RecordRkey::new(value).unwrap()
}

pub fn at(seconds: i64) -> UnixSeconds {
    UnixSeconds::new(seconds)
}

fn num(number: u32) -> SubjectNumber {
    SubjectNumber::new(number).expect("Subject is numbered from one")
}

pub fn meta_home() -> CobHome {
    CobHome::from(&KnotId::new("did:web:knot.nel.pet").unwrap())
}

pub fn grant(subject: &str, added_by: &str, seconds: i64) -> Grant {
    Grant {
        subject: acc(subject),
        added_by: acc(added_by),
        created_at: at(seconds),
    }
}

pub fn registration(owner_id: &str, key: &str, repo: &RepoDid, seconds: i64) -> Registration {
    Registration {
        owner: own(owner_id),
        rkey: rkey(key),
        name: RepoName::new(key).unwrap(),
        repo: repo.clone(),
        created_at: at(seconds),
        policy: ContributionPolicy::default(),
    }
}

pub fn named_registration(
    owner_id: &str,
    key: &str,
    display: &str,
    repo: &RepoDid,
    seconds: i64,
) -> Registration {
    Registration {
        owner: own(owner_id),
        rkey: rkey(key),
        name: RepoName::new(display).unwrap(),
        repo: repo.clone(),
        created_at: at(seconds),
        policy: ContributionPolicy::default(),
    }
}

pub struct World {
    _dir: TempDir,
    pub meta_path: PathBuf,
    pub layout: Layout,
    pub signer: K256Signer,
}

impl World {
    pub fn new() -> Self {
        Self::seeded(1)
    }

    pub fn seeded(seed: u64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let meta_path = dir.path().join("meta");
        Repo::create(&meta_path).unwrap();
        let layout = Layout::new(dir.path().join("repos"));
        let signer = K256Signer::generate(&SeededEntropy::new(seed));
        Self {
            _dir: dir,
            meta_path,
            layout,
            signer,
        }
    }

    pub fn index(&self) -> Index {
        Index::new(&self.meta_path, self.layout.clone())
    }

    pub fn index_within(&self, budget: KeyBudget) -> Index {
        Index::with_key_budget(&self.meta_path, self.layout.clone(), budget)
    }

    pub fn on_meta<P: KnotAuthored>(&self, object: CobId, change: &P, t: i64) {
        let meta = Repo::open(&self.meta_path).unwrap();
        CobStore::new(&meta)
            .update(&meta_home(), object, change, &self.signer, at(t))
            .unwrap();
    }

    pub fn on_repo<P: KnotAuthored>(&self, repo: &RepoDid, object: CobId, change: &P, t: i64) {
        let git = self.layout.open(repo).unwrap();
        CobStore::new(&git)
            .update(&CobHome::from(repo), object, change, &self.signer, at(t))
            .unwrap();
    }

    pub fn seed_members(&self) -> CobId {
        let meta = Repo::open(&self.meta_path).unwrap();
        let store = CobStore::new(&meta);
        let created = store
            .create(
                &meta_home(),
                &MembersChange::Add(grant("nel", "nel", 1)),
                &self.signer,
                at(1),
            )
            .unwrap();
        store
            .update(
                &meta_home(),
                created.object,
                &MembersChange::Add(grant("olaren", "nel", 2)),
                &self.signer,
                at(2),
            )
            .unwrap();
        created.object
    }

    pub fn add_member(&self, object: CobId, subject: &str, seconds: i64) {
        let meta = Repo::open(&self.meta_path).unwrap();
        let store = CobStore::new(&meta);
        store
            .update(
                &meta_home(),
                object,
                &MembersChange::Add(grant(subject, "nel", seconds)),
                &self.signer,
                at(seconds),
            )
            .unwrap();
    }

    pub fn seed_registry(&self, repo: &RepoDid) -> CobId {
        let meta = Repo::open(&self.meta_path).unwrap();
        let store = CobStore::new(&meta);
        store
            .create(
                &meta_home(),
                &RegistryChange::Register(registration("nel", "anemone", repo, 1)),
                &self.signer,
                at(1),
            )
            .unwrap()
            .object
    }

    pub fn register_extra(&self, repo: &RepoDid, key: &str, registry: CobId) {
        self.register_owned(repo, key, "nel", registry);
    }

    pub fn register_owned(&self, repo: &RepoDid, key: &str, owner: &str, registry: CobId) {
        let meta = Repo::open(&self.meta_path).unwrap();
        let store = CobStore::new(&meta);
        store
            .update(
                &meta_home(),
                registry,
                &RegistryChange::Register(registration(owner, key, repo, 2)),
                &self.signer,
                at(2),
            )
            .unwrap();
    }

    pub fn seed_collaborator(&self, repo: &RepoDid, subject: &str) -> CobId {
        let git = self.layout.create(repo).unwrap();
        let store = CobStore::new(&git);
        store
            .create(
                &CobHome::from(repo),
                &CollaboratorsChange::Add(grant(subject, "nel", 1)),
                &self.signer,
                at(1),
            )
            .unwrap()
            .object
    }

    pub fn invite_collaborator(&self, repo: &RepoDid, subject: &str) -> CobId {
        let git = self.layout.create(repo).unwrap();
        let store = CobStore::new(&git);
        store
            .create(
                &CobHome::from(repo),
                &CollaboratorsChange::Invite(knot_cobs::Invite(grant(subject, "nel", 1))),
                &self.signer,
                at(1),
            )
            .unwrap()
            .object
    }

    pub fn remove_collaborator(&self, repo: &RepoDid, object: CobId, subject: &str, seconds: i64) {
        let git = self.layout.open(repo).unwrap();
        let store = CobStore::new(&git);
        store
            .update(
                &CobHome::from(repo),
                object,
                &CollaboratorsChange::Remove(Removal {
                    subject: acc(subject),
                }),
                &self.signer,
                at(seconds),
            )
            .unwrap();
    }

    pub fn open_cob<E>(
        &self,
        repo: &RepoDid,
        change: &E::Change,
        record: Record,
        seconds: i64,
    ) -> CobId
    where
        E: Authorize,
        E::Change: ChangePayload + Authored + Clone,
    {
        let git = self
            .layout
            .open(repo)
            .unwrap_or_else(|_| self.layout.create(repo).unwrap());
        let author = change.author().clone();
        let cx = as_author(&author, repo);
        CobStore::new(&git)
            .create_approved::<E>(
                &CobHome::from(repo),
                &Approved::signed_by(
                    &cx,
                    Materialized {
                        change: change.clone(),
                        record,
                    },
                )
                .unwrap(),
                &self.signer,
                at(seconds),
            )
            .unwrap()
            .object
    }

    pub fn append_cob<E>(
        &self,
        repo: &RepoDid,
        object: CobId,
        change: &E::Change,
        record: Record,
        seconds: i64,
    ) where
        E: Authorize + Checkpoint,
        E::State: Serialize + DeserializeOwned,
        E::Change: ChangePayload + Authored + Clone,
    {
        let git = self.layout.open(repo).unwrap();
        let author = change.author().clone();
        let cx = as_author(&author, repo);
        CobStore::new(&git)
            .append_approved::<E>(
                &CobHome::from(repo),
                object,
                &Approved::signed_by(
                    &cx,
                    Materialized {
                        change: change.clone(),
                        record,
                    },
                )
                .unwrap(),
                &self.signer,
                at(seconds),
            )
            .unwrap();
    }

    pub fn open_issue(
        &self,
        repo: &RepoDid,
        change: &IssueChange,
        record: Record,
        seconds: i64,
    ) -> CobId {
        self.open_cob::<IssueCob>(repo, change, record, seconds)
    }

    pub fn append_issue(
        &self,
        repo: &RepoDid,
        object: CobId,
        change: &IssueChange,
        record: Record,
        seconds: i64,
    ) {
        self.append_cob::<IssueCob>(repo, object, change, record, seconds);
    }

    pub fn issue(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        text: &str,
        seconds: i64,
    ) -> CobId {
        self.opened(
            repo,
            key,
            author,
            number,
            None,
            knot_cobs::Issue,
            text,
            seconds,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn transition(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        parent: &RecordAddress,
        state: IssueState,
        seconds: i64,
    ) -> CobId {
        self.opened(
            repo,
            key,
            author,
            number,
            Some(parent),
            Transition { state },
            key,
            seconds,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn opened_as<B: knot_cobs::SocialBody>(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        parent: Option<&RecordAddress>,
        body: B,
        prose: &str,
        seconds: i64,
        role: RepoRole,
    ) -> CobId {
        let (change, record) =
            contribution_of(key, author, number, parent, body, prose, at(seconds));
        let git = self
            .layout
            .open(repo)
            .unwrap_or_else(|_| self.layout.create(repo).unwrap());
        let cx = WriteContext::new(
            author,
            repo,
            ContributionPermission::new(Blocked::No, role, ContributionPolicy::Anyone),
        );
        CobStore::new(&git)
            .create_approved::<knot_cobs::SocialCob<B>>(
                &CobHome::from(repo),
                &Approved::signed_by(
                    &cx,
                    Materialized {
                        change: change.clone(),
                        record: Record::version(record),
                    },
                )
                .unwrap(),
                &self.signer,
                at(seconds),
            )
            .unwrap()
            .object
    }

    #[allow(clippy::too_many_arguments)]
    pub fn label_op(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        parent: &RecordAddress,
        body: knot_cobs::LabelOp,
        seconds: i64,
    ) -> CobId {
        self.opened_as(
            repo,
            key,
            author,
            number,
            Some(parent),
            body,
            key,
            seconds,
            RepoRole::Collaborator,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn opened<B: knot_cobs::SocialBody>(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        parent: Option<&RecordAddress>,
        body: B,
        prose: &str,
        seconds: i64,
    ) -> CobId {
        let (change, record) =
            contribution_of(key, author, number, parent, body, prose, at(seconds));
        self.open_cob::<knot_cobs::SocialCob<B>>(repo, &change, Record::version(record), seconds)
    }

    pub fn erase<B: knot_cobs::SocialBody>(
        &self,
        repo: &RepoDid,
        object: CobId,
        author: &AccountDid,
        from: RecordCid,
        seconds: i64,
    ) {
        self.append_cob::<knot_cobs::SocialCob<B>>(
            repo,
            object,
            &erased(author, from, at(seconds)),
            Record::Tombstone,
            seconds,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn comment(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        parent: &RecordAddress,
        text: &str,
        seconds: i64,
    ) -> CobId {
        self.opened(
            repo,
            key,
            author,
            number,
            Some(parent),
            knot_cobs::Comment {
                subject: RecordCid::new(dag_cbor_cid(b"subject")).unwrap(),
                reply: None,
            },
            text,
            seconds,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn reaction(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        parent: &RecordAddress,
        kind: knot_cobs::ReactionKind,
        seconds: i64,
    ) -> CobId {
        self.opened(
            repo,
            key,
            author,
            number,
            Some(parent),
            knot_cobs::Reaction { kind },
            key,
            seconds,
        )
    }
}

fn as_author<'a>(author: &'a AccountDid, repo: &'a RepoDid) -> WriteContext<'a> {
    WriteContext::new(
        author,
        repo,
        ContributionPermission::new(Blocked::No, RepoRole::Stranger, ContributionPolicy::Anyone),
    )
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NoteBody {
    pub text: String,
}

knot_cobs::social_cob! {
    body = NoteBody,
    change = NoteChange,
    cob = NoteCob,
    collection = "sh.tangled.test.note",
    opening = knot_cobs::Opening::Contribution,
}

macro_rules! addressed {
    ($(
        $collection:ident of $source:expr, $address:ident $(, $name:ident of $change:ty)?
    )+) => {$(
        pub fn $collection() -> RecordCollection {
            $source
        }

        pub fn $address(tid: &RecordRkey) -> RecordAddress {
            RecordAddress::new($collection(), tid.clone())
        }

        $(
            pub fn $name() -> TypeName {
                <$change>::type_name()
            }
        )?
    )+};
}

pub fn issue_at(key: &str) -> RecordAddress {
    issue_address(&tid(key))
}

pub fn state_at(key: &str) -> RecordAddress {
    state_address(&tid(key))
}

pub fn comment_at(key: &str) -> RecordAddress {
    comment_address(&tid(key))
}

addressed! {
    note_collection of NoteCob::collection(), note_address
    issue_collection of knot_record::issue::issue_collection(), issue_address,
        issue_type_name of IssueChange
    state_collection of knot_record::issue::issue_state_collection(), state_address,
        state_type_name of IssueStateChange
    comment_collection of knot_record::comment::comment_collection(), comment_address,
        comment_type_name of knot_cobs::CommentChange
    reaction_collection of knot_record::reaction::reaction_collection(), reaction_address,
        reaction_type_name of knot_cobs::ReactionChange
    label_def_collection of knot_record::label::label_def_collection(),
        label_def_address
    label_op_collection of knot_record::label::label_op_collection(), label_op_address,
        label_op_type_name of knot_cobs::LabelOpChange
}

pub fn note_record(text: &str) -> (RecordBody, RecordCid) {
    let body = RecordBody::new(
        serde_ipld_dagcbor::to_vec(&NoteBody {
            text: text.to_owned(),
        })
        .unwrap(),
    )
    .unwrap();
    let cid = body.cid();
    (body, cid)
}

pub fn contribution<B: knot_cobs::SocialBody>(
    address: RecordAddress,
    author: &AccountDid,
    number: u32,
    parent: Option<RecordAddress>,
    produces: RecordCid,
    body: B,
    seconds: UnixSeconds,
) -> knot_cobs::SocialChange<B> {
    knot_cobs::SocialChange::Open {
        creation: Creation {
            address,
            author: author.clone(),
            number: num(number),
            parent,
            created_at: seconds,
            produces,
        },
        body,
    }
}

pub fn erased<B: knot_cobs::SocialBody>(
    author: &AccountDid,
    from: RecordCid,
    seconds: UnixSeconds,
) -> knot_cobs::SocialChange<B> {
    knot_cobs::SocialChange::Erase {
        erasure: Erasure {
            author: author.clone(),
            from,
            erased_at: seconds,
        },
    }
}

pub fn contribution_of<B: knot_cobs::SocialBody>(
    key: &str,
    author: &AccountDid,
    number: u32,
    parent: Option<&RecordAddress>,
    body: B,
    prose: &str,
    seconds: UnixSeconds,
) -> (knot_cobs::SocialChange<B>, RecordBody) {
    let (bytes, produces) = note_record(prose);
    (
        contribution(
            RecordAddress::new(RecordCollection::new(B::COLLECTION).unwrap(), tid(key)),
            author,
            number,
            parent.cloned(),
            produces,
            body,
            seconds,
        ),
        bytes,
    )
}

pub fn issue_editing(
    author: &AccountDid,
    from: RecordCid,
    text: &str,
    seconds: i64,
) -> IssueChange {
    IssueChange::Edit {
        editing: Editing {
            author: author.clone(),
            from,
            produces: note_record(text).1,
            edited_at: at(seconds),
        },
        body: knot_cobs::Issue,
    }
}
