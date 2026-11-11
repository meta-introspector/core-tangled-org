use std::collections::BTreeMap;

use knot_index::Resolved;
use knot_types::AccountDid;
use proptest::prelude::*;

mod common;
use common::World;

fn acc(n: u8) -> AccountDid {
    AccountDid::new(format!("did:plc:s{n}")).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, ..ProptestConfig::default() })]

    #[test]
    fn members_fold_equals_canonical_evaluate(
        ops in prop::collection::vec((any::<bool>(), 0u8..4), 1..14)
    ) {
        let world = World::new();
        let incremental = world.index();
        let mut canonical = BTreeMap::new();

        ops.iter().for_each(|(granted, subject)| {
            if canonical.insert(*subject, *granted) != Some(*granted) {
                world.set_members([(acc(*subject), *granted)]);
            }
            incremental.refresh_members().unwrap();
        });

        let full = world.index();
        full.rebuild().unwrap();

        let expected: Vec<Resolved<bool>> = (0u8..4)
            .map(|subject| Resolved::Ready(canonical.get(&subject) == Some(&true)))
            .collect();
        prop_assert_eq!(
            (0u8..4).map(|s| incremental.effective_member(&acc(s))).collect::<Vec<_>>(),
            expected.clone()
        );
        prop_assert_eq!(
            (0u8..4).map(|s| full.effective_member(&acc(s))).collect::<Vec<_>>(),
            expected
        );
    }
}
