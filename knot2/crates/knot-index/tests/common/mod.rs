#![allow(dead_code)]

use std::path::PathBuf;

use knot_cob::{
    Approved, Authored, Authorize, ChangePayload, Checkpoint, CobHome, CobStore, KnotAuthored,
    Materialized, Record, WriteContext,
};
use knot_cobs::{
    CollaboratorsChange, Creation, Editing, Erasure, Grant, MembersChange, Registration,
    RegistryChange, Removal, TicketChange, TicketCob,
};
use knot_git::{Layout, Repo};
use knot_index::{Index, IndexConfig, KeyBudget, SocialIndex};
use knot_record::comment::CommentRef;
use knot_record::pull::PatchRecord;
use knot_record::reaction::ReactionRecord;
use knot_record::ticket::TicketState;
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{
    AccountDid, Blocked, CobId, ContributionPermission, ContributionPolicy, KnotId, LabelKey, Oid,
    OwnerDid, RecordAddress, RecordBody, RecordCid, RecordCollection, RecordRkey, RepoDid,
    RepoName, RepoRkey, RepoRole, SubjectNumber, TypeName, UnixSeconds, Visibility, dag_cbor_cid,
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

pub fn label_set(keys: &[&str]) -> Vec<LabelKey> {
    keys.iter()
        .map(|key| LabelKey::new(*key).unwrap())
        .collect()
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
    Registration::new(
        own(owner_id),
        rkey(key),
        RepoName::new(key).unwrap(),
        repo.clone(),
        at(seconds),
        ContributionPolicy::default(),
        Visibility::default(),
        None,
    )
}

pub fn registration_with_name(
    owner_id: &str,
    key: &str,
    display: &str,
    repo: &RepoDid,
    seconds: i64,
) -> Registration {
    Registration::new(
        own(owner_id),
        rkey(key),
        RepoName::new(display).unwrap(),
        repo.clone(),
        at(seconds),
        ContributionPolicy::default(),
        Visibility::default(),
        None,
    )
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

    pub fn social(&self) -> SocialIndex {
        self.index().split_social().1
    }

    pub fn index_with(&self, config: IndexConfig) -> Index {
        Index::with_config(&self.meta_path, self.layout.clone(), config)
    }

    pub fn index_within(&self, key_budget: KeyBudget) -> Index {
        self.index_with(IndexConfig {
            key_budget,
            ..IndexConfig::default()
        })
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
        let git = self
            .layout
            .open(repo)
            .unwrap_or_else(|_| self.layout.create(repo).unwrap());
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

    // a collaborator's write, which the owner's updates replace
    pub fn allow_indexer(
        &self,
        repo: &RepoDid,
        editor: &str,
        entry: Entry<'_>,
        number: u32,
        seconds: i64,
    ) -> (CobId, RecordCid) {
        let editor = acc(editor);
        let body = allow_body(&editor, entry, seconds);
        let produces = body.cid();
        let did = knot_types::ServiceDid::new(entry.did).unwrap();
        let change: knot_cobs::IndexerAllowChange = contribution(
            RecordAddress::new(
                knot_record::indexers::allow_collection(),
                knot_record::indexers::allow_rkey(&did).unwrap(),
            ),
            &editor,
            number,
            None,
            produces,
            knot_cobs::IndexerAllow,
            at(seconds),
        );
        (
            self.open_cob::<knot_cobs::IndexerAllowCob>(
                repo,
                &change,
                Record::version(body),
                seconds,
            ),
            produces,
        )
    }

    pub fn reallow_indexer(
        &self,
        repo: &RepoDid,
        object: CobId,
        editor: &str,
        from: RecordCid,
        entry: Entry<'_>,
        seconds: i64,
    ) -> RecordCid {
        let editor = acc(editor);
        let body = allow_body(&editor, entry, seconds);
        let produces = body.cid();
        let change: knot_cobs::IndexerAllowChange = knot_cobs::SocialChange::Edit {
            editing: Editing {
                author: editor.clone(),
                from,
                produces,
                edited_at: at(seconds),
            },
            body: knot_cobs::IndexerAllow,
        };
        let git = self.layout.open(repo).unwrap();
        let cx = as_owner(&editor, repo);
        CobStore::new(&git)
            .append_approved::<knot_cobs::IndexerAllowCob>(
                &CobHome::from(repo),
                object,
                &Approved::signed_by(
                    &cx,
                    Materialized {
                        change,
                        record: Record::version(body),
                    },
                )
                .unwrap(),
                &self.signer,
                at(seconds),
            )
            .unwrap();
        produces
    }

    pub fn disallow_indexer(
        &self,
        repo: &RepoDid,
        object: CobId,
        editor: &str,
        from: RecordCid,
        seconds: i64,
    ) {
        let editor = acc(editor);
        let change: knot_cobs::IndexerAllowChange = erased(&editor, from, at(seconds));
        let git = self.layout.open(repo).unwrap();
        let cx = as_owner(&editor, repo);
        CobStore::new(&git)
            .append_approved::<knot_cobs::IndexerAllowCob>(
                &CobHome::from(repo),
                object,
                &Approved::signed_by(
                    &cx,
                    Materialized {
                        change,
                        record: Record::Tombstone,
                    },
                )
                .unwrap(),
                &self.signer,
                at(seconds),
            )
            .unwrap();
    }

    pub fn block_indexers(
        &self,
        repo: &RepoDid,
        owner: &str,
        blocked: &[&str],
        seconds: i64,
    ) -> (CobId, RecordCid) {
        let owner = acc(owner);
        let body = blocks_body(&owner, blocked, seconds);
        let produces = body.cid();
        let change: knot_cobs::IndexerBlocksChange = contribution(
            RecordAddress::new(
                knot_record::indexers::blocks_collection(),
                RecordRkey::new(knot_record::indexers::BLOCKS_RKEY).unwrap(),
            ),
            &owner,
            1,
            None,
            produces,
            knot_cobs::IndexerBlocks,
            at(seconds),
        );
        let git = self
            .layout
            .open(repo)
            .unwrap_or_else(|_| self.layout.create(repo).unwrap());
        let cx = as_owner(&owner, repo);
        let object = CobStore::new(&git)
            .create_approved::<knot_cobs::IndexerBlocksCob>(
                &CobHome::from(repo),
                &Approved::signed_by(
                    &cx,
                    Materialized {
                        change,
                        record: Record::version(body),
                    },
                )
                .unwrap(),
                &self.signer,
                at(seconds),
            )
            .unwrap()
            .object;
        (object, produces)
    }

    pub fn reblock_indexers(
        &self,
        repo: &RepoDid,
        object: CobId,
        owner: &str,
        from: RecordCid,
        blocked: &[&str],
        seconds: i64,
    ) -> RecordCid {
        let owner = acc(owner);
        let body = blocks_body(&owner, blocked, seconds);
        let produces = body.cid();
        let change: knot_cobs::IndexerBlocksChange = knot_cobs::SocialChange::Edit {
            editing: Editing {
                author: owner.clone(),
                from,
                produces,
                edited_at: at(seconds),
            },
            body: knot_cobs::IndexerBlocks,
        };
        let git = self.layout.open(repo).unwrap();
        let cx = as_owner(&owner, repo);
        CobStore::new(&git)
            .append_approved::<knot_cobs::IndexerBlocksCob>(
                &CobHome::from(repo),
                object,
                &Approved::signed_by(
                    &cx,
                    Materialized {
                        change,
                        record: Record::version(body),
                    },
                )
                .unwrap(),
                &self.signer,
                at(seconds),
            )
            .unwrap();
        produces
    }

    // what createRepo writes: empty blocks and the owner's entry for each default. returns the blocks
    pub fn list_indexers(
        &self,
        repo: &RepoDid,
        owner: &str,
        indexers: &[(&str, &[&str])],
        seconds: i64,
    ) -> (CobId, RecordCid) {
        for (number, (did, lxm)) in indexers.iter().enumerate() {
            let entry = Entry {
                did,
                lxm,
                ttl: None,
            };
            self.allow_indexer(repo, owner, entry, number as u32 + 1, seconds);
        }
        self.block_indexers(repo, owner, &[], seconds)
    }

    pub fn open_ticket(
        &self,
        repo: &RepoDid,
        change: &TicketChange,
        record: Record,
        seconds: i64,
    ) -> CobId {
        self.open_cob::<TicketCob>(repo, change, record, seconds)
    }

    pub fn append_ticket(
        &self,
        repo: &RepoDid,
        object: CobId,
        change: &TicketChange,
        record: Record,
        seconds: i64,
    ) {
        self.append_cob::<TicketCob>(repo, object, change, record, seconds);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn edit_ticket(
        &self,
        repo: &RepoDid,
        object: CobId,
        author: &AccountDid,
        from: RecordCid,
        text: &str,
        tangled_labels: Option<Vec<LabelKey>>,
        seconds: i64,
    ) {
        let (record, _) = note_record(text);
        self.append_ticket(
            repo,
            object,
            &ticket_editing(author, from, text, tangled_labels, seconds),
            Record::version(record),
            seconds,
        );
    }

    pub fn ticket(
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
            knot_cobs::Ticket {
                state: TicketState::Open,
                tangled_labels: None,
                assignees: None,
            },
            text,
            seconds,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn labeled_ticket(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        labels: Vec<LabelKey>,
        text: &str,
        seconds: i64,
    ) -> CobId {
        self.opened(
            repo,
            key,
            author,
            number,
            None,
            knot_cobs::Ticket {
                state: TicketState::Open,
                tangled_labels: Some(labels),
                assignees: None,
            },
            text,
            seconds,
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
        kind: knot_record::reaction::ReactionKind,
        seconds: i64,
    ) -> CobId {
        let subject = CommentRef::new(
            parent.clone(),
            RecordCid::new(dag_cbor_cid(b"subject")).unwrap(),
        );
        let bytes = ReactionRecord::new(
            repo.clone(),
            subject.clone(),
            kind,
            at(seconds),
            author.clone(),
        )
        .unwrap()
        .body()
        .unwrap();
        let change = contribution(
            reaction_address(&tid(key)),
            author,
            number,
            Some(parent.clone()),
            bytes.cid(),
            knot_cobs::Reaction {
                subject: subject.cid(),
                kind,
            },
            at(seconds),
        );
        self.open_cob::<knot_cobs::ReactionCob>(repo, &change, Record::version(bytes), seconds)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn patch(
        &self,
        repo: &RepoDid,
        key: &str,
        author: &AccountDid,
        number: u32,
        parent: &RecordAddress,
        seconds: i64,
    ) -> CobId {
        let record = PatchRecord::new(
            parent.rkey().clone(),
            knot_git::CommitRange {
                base: Oid::from_hex(&"1".repeat(40)).unwrap(),
                head: Oid::from_hex(&"2".repeat(40)).unwrap(),
            },
            None,
            at(seconds),
            author.clone(),
        )
        .unwrap()
        .body()
        .unwrap();
        let change = contribution(
            patch_address(&tid(key)),
            author,
            number,
            Some(parent.clone()),
            record.cid(),
            knot_cobs::Patch,
            at(seconds),
        );
        self.open_cob::<knot_cobs::PatchCob>(repo, &change, Record::version(record), seconds)
    }
}

#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub did: &'a str,
    pub lxm: &'a [&'a str],
    pub ttl: Option<u64>,
}

fn allow_body(editor: &AccountDid, entry: Entry<'_>, seconds: i64) -> RecordBody {
    let indexer = knot_types::Indexer::new(
        knot_types::ServiceDid::new(entry.did).unwrap(),
        entry
            .lxm
            .iter()
            .map(|method| knot_types::Nsid::new_owned(*method).unwrap())
            .collect(),
    )
    .unwrap()
    .with_ttl(entry.ttl.map(std::time::Duration::from_secs));
    knot_record::indexers::AllowRecord::new(&indexer, at(seconds), editor.clone())
        .unwrap()
        .body()
        .unwrap()
}

fn blocks_body(owner: &AccountDid, blocked: &[&str], seconds: i64) -> RecordBody {
    let blocked = blocked
        .iter()
        .map(|did| knot_types::ServiceDid::new(*did).unwrap())
        .collect();
    knot_record::indexers::BlocksRecord::new(blocked, at(seconds), owner.clone())
        .unwrap()
        .body()
        .unwrap()
}

fn as_owner<'a>(owner: &'a AccountDid, repo: &'a RepoDid) -> WriteContext<'a> {
    WriteContext::new(
        owner,
        repo,
        ContributionPermission::new(
            Blocked::No,
            RepoRole::Owner,
            ContributionPolicy::Collaborators,
        ),
    )
}

fn as_author<'a>(author: &'a AccountDid, repo: &'a RepoDid) -> WriteContext<'a> {
    WriteContext::new(
        author,
        repo,
        ContributionPermission::new(
            Blocked::No,
            RepoRole::Collaborator,
            ContributionPolicy::Anyone,
        ),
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
    collection = "org.tangled.test.note",
    opening = knot_cobs::Opening::Contribution,
    stored = note_stored,
}

fn note_stored(_: &knot_types::RecordBody) -> Result<NoteBody, String> {
    Ok(NoteBody {
        text: String::new(),
    })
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

pub fn ticket_at(key: &str) -> RecordAddress {
    ticket_address(&tid(key))
}

pub fn comment_at(key: &str) -> RecordAddress {
    comment_address(&tid(key))
}

pub fn patch_at(key: &str) -> RecordAddress {
    patch_address(&tid(key))
}

addressed! {
    note_collection of NoteCob::collection(), note_address
    ticket_collection of knot_record::ticket::ticket_collection(), ticket_address,
        ticket_type_name of TicketChange
    comment_collection of knot_record::comment::comment_collection(), comment_address,
        comment_type_name of knot_cobs::CommentChange
    reaction_collection of knot_record::reaction::reaction_collection(), reaction_address
    label_def_collection of knot_record::label::label_def_collection(),
        label_def_address
    patch_collection of knot_record::pull::patch_collection(), patch_address,
        patch_type_name of knot_cobs::PatchChange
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

pub fn ticket_editing(
    author: &AccountDid,
    from: RecordCid,
    text: &str,
    tangled_labels: Option<Vec<LabelKey>>,
    seconds: i64,
) -> TicketChange {
    TicketChange::Edit {
        editing: Editing {
            author: author.clone(),
            from,
            produces: note_record(text).1,
            edited_at: at(seconds),
        },
        body: knot_cobs::Ticket {
            state: TicketState::Open,
            tangled_labels,
            assignees: None,
        },
    }
}
