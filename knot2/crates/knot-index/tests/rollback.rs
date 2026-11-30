mod common;

use common::{World, at, meta_home, own, registration, repo_did, rkey};
use knot_cob::{
    ChangePayload, Checkpoint, CobStore, Evaluate, HistoryModel, KnotAuthored, SnapshotStride,
    StateSize, checkpoint_ref_name, cob_ref_name,
};
use knot_cobs::{Registration, RegistryChange, RepoRef};
use knot_git::Repo;
use knot_index::{IndexError, Resolved};
use knot_types::{
    ActorId, ContributionPolicy, OwnerDid, RepoDid, RepoName, RepoRkey, ServiceDid, UnixSeconds,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
enum LineChange {
    Register(LineRegistration),
    Publish { owner: OwnerDid, repo: RepoDid },
    Deregister(RepoRef),
}

#[derive(Clone, Serialize, Deserialize)]
struct LineRegistration {
    #[serde(flatten)]
    registration: Registration,
    visibility: String,
    spindle: Option<ServiceDid>,
}

impl ChangePayload for LineChange {
    const TYPE: &'static str = RegistryChange::TYPE;
}

impl KnotAuthored for LineChange {}

#[derive(Serialize, Deserialize)]
struct LineRecord {
    owner: OwnerDid,
    rkey: RepoRkey,
    name: RepoName,
    created_at: UnixSeconds,
    policy: ContributionPolicy,
    fostered: bool,
    retired_at: Option<UnixSeconds>,
    visibility: String,
    spindle: Option<ServiceDid>,
}

#[derive(Default, Serialize, Deserialize)]
struct LineRegistry {
    records: BTreeMap<RepoDid, LineRecord>,
    aliases: BTreeMap<OwnerDid, BTreeMap<RepoRkey, RepoDid>>,
}

struct LineCob;

impl Evaluate for LineCob {
    type State = LineRegistry;
    type Change = LineChange;
    const HISTORY: HistoryModel = HistoryModel::Linear;

    fn initial() -> Self::State {
        LineRegistry::default()
    }

    fn apply(mut state: Self::State, change: Self::Change, _: &ActorId) -> Self::State {
        if let LineChange::Register(row) = change {
            let registration = &row.registration;
            state
                .aliases
                .entry(registration.owner.clone())
                .or_default()
                .insert(registration.rkey.clone(), registration.repo.clone());
            state.records.insert(
                registration.repo.clone(),
                LineRecord {
                    owner: registration.owner.clone(),
                    rkey: registration.rkey.clone(),
                    name: registration.name.clone(),
                    created_at: registration.created_at,
                    policy: if row.visibility == "private" {
                        ContributionPolicy::Collaborators
                    } else {
                        registration.policy
                    },
                    fostered: registration.fostered,
                    retired_at: registration.retired_at,
                    visibility: row.visibility,
                    spindle: row.spindle,
                },
            );
        }
        state
    }
}

impl Checkpoint for LineCob {
    const SNAPSHOT_STRIDE: SnapshotStride = SnapshotStride::new(1);
    fn checkpoint_size(_: &Self::State) -> StateSize {
        StateSize::new(0)
    }
}

#[test]
fn rebuild_refuses_a_live_private_repo_but_accepts_its_deletion_or_publish() {
    for publish in [false, true] {
        let world = World::new();
        let meta = Repo::open(&world.meta_path).unwrap();
        let store = CobStore::new(&meta);
        let owner = own("nel");
        let public = repo_did("public");
        let private = repo_did("hidden");
        world.layout.create(&public).unwrap();
        world.layout.create(&private).unwrap();
        let object = store
            .create(
                &meta_home(),
                &LineChange::Register(LineRegistration {
                    registration: registration("nel", "public", &public, 1),
                    visibility: "public".into(),
                    spindle: None,
                }),
                &world.signer,
                at(1),
            )
            .unwrap()
            .object;
        store
            .update(
                &meta_home(),
                object,
                &LineChange::Register(LineRegistration {
                    registration: registration("nel", "hidden", &private, 2),
                    visibility: "private".into(),
                    spindle: None,
                }),
                &world.signer,
                at(2),
            )
            .unwrap();
        store.materialize::<LineCob>(object).unwrap();
        let name = checkpoint_ref_name(&RegistryChange::type_name(), object).unwrap();
        let checkpoint = meta.find_ref(&name).unwrap().unwrap();

        let index = world.index();
        let reference = cob_ref_name(&RegistryChange::type_name(), object).unwrap();
        assert!(
            matches!(index.rebuild(), Err(IndexError::PrivateReposRegistered { reference: found }) if found == reference)
        );
        assert_eq!(meta.find_ref(&name).unwrap(), Some(checkpoint));
        assert!(index.hosted_repos().is_empty());

        let change = if publish {
            store
                .update(
                    &meta_home(),
                    object,
                    &LineChange::Publish {
                        owner: own("someoneelse"),
                        repo: private.clone(),
                    },
                    &world.signer,
                    at(3),
                )
                .unwrap();
            assert!(matches!(
                index.rebuild(),
                Err(IndexError::PrivateReposRegistered { .. })
            ));
            LineChange::Publish {
                owner: owner.clone(),
                repo: private.clone(),
            }
        } else {
            LineChange::Deregister(RepoRef {
                owner,
                rkey: rkey("hidden"),
            })
        };
        store
            .update(&meta_home(), object, &change, &world.signer, at(4))
            .unwrap();
        index.rebuild().unwrap();
        assert!(index.hosted_repos().contains(&public));
        assert_eq!(
            index.owner_of(&private),
            Resolved::Ready(publish.then(|| own("nel")))
        );
        assert!(world.layout.open(&private).is_ok());
    }
}
