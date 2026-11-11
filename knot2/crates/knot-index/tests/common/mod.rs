#![allow(dead_code)]

use knot_git::Layout;
use knot_index::{Index, IndexConfig, KeyBudget, RepoIndexes};
use knot_record::grant::{GrantCollection, record_body, record_key};
use knot_record::manifest::{MANIFEST_RKEY, ManifestMeta, ManifestRecord, manifest_collection};
use knot_types::{
    AccountDid, KnotId, OwnerDid, RecordAddress, RecordBody, RecordRkey, RepoDid, RepoName,
    RepoRkey, UnixSeconds, Visibility,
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

    pub fn repo_indexes(&self) -> RepoIndexes {
        self.index().split_repo_indexes().1
    }

    pub fn index_with(&self, config: IndexConfig) -> Index {
        Index::with_config(&self.knot, self.layout.clone(), config)
    }

    pub fn index_within(&self, key_budget: KeyBudget) -> Index {
        self.index_with(IndexConfig {
            key_budget,
            ..IndexConfig::default()
        })
    }

    pub fn set_members(&self, members: impl IntoIterator<Item = (AccountDid, bool)>) {
        let knot = RepoDid::new(self.knot.as_str()).unwrap();
        self.repo_indexes()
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
        self.seed_manifest_with(repo, owner, name, ManifestMeta::default());
    }

    pub fn seed_manifest_with(&self, repo: &RepoDid, owner: &str, name: &str, meta: ManifestMeta) {
        if self.layout.open(repo).is_err() {
            self.layout.create(repo).unwrap();
        }
        let body = ManifestRecord::new(
            own(owner),
            RepoName::new(name).unwrap(),
            meta,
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
        self.repo_indexes()
            .write_records(repo, [(address, body)])
            .unwrap();
    }

    pub fn seed_collaborator(&self, repo: &RepoDid, subject: &str) {
        if self.layout.open(repo).is_err() {
            self.layout.create(repo).unwrap();
        }
        self.set_collaborator(repo, subject, true);
    }

    pub fn set_collaborator(&self, repo: &RepoDid, subject: &str, granted: bool) {
        self.repo_indexes()
            .set_collaborator(repo, &acc(subject), granted)
            .unwrap();
    }

    pub fn seed_private_manifest(&self, repo: &RepoDid, owner: &str, name: &str) {
        self.seed_manifest_with(
            repo,
            owner,
            name,
            ManifestMeta {
                visibility: Some(Visibility::Private),
                ..ManifestMeta::default()
            },
        );
    }

    pub fn drop_manifest(&self, repo: &RepoDid) {
        let address = RecordAddress::new(
            manifest_collection(),
            RecordRkey::new(MANIFEST_RKEY).unwrap(),
        );
        self.repo_indexes().delete_record(repo, &address).unwrap();
    }

    pub fn set_blocked(&self, subject: &str, granted: bool) {
        let knot = RepoDid::new(self.knot.as_str()).unwrap();
        self.repo_indexes()
            .set_grant(&knot, GrantCollection::Block, &acc(subject), granted)
            .unwrap();
    }

    pub fn write(&self, repo: &RepoDid, address: RecordAddress, body: RecordBody) {
        if self.layout.open(repo).is_err() {
            self.layout.create(repo).unwrap();
        }
        self.repo_indexes()
            .write_records(repo, [(address, body)])
            .unwrap();
    }

    pub fn allow_indexer(
        &self,
        repo: &RepoDid,
        editor: &str,
        entry: Entry<'_>,
        seconds: i64,
    ) -> RecordBody {
        let body = allow_body(&acc(editor), entry, seconds);
        self.write(repo, allow_address(entry.did), body.clone());
        body
    }

    pub fn disallow_indexer(&self, repo: &RepoDid, editor: &str, did: &str) {
        self.write(
            repo,
            allow_address(did),
            RecordBody::tombstone(Some(&acc(editor))),
        );
    }

    pub fn block_indexers(
        &self,
        repo: &RepoDid,
        owner: &str,
        blocked: &[&str],
        seconds: i64,
    ) -> RecordBody {
        let body = blocks_body(&acc(owner), blocked, seconds);
        let address = RecordAddress::new(
            knot_record::indexers::blocks_collection(),
            RecordRkey::new(knot_record::indexers::BLOCKS_RKEY).unwrap(),
        );
        self.write(repo, address, body.clone());
        body
    }

    pub fn list_indexers(
        &self,
        repo: &RepoDid,
        owner: &str,
        indexers: &[(&str, &[&str])],
        seconds: i64,
    ) -> RecordBody {
        for (did, lxm) in indexers {
            let entry = Entry {
                did,
                lxm,
                ttl: None,
            };
            self.allow_indexer(repo, owner, entry, seconds);
        }
        self.block_indexers(repo, owner, &[], seconds)
    }

    pub fn break_record(&self, repo: &RepoDid, body: &RecordBody) {
        let git = self.layout.open(repo).unwrap();
        let blob = git.git().write_blob(body.as_bytes()).unwrap().detach();
        let hex = blob.to_hex().to_string();
        std::fs::remove_file(
            git.git()
                .common_dir()
                .join("objects")
                .join(&hex[..2])
                .join(&hex[2..]),
        )
        .unwrap();
    }

    pub fn mend_record(&self, repo: &RepoDid, body: &RecordBody) {
        let git = self.layout.open(repo).unwrap();
        git.git().write_blob(body.as_bytes()).unwrap();
    }
}

#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub did: &'a str,
    pub lxm: &'a [&'a str],
    pub ttl: Option<u64>,
}

fn allow_address(did: &str) -> RecordAddress {
    RecordAddress::new(
        knot_record::indexers::allow_collection(),
        knot_record::indexers::allow_rkey(&knot_types::ServiceDid::new(did).unwrap()).unwrap(),
    )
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
