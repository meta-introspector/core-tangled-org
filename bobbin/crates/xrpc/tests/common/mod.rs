use bobbin_xrpc::AppState;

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
