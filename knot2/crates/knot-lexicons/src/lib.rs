extern crate alloc;

#[path = "_lex/lib.rs"]
#[allow(non_snake_case, unused_imports, unused_extern_crates)]
#[allow(clippy::all)]
#[rustfmt::skip]
mod _lex;

pub use _lex::*;

mod scan {
    const RECORD_OBJECT: &str = "record: LexRecordRecord::Object(LexObject {";

    const fn run(hay: &str, pat: &str, at: usize, lo: usize, hi: usize) -> bool {
        match hi - lo {
            0 | 1 => hi == lo || hay.as_bytes()[at + lo] == pat.as_bytes()[lo],
            span => run(hay, pat, at, lo, lo + span / 2) && run(hay, pat, at, lo + span / 2, hi),
        }
    }

    const fn find(hay: &str, pat: &str, lo: usize, hi: usize) -> Option<usize> {
        match hi - lo {
            1 if lo + pat.len() <= hay.len() && run(hay, pat, lo, 0, pat.len()) => Some(lo),
            0 | 1 => None,
            span => match find(hay, pat, lo, lo + span / 2) {
                Some(at) => Some(at),
                None => find(hay, pat, lo + span / 2, hi),
            },
        }
    }

    pub const fn count(hay: &str, pat: &str, from: usize) -> usize {
        match find(hay, pat, from, hay.len()) {
            None => 0,
            Some(at) => 1 + count(hay, pat, at + 1),
        }
    }

    pub const fn in_record(hay: &str, pat: &str) -> bool {
        match find(hay, RECORD_OBJECT, 0, hay.len()) {
            None => false,
            Some(at) => find(hay, pat, at + RECORD_OBJECT.len(), hay.len()).is_some(),
        }
    }
}

macro_rules! deprecated_collection {
    ($nsid:literal, $bindings:literal) => {
        const _: () = {
            let bindings = include_str!($bindings);
            assert!(
                scan::count(
                    bindings,
                    concat!("/// DEPRECATED: use ", $nsid, "Invite"),
                    0
                ) > 0,
                concat!(
                    $nsid,
                    " lost defs.main.description, so the Rust doc drops the notice"
                )
            );
            assert!(
                scan::in_record(bindings, concat!("DEPRECATED: use ", $nsid, "Invite")),
                concat!(
                    $nsid,
                    " lost record.description, so the Go doc drops the notice"
                )
            );
            assert!(
                scan::count(bindings, "key: Some(CowStr::new_static(\"tid\"))", 0) == 1,
                concat!(
                    $nsid,
                    " no longer keys records by tid, so every existing rkey is wrong"
                )
            );
        };
    };
}
deprecated_collection!("sh.tangled.knot.member", "_lex/sh_tangled/knot/member.rs");
deprecated_collection!(
    "sh.tangled.repo.collaborator",
    "_lex/sh_tangled/repo/collaborator.rs"
);

#[cfg(test)]
mod tests {
    use jacquard_common::DefaultStr;
    use jacquard_common::types::{
        collection::Collection,
        string::{Datetime, Did},
    };

    use crate::{
        scan::count,
        sh_tangled::{knot, repo},
    };

    const WHEN: &str = "2026-06-11T00:00:00Z";
    const NSIDS: [&str; 6] = [
        <knot::member::Member as Collection>::NSID,
        <knot::member_invite::MemberInvite as Collection>::NSID,
        <knot::member_acceptance::MemberAcceptance as Collection>::NSID,
        <repo::collaborator::Collaborator as Collection>::NSID,
        <repo::collaborator_invite::CollaboratorInvite as Collection>::NSID,
        <repo::collaborator_acceptance::CollaboratorAcceptance as Collection>::NSID,
    ];
    const _: () = assert!(
        count(
            include_str!("_lex/sh_tangled/knot.rs"),
            "\npub mod member",
            0
        ) + count(
            include_str!("_lex/sh_tangled/repo.rs"),
            "\npub mod collaborator",
            0
        ) == NSIDS.len(),
        "a generated member or collaborator collection is missing from NSIDS"
    );

    #[test]
    fn deprecating_a_collection_leaves_the_shape_a_consumer_already_indexed() {
        let member = knot::member::Member::<DefaultStr> {
            created_at: Datetime::raw_str(WHEN),
            domain: "knot.nel.pet".into(),
            subject: Did::new_owned("did:plc:lyna").expect("literal did parses"),
            extra_data: None,
        };
        let collaborator = repo::collaborator::Collaborator::<DefaultStr> {
            created_at: Datetime::raw_str(WHEN),
            repo: Did::new_owned("did:plc:repo").expect("literal did parses"),
            subject: Did::new_owned("did:plc:lyna").expect("literal did parses"),
            extra_data: None,
        };

        assert_eq!(
            serde_json::json!([member, collaborator]),
            serde_json::json!([
                { "$type": "sh.tangled.knot.member", "createdAt": WHEN,
                  "domain": "knot.nel.pet", "subject": "did:plc:lyna" },
                { "$type": "sh.tangled.repo.collaborator", "createdAt": WHEN,
                  "repo": "did:plc:repo", "subject": "did:plc:lyna" }
            ]),
            "the notice is prose on a description, so a member or collaborator already in \
             somebody's index still decodes as the fact it always was"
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
