use bobbin_edge_index::{ClaimIndex, EdgeStore};
use bobbin_runtime::{OsEntropy, ReqwestHttp};
use bobbin_space_sync::{PrivateIndex, ServiceSigner};
use bobbin_xrpc::{AppState, Directory};
use jacquard_common::DefaultStr;
use jacquard_common::deps::fluent_uri::Uri;
use jacquard_common::types::did::Did;
use jacquard_common::types::nsid::Nsid;
use jacquard_common::types::string::{AtUri, Cid};
use jacquard_common::types::tid::Tid;
use jacquard_identity::JacquardResolver;
use jacquard_identity::resolver::PlcSource;
use k256::ecdsa::SigningKey;
use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use bobbin_testkit::{at, did};

pub const CID: &str = "bafyreieqygohnz2zqyvtvktbjpvhutphobcmbsnt4q5lc36ri7vpcmoz4i";

// text "I CLAIM" to @oyster.cafe
#[allow(dead_code)]
pub fn claim(state: &AppState, repo: &str, owner: &str, slug: &str) {
    claim_in(&state.claims, repo, owner, slug);
}

#[allow(dead_code)]
pub fn claim_in(claims: &ClaimIndex, repo: &str, owner: &str, slug: &str) {
    let manifest = at(&format!("at://{repo}/org.tangled.repo.manifest/self"));
    claims.upsert_manifest(&manifest, &did(owner), slug, Vec::new());
    let declaration = at(&format!("at://{owner}/org.tangled.repo.declaration/{slug}"));
    claims.upsert_declaration(&declaration, &did(repo));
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

#[allow(dead_code)]
pub fn signer(did: &str, seed: u8, endpoint: Option<&str>) -> ServiceSigner {
    let key = SigningKey::from_slice(&[seed; 32]).unwrap();
    let mut bytes = vec![0x81, 0x26];
    bytes.extend_from_slice(&key.to_bytes());
    ServiceSigner::new(
        Did::new_owned(did).unwrap(),
        &format!("z{}", bs58::encode(bytes).into_string()),
        endpoint.map(|endpoint| Url::parse(endpoint).unwrap()),
        &OsEntropy,
    )
    .unwrap()
}

#[allow(dead_code)]
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[allow(dead_code)]
pub async fn plc_directory(signers: &[&ServiceSigner]) -> (MockServer, Directory) {
    let plc = MockServer::start().await;
    for signer in signers {
        Mock::given(method("GET"))
            .and(path(format!("/{}", signer.did())))
            .respond_with(ResponseTemplate::new(200).set_body_json(signer.did_document()))
            .mount(&plc)
            .await;
    }
    let directory =
        JacquardResolver::new(ReqwestHttp::new(reqwest::Client::new()), Default::default())
            .with_plc_source(PlcSource::PlcDirectory {
                base: Uri::parse(format!("{}/", plc.uri()).as_str())
                    .unwrap()
                    .to_owned(),
            });
    (plc, directory)
}

#[allow(dead_code)]
pub fn private_index(repo: &str, owner: &str, collaborator: &str) -> PrivateIndex {
    let index = PrivateIndex::new();
    index.note_space(
        Url::parse("https://knot.oyster.cafe").unwrap(),
        &did(repo),
        None,
    );
    for (collection, rkey, value) in [
        (
            "org.tangled.repo.manifest",
            "self",
            json!({
                "$type": "org.tangled.repo.manifest",
                "declaration": {"owner": owner, "name": "Shell-Cove"},
                "createdAt": "2026-11-10T00:00:00Z"
            }),
        ),
        (
            "org.tangled.graph.collaborator",
            collaborator,
            json!({
                "$type": "org.tangled.graph.collaborator",
                "createdAt": "2026-11-10T00:00:00Z"
            }),
        ),
        ("org.tangled.track.ticket", "i1", ticket(false)),
        ("org.tangled.track.ticket", "p1", ticket(true)),
    ] {
        put_private(&index, repo, collection, rkey, value);
    }
    index.claim(&did(repo), did(owner), "shell-cove".into());
    finish_private_bootstrap(&index, repo);
    index
}

#[allow(dead_code)]
pub fn finish_private_bootstrap(index: &PrivateIndex, repo: &str) {
    index.set_watermark(&did(repo), Tid::new("3kzzzzzzzzz22").unwrap());
}

#[allow(dead_code)]
pub const TAGGED: &str = "0123456789abcdef0123456789abcdef01234567";

#[allow(dead_code)]
pub fn seed_activity(private: &PrivateIndex, repo: &str, editor: &str) {
    let on = |rkey: &str| {
        let uri = format!("at://{repo}/org.tangled.track.ticket/{rkey}");
        json!({ "uri": uri, "cid": CID })
    };
    let oid = json!({ "oid": TAGGED });
    for (collection, rkey, value) in [
        (
            "org.tangled.feed.comment",
            "3kcomment",
            json!({
                "$type": "org.tangled.feed.comment",
                "subject": on("i1"),
                "body": { "$type": "org.tangled.markup.markdown", "text": "tide pools" },
                "createdAt": "2026-11-10T00:00:00Z",
                "x-tngl-editor": editor,
            }),
        ),
        (
            "org.tangled.feed.reaction",
            "3kknot",
            json!({
                "$type": "org.tangled.feed.reaction",
                "subject": on("i1"),
                "reaction": "\u{1f440}",
                "createdAt": "2026-11-10T00:00:00Z",
                "x-tngl-editor": editor,
            }),
        ),
        (
            "org.tangled.review.patch",
            "3kpatch",
            json!({
                "$type": "org.tangled.review.patch",
                "ticket": "p1",
                "base": oid,
                "head": oid,
                "createdAt": "2026-11-10T00:00:00Z",
            }),
        ),
        (
            "org.tangled.repo.artifact",
            "3kartifact",
            json!({
                "$type": "org.tangled.repo.artifact",
                "subject": { "$type": "org.tangled.git.oid", "oid": TAGGED },
                "name": "shells.tar.gz",
                "artifact": {
                    "$type": "blob",
                    "ref": {
                        "$link": "bafkreigh2akiscaildc7gnvtklbsfhdgwz72eolmpckbqr5ej26byp3uli"
                    },
                    "mimeType": "application/gzip",
                    "size": 12
                },
                "createdAt": "2026-11-10T00:00:00Z",
            }),
        ),
        (
            "org.tangled.label.definition",
            "bug",
            json!({
                "$type": "org.tangled.label.definition",
                "name": "bug",
                "createdAt": "2026-11-10T00:00:00Z",
            }),
        ),
    ] {
        put_private(private, repo, collection, rkey, value);
    }
}

#[allow(dead_code)]
pub fn put_private(index: &PrivateIndex, repo: &str, collection: &str, rkey: &str, value: Value) {
    index
        .put_record(
            &did(repo),
            bobbin_types::record::RecordBody {
                uri: AtUri::<DefaultStr>::from_parts_owned(repo, collection, rkey).unwrap(),
                cid: Cid::<DefaultStr>::new_owned(CID.as_bytes()).unwrap(),
                value: bytes::Bytes::from(value.to_string()),
            },
        )
        .unwrap();
}
