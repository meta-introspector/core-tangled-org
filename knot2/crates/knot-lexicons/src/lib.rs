extern crate alloc;

#[allow(non_snake_case, unused_imports, unused_extern_crates)]
#[allow(clippy::all)]
#[rustfmt::skip]
mod _lex {
    include!(concat!(env!("OUT_DIR"), "/_lex_root.rs"));
}

pub use _lex::*;

#[cfg(test)]
mod tests {
    use jacquard_common::DefaultStr;
    use jacquard_common::types::{collection::Collection, string::Datetime};

    use crate::org_tangled::{graph, knot};

    const WHEN: &str = "2026-06-11T00:00:00Z";
    const NSIDS: [&str; 2] = [
        <knot::member::Member as Collection>::NSID,
        <graph::collaborator::Collaborator as Collection>::NSID,
    ];

    #[test]
    fn a_grant_record_is_the_bare_offer_shape() {
        let member = knot::member::Member::<DefaultStr> {
            created_at: Datetime::raw_str(WHEN),
            extra_data: None,
        };
        let collaborator = graph::collaborator::Collaborator::<DefaultStr> {
            created_at: Datetime::raw_str(WHEN),
            extra_data: None,
        };

        assert_eq!(
            serde_json::json!([member, collaborator]),
            serde_json::json!([
                { "$type": "org.tangled.knot.member", "createdAt": WHEN },
                { "$type": "org.tangled.graph.collaborator", "createdAt": WHEN }
            ]),
            "a grant record is the bare offer keyed by its subject and holds no other fact"
        );
    }

    #[test]
    fn every_consent_collection_owns_its_own_nsid() {
        assert_eq!(
            NSIDS
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            NSIDS.len(),
            "two consent collections have the same NSID, so their records are stored together"
        );
    }
}
