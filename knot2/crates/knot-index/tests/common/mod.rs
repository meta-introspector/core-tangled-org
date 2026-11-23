#![allow(dead_code)]

use knot_git::Layout;
use knot_index::{Index, KeyBudget};
use knot_record::grant::{GrantCollection, record_body, record_key};
use knot_record::manifest::{MANIFEST_RKEY, ManifestMeta, ManifestRecord, manifest_collection};
use knot_types::{
    AccountDid, KnotId, OwnerDid, RecordAddress, RecordBody, RecordRkey, RepoDid, RepoName,
    RepoRkey, UnixSeconds,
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

pub fn member_record(subject: &AccountDid, granted: bool) -> (RecordAddress, RecordBody) {
    let key = record_key(subject, GrantCollection::Member).unwrap();
    let body = match granted {
        true => record_body(GrantCollection::Member, at(1), None).unwrap(),
        false => RecordBody::tombstone(None),
    };
    (RecordAddress::parse_path(key.as_str()).unwrap(), body)
}

pub struct World {
    _dir: TempDir,
    pub knot: KnotId,
    pub layout: Layout,
}

impl World {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let knot = KnotId::new("did:web:knot.nel.pet").unwrap();
        let layout = Layout::new(dir.path().join("repos"))
            .reserving_meta(&knot)
            .unwrap();
        layout.bootstrap_meta(&knot).unwrap();
        Self {
            _dir: dir,
            knot,
            layout,
        }
    }

    pub fn index(&self) -> Index {
        Index::new(&self.knot, self.layout.clone())
    }

    pub fn index_within(&self, budget: KeyBudget) -> Index {
        Index::with_key_budget(&self.knot, self.layout.clone(), budget)
    }

    pub fn set_members(&self, members: impl IntoIterator<Item = (AccountDid, bool)>) {
        let knot = RepoDid::new(self.knot.as_str()).unwrap();
        self.index()
            .write_records(
                &knot,
                members
                    .into_iter()
                    .map(|(subject, granted)| member_record(&subject, granted)),
            )
            .unwrap();
    }

    pub fn seed_members(&self) {
        self.set_members([(acc("nel"), true), (acc("olaren"), true)]);
    }

    pub fn add_member(&self, subject: &str) {
        self.set_members([(acc(subject), true)]);
    }

    pub fn seed_manifest(&self, repo: &RepoDid, owner: &str, name: &str) {
        if self.layout.open(repo).is_err() {
            self.layout.create(repo).unwrap();
        }
        let body = ManifestRecord::new(
            own(owner),
            RepoName::new(name).unwrap(),
            ManifestMeta::default(),
            at(1),
            acc(owner),
        )
        .unwrap()
        .body()
        .unwrap();
        let address = RecordAddress::new(
            manifest_collection(),
            RecordRkey::new(MANIFEST_RKEY).unwrap(),
        );
        self.index().write_records(repo, [(address, body)]).unwrap();
    }

    pub fn seed_collaborator(&self, repo: &RepoDid, subject: &str) {
        if self.layout.open(repo).is_err() {
            self.layout.create(repo).unwrap();
        }
        self.set_collaborator(repo, subject, true);
    }

    pub fn set_collaborator(&self, repo: &RepoDid, subject: &str, granted: bool) {
        self.index()
            .set_collaborator(repo, &acc(subject), granted)
            .unwrap();
    }
}
