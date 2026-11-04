use knot_storage::StorableRepoDid;
use knot_types::RepoDid;
use proptest::prelude::*;

#[test]
fn bad_did_byebye() {
    [
        "did:plc:....",
        "did:web:..",
        "did:plc:.",
        "did:plc:..anything",
        "did:plc:a/b",
        "did:web:a\\b",
        "did:plc:a\0b",
    ]
    .into_iter()
    .for_each(|raw| {
        assert!(
            raw.parse::<StorableRepoDid>().is_err(),
            "{raw} mustn't become a StorableRepoDid or else we have a security hole"
        );
    });
}

#[test]
fn from_did_fn_only_should_run_shard_check() {
    let did = RepoDid::new("did:plc:limpet").unwrap();
    assert_eq!(
        StorableRepoDid::from_did(&did).unwrap().did().as_str(),
        "did:plc:limpet"
    );
    let hostile = RepoDid::new("did:plc:....").unwrap();
    assert!(StorableRepoDid::from_did(&hostile).is_err());
}

proptest! {
    #[test]
    fn every_did_that_shards_rebuilds_byte_for_byte(raw in ".*") {
        if let Ok(did) = RepoDid::new(&raw)
            && let Ok(stored) = StorableRepoDid::from_did(&did)
        {
            let rebuilt = stored.did();
            prop_assert_eq!(rebuilt.as_str(), did.as_str());
        }
    }
}
