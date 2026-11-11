use std::path::PathBuf;

use knot_git::{
    EntryKind, Identity, Layout, NewCommit, RefUpdate, Repo, StagedAction, StagedChange,
};
use knot_index::Index;
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{AccountDid, AuthorName, Email, KnotId, Oid, RefName, RepoDid, UnixSeconds};
use tempfile::TempDir;

macro_rules! at_least_one {
    ($($name:ident of $value:ty)+) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name($value);

        impl $name {
            pub fn new(value: $value) -> Self {
                Self(value.max(1))
            }

            pub fn get(self) -> $value {
                self.0
            }
        }
    )+};
}

at_least_one! {
    CommitCount of u32
    PathCount of u32
    ChurnCount of u32
    RepoCount of u64
    RefCount of u32
    GrantListCount of u32
}

#[derive(Debug, Clone, Copy)]
pub struct HistorySpec {
    pub commits: CommitCount,
    pub paths: PathCount,
    pub churn: ChurnCount,
}

const CONTENT_BYTES: usize = 128;
const GENESIS_SECONDS: i64 = 1_700_000_000;

fn splitmix(seed: u64) -> u64 {
    let z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

knot_types::scalar_newtype! {
    struct PathIndex(u32);
    struct Revision(u32);
    pub struct RepoIndex(u64);
}

fn blob_content(path_index: PathIndex, revision: Revision) -> Vec<u8> {
    let seed = splitmix(u64::from(path_index.get()) ^ u64::from(revision.get()).rotate_left(32));
    (0..CONTENT_BYTES)
        .scan(seed, |state, _| {
            *state = splitmix(*state);
            Some((*state & 0xff) as u8)
        })
        .collect()
}

fn path_at(path_index: PathIndex) -> knot_types::RepoPath {
    let path_index = path_index.get();
    knot_types::RepoPath::new(format!(
        "src/m{:04}/f{:06}.dat",
        path_index / 256,
        path_index
    ))
    .expect("generated fixture path is well-formed")
}

fn identity(revision: Revision) -> Identity {
    Identity {
        name: AuthorName::new("nel"),
        email: Email::new("nel@oyster.cafe"),
        time: UnixSeconds::new(GENESIS_SECONDS + i64::from(revision.get())),
        offset_seconds: 0,
    }
}

fn put(path_index: PathIndex, revision: Revision) -> StagedChange {
    StagedChange {
        path: path_at(path_index),
        action: StagedAction::Put {
            content: blob_content(path_index, revision),
            kind: EntryKind::Blob,
        },
    }
}

fn churn_indices(revision: Revision, spec: HistorySpec) -> impl Iterator<Item = PathIndex> {
    let span = u64::from(spec.paths.get());
    let base = u64::from(revision.get()).wrapping_mul(u64::from(spec.churn.get()));
    (0..spec.churn.get())
        .map(move |offset| PathIndex::new(((base + u64::from(offset)) % span) as u32))
}

pub struct BuiltHistory {
    _dir: TempDir,
    repo: Repo,
    tip: Oid,
}

impl BuiltHistory {
    pub fn repo(&self) -> &Repo {
        &self.repo
    }
    pub fn tip(&self) -> Oid {
        self.tip
    }
    pub fn tips(&self) -> Vec<Oid> {
        vec![self.tip]
    }
}

pub fn build_history(spec: HistorySpec) -> BuiltHistory {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = Repo::create(dir.path().join("repo.git")).expect("create repo");
    let tip = write_history(&repo, spec);
    BuiltHistory {
        _dir: dir,
        repo,
        tip,
    }
}

pub fn write_history(repo: &Repo, spec: HistorySpec) -> Oid {
    let empty_tree = Oid::from(repo.git().empty_tree().id().detach());

    let genesis_changes: Vec<StagedChange> = (0..spec.paths.get())
        .map(|index| put(PathIndex::new(index), Revision::new(0)))
        .collect();
    let genesis_tree = repo
        .write_staged_tree(empty_tree, &genesis_changes)
        .expect("genesis tree");
    let genesis_commit = repo
        .write_commit(&NewCommit {
            tree: genesis_tree,
            parents: Vec::new(),
            author: identity(Revision::new(0)),
            committer: identity(Revision::new(0)),
            message: "genesis".to_string(),
            extra_headers: Vec::new(),
        })
        .expect("genesis commit");

    let (_, tip) = (1..spec.commits.get())
        .try_fold(
            (genesis_tree, genesis_commit),
            |(prev_tree, prev_commit), revision| -> Result<(Oid, Oid), knot_git::GitError> {
                let revision = Revision::new(revision);
                let changes: Vec<StagedChange> = churn_indices(revision, spec)
                    .map(|index| put(index, revision))
                    .collect();
                let tree = repo.write_staged_tree(prev_tree, &changes)?;
                let commit = repo.write_commit(&NewCommit {
                    tree,
                    parents: vec![prev_commit],
                    author: identity(revision),
                    committer: identity(revision),
                    message: format!("revision {}", revision.get()),
                    extra_headers: Vec::new(),
                })?;
                Ok((tree, commit))
            },
        )
        .expect("commit chain");

    let main = RefName::new("refs/heads/main").expect("main ref name");
    repo.update_ref(&RefUpdate::Create {
        name: main.clone(),
        new: tip,
    })
    .expect("create main");
    repo.set_head(&main.branch_name().expect("main becomes a branch name"))
        .expect("set head");

    tip
}

pub struct BuiltRefs {
    _dir: TempDir,
    repo: Repo,
}

impl BuiltRefs {
    pub fn repo(&self) -> &Repo {
        &self.repo
    }
}

pub fn build_many_refs(count: RefCount) -> BuiltRefs {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = Repo::create(dir.path().join("repo.git")).expect("create repo");
    let tip = write_history(
        &repo,
        HistorySpec {
            commits: CommitCount::new(1),
            paths: PathCount::new(1),
            churn: ChurnCount::new(1),
        },
    );
    (0..count.get()).for_each(|index| {
        let name = RefName::new(format!("refs/heads/branch{index:06}")).expect("ref name");
        repo.update_ref(&RefUpdate::Create { name, new: tip })
            .expect("create ref");
    });
    BuiltRefs { _dir: dir, repo }
}

fn synthetic_account(seed: u64) -> AccountDid {
    AccountDid::new(format!("did:plc:acct{seed:012}")).expect("account did")
}

fn synthetic_repo_did(index: RepoIndex) -> RepoDid {
    RepoDid::new(format!("did:plc:repo{:012}", index.get())).expect("repo did")
}

fn knot() -> KnotId {
    KnotId::new("did:web:knot.nel.pet").expect("knot did")
}

fn layout_with_meta(dir: &TempDir) -> (Layout, PathBuf) {
    let layout = Layout::new(dir.path().join("repos"));
    layout.bootstrap_meta(&knot()).expect("create meta");
    let meta_path = layout.meta_path(&knot()).expect("meta path");
    (layout, meta_path)
}

fn seed_collaborators(
    git: &Repo,
    repo: &RepoDid,
    subjects: impl Iterator<Item = u64>,
    signer: &K256Signer,
) {
    use knot_record::grant::GrantCollection;

    let store = knot_cob2::Store::open(git.git().clone());
    let mut mst = knot_cob2::index::MstIndex::default();
    let did = jacquard_common::types::did::Did::new_owned(repo.as_str()).expect("a repo DID");
    let time = jacquard_common::types::datetime::Datetime::now();
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
        .block_on(async {
            let mut tx = store.begin(&mut mst).await.expect("begin");
            for seed in subjects {
                let subject = synthetic_account(seed);
                let body = knot_record::grant::record_body(
                    GrantCollection::Collaborator,
                    UnixSeconds::new(GENESIS_SECONDS),
                    Some(&synthetic_account(0)),
                )
                .expect("a collaborator record");
                let address = knot_cob2::Address::new(
                    knot_types::Nsid::new_static(knot_record::grant::COLLABORATOR_COLLECTION)
                        .expect("an nsid"),
                    knot_types::Rkey::new_owned(subject.as_str()).expect("a DID rkey"),
                );
                tx.put_bytes(address, None, body.as_bytes()).expect("put");
            }
            tx.commit(
                &did,
                &knot_record::CommitSigner::new(signer),
                |_| {
                    jacquard_common::types::tid::Tid::now(
                        jacquard_common::types::integer::LimitedU32::MIN,
                    )
                },
                &time,
            )
            .await
            .expect("seed collaborators");
        });
}

pub struct BuiltRepos {
    _dir: TempDir,
    layout: Layout,
    dids: Vec<RepoDid>,
}

impl BuiltRepos {
    pub fn index(&self) -> Index {
        Index::new(&knot(), self.layout.clone())
    }
    pub fn dids(&self) -> &[RepoDid] {
        &self.dids
    }
}

pub fn build_repos(repos: RepoCount) -> BuiltRepos {
    let dir = tempfile::tempdir().expect("tempdir");
    let (layout, _) = layout_with_meta(&dir);
    let signer = K256Signer::generate(&SeededEntropy::new(7));

    let dids: Vec<RepoDid> = (0..repos.get())
        .map(|index| synthetic_repo_did(RepoIndex::new(index)))
        .collect();

    dids.iter().enumerate().for_each(|(index, did)| {
        let git = layout.create(did).expect("create repo dir");
        seed_collaborators(&git, did, std::iter::once(index as u64 + 2), &signer);
    });

    BuiltRepos {
        _dir: dir,
        layout,
        dids,
    }
}

pub struct BuiltGrantList {
    _dir: TempDir,
    layout: Layout,
    repo: RepoDid,
}

impl BuiltGrantList {
    pub fn index(&self) -> Index {
        Index::new(&knot(), self.layout.clone())
    }
    pub fn repo(&self) -> &RepoDid {
        &self.repo
    }
}

pub fn build_collaborator_grant_list(collaborators: GrantListCount) -> BuiltGrantList {
    let dir = tempfile::tempdir().expect("tempdir");
    let (layout, _) = layout_with_meta(&dir);
    let repo = synthetic_repo_did(RepoIndex::new(0));
    let signer = K256Signer::generate(&SeededEntropy::new(9));

    let git = layout.create(&repo).expect("create repo dir");
    seed_collaborators(
        &git,
        &repo,
        (0..collaborators.get()).map(|index| u64::from(index) + 2),
        &signer,
    );

    BuiltGrantList {
        _dir: dir,
        layout,
        repo,
    }
}
