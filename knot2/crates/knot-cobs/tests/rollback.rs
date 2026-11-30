mod common;

use common::{at, did, fixture, home, registration, rkey, signer};
use knot_cob::{ChangePayload, CobError, CobStore, KnotAuthored};
use knot_cobs::{Registration, RegistryChange, RepoRegistryCob};
use knot_types::{OwnerDid, RepoDid, ServiceDid};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
struct RepoOwner {
    owner: OwnerDid,
    repo: RepoDid,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "op", content = "data", rename_all = "snake_case")]
enum LineChange {
    Register {
        #[serde(flatten)]
        registration: Registration,
        visibility: String,
    },
    SetSpindle {
        #[serde(flatten)]
        target: RepoOwner,
        spindle: Option<ServiceDid>,
    },
    Future(RepoOwner),
}

impl ChangePayload for LineChange {
    const TYPE: &'static str = RegistryChange::TYPE;
}

impl KnotAuthored for LineChange {}

fn target() -> RepoOwner {
    RepoOwner {
        owner: did("nel"),
        repo: did("squid"),
    }
}

fn register(visibility: &str) -> LineChange {
    LineChange::Register {
        registration: registration("nel", "anemone", "squid", 1),
        visibility: visibility.to_owned(),
    }
}

#[test]
fn replays_public_line_registry_and_spindle_changes() {
    let (_dir, repo) = fixture();
    let store = CobStore::new(&repo);
    let signer = signer(1);
    let object = store
        .create(&home(), &register("public"), &signer, at(1))
        .unwrap()
        .object;
    let spindle = ServiceDid::new("did:web:ci.test").unwrap();
    store
        .update(
            &home(),
            object,
            &LineChange::SetSpindle {
                target: target(),
                spindle: Some(spindle.clone()),
            },
            &signer,
            at(2),
        )
        .unwrap();
    let (registry, _) = store.materialize::<RepoRegistryCob>(object).unwrap();
    let row = registry.record_of(&target().repo).unwrap();
    assert_eq!(
        registry.resolve(&target().owner, &rkey("anemone")),
        Some(&target().repo)
    );

    assert_eq!(row.spindle, Some(spindle));
}

#[test]
fn rejects_an_unknown_operation() {
    let (_dir, repo) = fixture();
    let store = CobStore::new(&repo);
    let signer = signer(1);
    let object = store
        .create(&home(), &register("public"), &signer, at(1))
        .unwrap()
        .object;
    let tip = store
        .update(
            &home(),
            object,
            &LineChange::Future(target()),
            &signer,
            at(2),
        )
        .unwrap();
    assert!(matches!(store.materialize::<RepoRegistryCob>(object),
        Err(CobError::UndecodableChange { change, .. }) if change == tip));
}
