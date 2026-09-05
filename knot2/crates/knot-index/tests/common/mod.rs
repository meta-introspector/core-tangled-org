#![allow(dead_code)]

use std::path::PathBuf;

use knot_cob::{
    Approved, Authored, ChangePayload, CobHome, CobId, CobStore, KnotAuthored, Materialized,
    Record, WriteContext,
};
use knot_cobs::{
    CollaboratorsChange, Creation, Editing, Erasure, Grant, MembersChange, Registration,
    RegistryChange, Removal,
};
use knot_git::{Layout, Repo};
use knot_index::{Index, KeyBudget};
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{
    AccountDid, Blocked, ContributionPermission, ContributionPolicy, KnotId, OwnerDid,
    RecordAddress, RecordBody, RecordCid, RecordCollection, RecordRkey, RepoDid, RepoName,
    RepoRkey, RepoRole, SubjectNumber, UnixSeconds,
};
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

pub fn at(seconds: i64) -> UnixSeconds {
    UnixSeconds::new(seconds)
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
        policy: knot_types::ContributionPolicy::default(),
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
        policy: knot_types::ContributionPolicy::default(),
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

    pub fn open_social(
        &self,
        repo: &RepoDid,
        change: &NoteChange,
        body: RecordBody,
        seconds: i64,
    ) -> CobId {
        self.open_social_with(repo, change, Record::version(body), seconds)
    }

    pub fn open_social_with(
        &self,
        repo: &RepoDid,
        change: &NoteChange,
        record: Record,
        seconds: i64,
    ) -> CobId {
        let git = self
            .layout
            .open(repo)
            .unwrap_or_else(|_| self.layout.create(repo).unwrap());
        let author = change.author().clone();
        let cx = as_author(&author, repo);
        CobStore::new(&git)
            .create_approved::<NoteCob>(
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

    pub fn append_social(
        &self,
        repo: &RepoDid,
        object: CobId,
        change: &NoteChange,
        record: Record,
        seconds: i64,
    ) {
        let git = self.layout.open(repo).unwrap();
        let author = change.author().clone();
        let cx = as_author(&author, repo);
        CobStore::new(&git)
            .append_approved::<NoteCob>(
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
}

pub fn note_collection() -> RecordCollection {
    NoteCob::collection()
}

pub fn note_address(tid: &str) -> RecordAddress {
    RecordAddress::new(note_collection(), RecordRkey::new(tid).unwrap())
}

pub fn note_type_name() -> knot_types::TypeName {
    NoteChange::type_name()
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

pub fn opening(
    tid: &str,
    author: &str,
    number: u32,
    parent: Option<RecordAddress>,
    text: &str,
    seconds: i64,
) -> (NoteChange, RecordBody) {
    let (bytes, produces) = note_record(text);
    (
        NoteChange::Open {
            creation: Creation {
                address: note_address(tid),
                author: acc(author),
                number: SubjectNumber::new(number).expect("Subject is numbered from one"),
                parent,
                created_at: at(seconds),
                produces,
            },
            body: NoteBody {
                text: text.to_owned(),
            },
        },
        bytes,
    )
}
pub fn editing(
    author: &str,
    from: RecordCid,
    text: &str,
    seconds: i64,
) -> (NoteChange, RecordBody) {
    let (bytes, produces) = note_record(text);
    (
        NoteChange::Edit {
            editing: Editing {
                author: acc(author),
                from,
                produces,
                edited_at: at(seconds),
            },
            body: NoteBody {
                text: text.to_owned(),
            },
        },
        bytes,
    )
}

pub fn erasing(author: &str, from: RecordCid, seconds: i64) -> NoteChange {
    NoteChange::Erase {
        erasure: Erasure {
            author: acc(author),
            from,
            erased_at: at(seconds),
        },
    }
}
