//! COB history and the old chain written as the old path writes them, then warmed up.

use std::collections::BTreeMap;
use std::sync::Arc;

use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::recordkey::Rkey;
use jacquard_common::types::tid::Ticker;
use knot_cob::{Approved, CobHome, CobStore, Materialized, Record, WriteContext};
use knot_cob2::{Address, Store};
use knot_cobs::{
    CollaboratorsChange, Creation, Editing, Erasure, Grant, Removal, Ticket, TicketChange,
    TicketCob,
};
use knot_git::{Layout, Repo};
use knot_record::chain;
use knot_record::grant::GrantCollection;
use knot_record::ticket::{TICKET_COLLECTION, TicketState};
use knot_runtime::{K256Signer, SeededEntropy};
use knot_types::{
    AccountDid, Blocked, CobId, ContributionPermission, ContributionPolicy, MstKey, Oid,
    RecordAddress, RecordBody, RecordCid, RecordCollection, RecordRkey, RepoDid, RepoRole,
    SubjectNumber, UnixSeconds,
};
use knot_upgrade::cob2::{Cob2, is_tombstone};
use knot_upgrade::{Summary, Target};
use tokio_util::sync::CancellationToken;

struct World {
    _dir: tempfile::TempDir,
    git: Repo,
    did: RepoDid,
    home: CobHome,
    key: K256Signer,
    author: AccountDid,
    /// Live record bodies the old chain holds.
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
        let git = Layout::new(dir.path()).create(&did).unwrap();
        Self {
            _dir: dir,
            git,
            home: CobHome::from(&did),
            did,
            key: K256Signer::generate(&SeededEntropy::new(7)),
            author: account("nel"),
            live: BTreeMap::new(),
        }
    }

    /// Writes a ticket change as the author: a new COB without `object`.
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

    /// Collaborator changes in order, then their surviving grants on the old chain.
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

    /// The old chain brought up to the live records, as `reconcile` does.
    fn settle_old_chain(&self) {
        let collections = [
            RecordCollection::new(TICKET_COLLECTION).unwrap(),
            GrantCollection::Collaborator.records(),
        ];
        futures::executor::block_on(chain::settle(
            &self.git,
            &self.did,
            &collections,
            &chain::in_tree(self.live.clone()),
            &self.key,
            &mut Ticker::new(),
            at(0),
        ))
        .unwrap();
    }

    async fn warm_up(&self) -> Summary {
        knot_upgrade::warm_up(
            Arc::new(Cob2::new(K256Signer::generate(&SeededEntropy::new(9)))),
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

    fn store(&self) -> Store {
        Store::open(self.git.git().clone())
    }

    /// Every version of a ticket on the new chain, oldest first; `None` for a tombstone.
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
                let record = serde_ipld_dagcbor::from_slice(
                    &self.git.read_blob(version.blob.into()).unwrap(),
                )
                .unwrap();
                (!is_tombstone(&record)).then(|| version.cid.to_string())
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

#[tokio::test(flavor = "multi_thread")]
async fn warm_up_survives_an_invalid_head() {
    let mut world = World::new();
    world.open("3lubrptx57d22", 1, "kelp", 1);
    world.settle_old_chain();
    std::fs::write(world.git.path().join("HEAD"), "ref: refs/heads/a b\n").unwrap();

    let summary = world.warm_up().await;
    assert_eq!(
        (summary.warm, summary.failed),
        (1, 0),
        "{}",
        String::from_utf8_lossy(&world.sidecar())
    );
}
