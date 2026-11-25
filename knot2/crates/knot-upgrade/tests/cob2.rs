use std::collections::BTreeMap;
use std::sync::Arc;

use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::tid::Ticker;
use knot_cob::{Approved, CobHome, CobStore, Materialized, Record, WriteContext};
use knot_cob2::{Address, Store};
use knot_git::{Layout, Repo};
use knot_record::chain;
use knot_record::git_refs::{self, GIT_REFS_COLLECTION, RefsRecord};
use knot_record::grant::GrantCollection;
use knot_record::manifest::{MANIFEST_COLLECTION, MANIFEST_RKEY, ManifestMeta, ManifestRecord};
use knot_record::ticket::{TICKET_COLLECTION, TicketState};
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{
    AccountDid, Blocked, BranchName, CobId, ContributionPermission, ContributionPolicy, MstKey,
    Oid, OwnerDid, RecordAddress, RecordBody, RecordCid, RecordCollection, RecordRkey, RefName,
    RepoDid, RepoName, RepoRkey, RepoRole, SubjectNumber, UnixSeconds,
};
use knot_upgrade::cob2::Cob2;
use knot_upgrade::cob2::legacy::{
    CollaboratorsChange, Creation, Editing, Erasure, Grant, Registration, RegistryChange, Removal,
    Ticket, TicketChange, TicketCob,
};
use knot_upgrade::{Summary, Target};
use tokio_util::sync::CancellationToken;

struct World {
    _dir: tempfile::TempDir,
    git: Repo,
    meta: Repo,
    did: RepoDid,
    home: CobHome,
    key: K256Signer,
    author: AccountDid,
    live: BTreeMap<MstKey, RecordBody>,
}

fn account(name: &str) -> AccountDid {
    AccountDid::new(format!("did:plc:{name}")).unwrap()
}

fn at(seconds: i64) -> UnixSeconds {
    UnixSeconds::new(seconds)
}

fn ticket_address(rkey: &str) -> RecordAddress {
    RecordAddress::new(
        RecordCollection::new(TICKET_COLLECTION).unwrap(),
        RecordRkey::new(rkey).unwrap(),
    )
}

fn ticket_record(title: &str) -> RecordBody {
    RecordBody::new(
        serde_ipld_dagcbor::to_vec(&BTreeMap::from([
            ("$type", TICKET_COLLECTION),
            ("state", "open"),
            ("title", title),
        ]))
        .unwrap(),
    )
    .unwrap()
}

fn ticket_body() -> Ticket {
    Ticket {
        state: TicketState::Open,
        tangled_labels: None,
        assignees: None,
    }
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let did = RepoDid::new("did:plc:squid").unwrap();
        let layout = Layout::new(dir.path());
        let git = layout.create(&did).unwrap();
        let meta = layout
            .create(&RepoDid::new("did:plc:knot").unwrap())
            .unwrap();
        Self {
            _dir: dir,
            git,
            meta,
            home: CobHome::from(&did),
            did,
            key: K256Signer::generate(&SeededEntropy::new(7)),
            author: account("nel"),
            live: BTreeMap::new(),
        }
    }

    fn write(&self, object: Option<CobId>, change: Materialized<TicketChange>, when: i64) -> CobId {
        let context = WriteContext::new(
            &self.author,
            &self.did,
            ContributionPermission::new(Blocked::No, RepoRole::Owner, ContributionPolicy::Anyone),
        );
        let change = Approved::signed_by(&context, change).unwrap();
        let store = CobStore::new(&self.git);
        match object {
            None => {
                store
                    .create_approved::<TicketCob>(&self.home, &change, &self.key, at(when))
                    .unwrap()
                    .object
            }
            Some(object) => {
                store
                    .append_approved::<TicketCob>(&self.home, object, &change, &self.key, at(when))
                    .unwrap();
                object
            }
        }
    }

    fn open(&mut self, rkey: &str, number: u32, title: &str, when: i64) -> (CobId, RecordCid) {
        let body = ticket_record(title);
        let produces = body.cid();
        let object = self.write(
            None,
            Materialized {
                change: TicketChange::Open {
                    creation: Creation {
                        address: ticket_address(rkey),
                        author: self.author.clone(),
                        number: SubjectNumber::new(number).unwrap(),
                        parent: None,
                        created_at: at(when),
                        produces,
                    },
                    body: ticket_body(),
                },
                record: Record::version(body.clone()),
            },
            when,
        );
        self.live.insert(ticket_address(rkey).mst_key(), body);
        (object, produces)
    }

    fn edit(
        &mut self,
        object: CobId,
        rkey: &str,
        from: RecordCid,
        title: &str,
        when: i64,
    ) -> RecordCid {
        let body = ticket_record(title);
        let produces = body.cid();
        self.write(
            Some(object),
            Materialized {
                change: TicketChange::Edit {
                    editing: Editing {
                        author: self.author.clone(),
                        from,
                        produces,
                        edited_at: at(when),
                    },
                    body: ticket_body(),
                },
                record: Record::version(body.clone()),
            },
            when,
        );
        self.live.insert(ticket_address(rkey).mst_key(), body);
        produces
    }

    fn erase(&mut self, object: CobId, rkey: &str, from: RecordCid, when: i64) {
        self.write(
            Some(object),
            Materialized {
                change: TicketChange::Erase {
                    erasure: Erasure {
                        author: self.author.clone(),
                        from,
                        erased_at: at(when),
                    },
                },
                record: Record::Tombstone,
            },
            when,
        );
        self.live.remove(&ticket_address(rkey).mst_key());
    }

    fn collaborators(&mut self, changes: &[(CollaboratorsChange, i64)]) {
        let store = CobStore::new(&self.git);
        let (first, when) = &changes[0];
        let object = store
            .create(&self.home, first, &self.key, at(*when))
            .unwrap()
            .object;
        for (change, when) in &changes[1..] {
            store
                .update(&self.home, object, change, &self.key, at(*when))
                .unwrap();
        }
        let mut granted: BTreeMap<AccountDid, UnixSeconds> = BTreeMap::new();
        for (change, _) in changes {
            match change {
                CollaboratorsChange::Add(grant) => {
                    granted.insert(grant.subject.clone(), grant.created_at);
                }
                CollaboratorsChange::Remove(removal) => {
                    granted.remove(&removal.subject);
                }
                _ => {}
            }
        }
        self.live.extend(knot_record::grant::bodies(
            granted
                .iter()
                .map(|(subject, created_at)| (subject, *created_at)),
            GrantCollection::Collaborator,
        ));
    }

    fn settle_old_chain(&self) {
        let collections = [
            RecordCollection::new(TICKET_COLLECTION).unwrap(),
            GrantCollection::Collaborator.records(),
            RecordCollection::new(GIT_REFS_COLLECTION).unwrap(),
        ];
        tokio::task::block_in_place(|| {
            futures::executor::block_on(chain::settle(
                &self.git,
                &self.did,
                &collections,
                &chain::in_tree(self.live.clone()),
                &self.key,
                &mut Ticker::new(),
                at(0),
            ))
        })
        .unwrap();
    }

    async fn warm_up(&self) -> Summary {
        knot_upgrade::warm_up(
            Arc::new(Cob2::new(
                K256Signer::generate(&SeededEntropy::new(9)),
                self.meta.path().to_path_buf(),
            )),
            vec![Target {
                did: self.did.clone(),
                git_dir: self.git.path().to_path_buf(),
            }],
            1,
            &CancellationToken::new(),
            true,
        )
        .await
    }

    fn target(&self, git: &Repo) -> Target {
        Target {
            did: RepoDid::new(if git.path() == self.meta.path() {
                "did:plc:knot"
            } else {
                self.did.as_str()
            })
            .unwrap(),
            git_dir: git.path().to_path_buf(),
        }
    }

    async fn startup(&self) -> Result<Option<knot_types::UnixMicros>, knot_upgrade::Failure> {
        knot_upgrade::startup(
            Arc::new(Cob2::new(
                K256Signer::generate(&SeededEntropy::new(9)),
                self.meta.path().to_path_buf(),
            )),
            vec![self.target(&self.git)],
            self.target(&self.meta),
            1,
        )
        .await
    }

    fn refs_only(&mut self) {
        let refs = RefsRecord::new(BranchName::new("main").unwrap(), Vec::new())
            .body()
            .unwrap();
        self.live.insert(git_refs::self_address().mst_key(), refs);
        self.settle_old_chain();
    }

    fn register(&self, registration: &Registration) {
        CobStore::new(&self.meta)
            .create(
                &CobHome::from(&RepoDid::new("did:plc:knot").unwrap()),
                &RegistryChange::Register(registration.clone()),
                &self.key,
                registration.created_at,
            )
            .unwrap();
    }

    fn manifests(&self) -> Vec<RecordCid> {
        let address = Address::new(
            Nsid::new_static(MANIFEST_COLLECTION).unwrap(),
            Rkey::new_static(MANIFEST_RKEY).unwrap(),
        );
        self.store()
            .list_record_versions(&address)
            .unwrap()
            .into_iter()
            .map(|version| {
                RecordBody::new(self.git.read_blob(version.blob.into()).unwrap())
                    .unwrap()
                    .cid()
            })
            .collect()
    }

    fn find(&self, name: &str) -> Option<Oid> {
        self.git.find_ref(&RefName::new(name).unwrap()).unwrap()
    }

    fn marked(&self) -> bool {
        self.meta.path().join("tangled.migrate.cob2.done").exists()
    }

    fn store(&self) -> Store {
        Store::open(self.git.git().clone())
    }

    fn versions(&self, rkey: &str) -> Vec<Option<String>> {
        let store = self.store();
        let address = Address::new(
            Nsid::new_static(TICKET_COLLECTION).unwrap(),
            Rkey::new_owned(rkey).unwrap(),
        );
        store
            .list_record_versions(&address)
            .unwrap()
            .into_iter()
            .rev()
            .map(|version| {
                let record =
                    RecordBody::new(self.git.read_blob(version.blob.into()).unwrap()).unwrap();
                (!record.is_tombstone()).then(|| version.cid.to_string())
            })
            .collect()
    }

    fn tip(&self) -> Oid {
        self.store().tip().unwrap().unwrap().into()
    }

    fn sidecar(&self) -> Vec<u8> {
        std::fs::read(self.git.path().join("tangled.migrate.cob2.json")).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn warm_up_rebuilds_every_version_and_catches_up() {
    let mut world = World::new();
    let (kelp, v1) = world.open("3lubrptx57d22", 1, "kelp", 1);
    let v2 = world.edit(kelp, "3lubrptx57d22", v1, "kelp, kept", 2);
    let (drift, drifted) = world.open("3lubrptx57d23", 2, "drift", 3);
    world.erase(drift, "3lubrptx57d23", drifted, 4);
    let grant = |subject: &str, when: i64| {
        CollaboratorsChange::Add(Grant {
            subject: account(subject),
            added_by: account("nel"),
            created_at: at(when),
        })
    };
    world.collaborators(&[
        (grant("passerby", 5), 5),
        (
            CollaboratorsChange::Remove(Removal {
                subject: account("passerby"),
            }),
            6,
        ),
        (grant("stranger", 7), 7),
    ]);
    world.settle_old_chain();

    let summary = world.warm_up().await;
    assert_eq!((summary.warm, summary.failed), (1, 0), "{summary:?}");
    assert_eq!(
        world.versions("3lubrptx57d22"),
        [Some(v1.to_string()), Some(v2.to_string())]
    );
    assert_eq!(
        world.versions("3lubrptx57d23"),
        [Some(drifted.to_string()), None]
    );

    let before = world.tip();
    let v3 = world.edit(kelp, "3lubrptx57d22", v2, "kelp, again", 8);
    world.settle_old_chain();
    let summary = world.warm_up().await;
    assert_eq!((summary.warm, summary.failed), (1, 0), "{summary:?}");
    assert_eq!(
        world.versions("3lubrptx57d22"),
        [
            Some(v1.to_string()),
            Some(v2.to_string()),
            Some(v3.to_string())
        ]
    );
    let parent = world
        .git
        .git()
        .find_commit(world.tip().object_id())
        .unwrap()
        .parent_ids()
        .next()
        .map(|id| Oid::from(id.detach()));
    assert_eq!(
        parent,
        Some(before),
        "a catch-up appends instead of rebuilding"
    );

    let sidecar = world.sidecar();
    let summary = world.warm_up().await;
    assert_eq!((summary.warm, summary.failed), (0, 0), "{summary:?}");
    assert_eq!(world.sidecar(), sidecar, "an unchanged repo is left alone");
}

fn history(world: &mut World) -> (CobId, RecordCid, RecordCid) {
    let (kelp, v1) = world.open("3lubrptx57d22", 1, "kelp", 1);
    let v2 = world.edit(kelp, "3lubrptx57d22", v1, "kelp, kept", 2);
    let (drift, drifted) = world.open("3lubrptx57d23", 2, "drift", 3);
    world.erase(drift, "3lubrptx57d23", drifted, 4);
    world.collaborators(&[(
        CollaboratorsChange::Add(Grant {
            subject: account("stranger"),
            added_by: account("nel"),
            created_at: at(5),
        }),
        5,
    )]);
    world.settle_old_chain();
    (kelp, v1, v2)
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_builds_the_new_chain_beside_the_old_one() {
    let mut world = World::new();
    let (_, v1, v2) = history(&mut world);
    let old = world.find(chain::CHAIN_REF).unwrap();

    let floor = world.startup().await.unwrap().unwrap();
    assert_eq!(world.find(chain::CHAIN_REF), Some(old));
    assert_eq!(
        world.versions("3lubrptx57d22"),
        [Some(v1.to_string()), Some(v2.to_string())]
    );
    let (_, rev) = world.store().signed_tip().unwrap().unwrap();
    assert!(floor.get() >= rev.timestamp());
    assert!(world.marked());

    let tip = world.tip();
    assert_eq!(world.startup().await.unwrap(), None, "the marker skips it");
    assert_eq!(world.tip(), tip);
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_catches_a_warmed_chain_up() {
    let mut world = World::new();
    let (kelp, v1, v2) = history(&mut world);
    let summary = world.warm_up().await;
    assert_eq!((summary.warm, summary.failed), (1, 0), "{summary:?}");
    let warmed = world.tip();
    let v3 = world.edit(kelp, "3lubrptx57d22", v2, "kelp, again", 8);
    world.settle_old_chain();

    world.startup().await.unwrap().unwrap();
    assert_eq!(
        world.versions("3lubrptx57d22"),
        [
            Some(v1.to_string()),
            Some(v2.to_string()),
            Some(v3.to_string())
        ]
    );
    let parent = world
        .git
        .git()
        .find_commit(world.tip().object_id())
        .unwrap()
        .parent_ids()
        .next()
        .map(|id| Oid::from(id.detach()));
    assert_eq!(
        parent,
        Some(warmed),
        "the warmed chain is kept and appended to"
    );
    assert!(world.marked());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repo_that_wont_validate_keeps_the_knot_from_starting() {
    let mut world = World::new();
    history(&mut world);
    world.live.insert(
        ticket_address("3lubrptx57d24").mst_key(),
        ticket_record("ghost"),
    );
    world.settle_old_chain();

    let error = world.startup().await.unwrap_err().to_string();
    assert!(error.contains(world.did.as_str()), "{error}");
    assert!(!world.marked());
    let sidecar: serde_json::Value = serde_json::from_slice(&world.sidecar()).unwrap();
    assert_eq!(sidecar["cut_over"], false);
    assert!(sidecar["error"].as_str().unwrap().contains("3lubrptx57d24"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manifestless_repo_gets_its_manifest_from_the_registry() {
    let mut world = World::new();
    world.refs_only();
    let registration = Registration {
        owner: OwnerDid::new("did:plc:nel").unwrap(),
        rkey: RepoRkey::new("reef").unwrap(),
        name: RepoName::new("reef").unwrap(),
        repo: world.did.clone(),
        created_at: at(3),
        policy: ContributionPolicy::Collaborators,
        fostered: false,
        retired_at: None,
    };
    world.register(&registration);

    world.startup().await.unwrap().unwrap();
    let expected = ManifestRecord::new(
        registration.owner.clone(),
        registration.name.clone(),
        ManifestMeta {
            contribution_policy: Some(ContributionPolicy::Collaborators),
            ..Default::default()
        },
        registration.created_at,
        AccountDid::from(registration.owner.clone()),
    )
    .unwrap()
    .body()
    .unwrap();
    assert_eq!(world.manifests(), [expected.cid()]);
    assert!(world.marked());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unregistered_manifestless_repo_migrates_without_a_manifest() {
    let mut world = World::new();
    world.refs_only();

    world.startup().await.unwrap().unwrap();
    assert_eq!(world.manifests(), []);
    assert!(world.marked());
}
