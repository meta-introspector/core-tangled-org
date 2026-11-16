use bobbin_edge_index::EdgeStore;
use bobbin_xrpc::AppState;
use jacquard_common::DefaultStr;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::AtUri;
use serde_json::{Value, json};

use bobbin_testkit::{at, did};

pub const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";

// text "I CLAIM" to @oyster.cafe
#[allow(dead_code)]
pub fn claim(state: &AppState, repo: &str, owner: &str, slug: &str) {
    let manifest = at(&format!("at://{repo}/org.tangled.repo.manifest/self"));
    state
        .claims
        .upsert_manifest(&manifest, &did(owner), slug, Vec::new());
    let declaration = at(&format!("at://{owner}/org.tangled.repo.declaration/{slug}"));
    state.claims.upsert_declaration(&declaration, &did(repo));
}

#[allow(dead_code)]
pub fn seed_edge(edges: &EdgeStore, kind: &str, subject: &str, source: &str) {
    let source =
        AtUri::<DefaultStr>::new_owned(format!("at://{source}/org.tangled.repo.manifest/self"))
            .unwrap();
    let edge = bobbin_types::edges::Edge {
        kind: Nsid::new_owned(kind).unwrap(),
        subject: bobbin_types::ids::SubjectRef::Did(did(subject)),
        source: source.clone(),
        sort_micros: 0,
    };
    edges.upsert_source(&source, vec![edge]);
}

#[allow(dead_code)]
pub fn ticket(pull: bool) -> Value {
    let mut ticket = json!({
        "$type": "org.tangled.track.ticket",
        "title": { "$type": "org.tangled.markup.markdown#inline", "text": "tide pools" },
        "state": "open",
        "createdAt": "2026-05-01T00:00:00Z"
    });
    if pull {
        ticket["targetBranch"] = json!("main");
    }
    ticket
}
