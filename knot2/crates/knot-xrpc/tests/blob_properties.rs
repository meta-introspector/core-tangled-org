mod common;

use std::collections::BTreeMap;

use axum::body::Body;
use common::{World, empty_repo, enable_chain, get, nsid, owner, post_as, service_jwt_for};
use futures::{StreamExt, TryStreamExt};
use http::{Request, StatusCode, header};
use jacquard_common::types::tid::Tid;
use knot_types::{BlobCid, RecordRkey, RepoDid, RepoName, ServiceDid, Sha256Digest};
use proptest::prelude::*;
use serde_json::json;
use tower::ServiceExt;

const MAGICS: [(&[u8], &str); 8] = [
    (
        &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
        "image/png",
    ),
    (&[0xFF, 0xD8, 0xFF, 0xE0], "image/jpeg"),
    (b"GIF87a", "image/gif"),
    (
        &[b'R', b'I', b'F', b'F', 1, 2, 3, 4, b'W', b'E', b'B', b'P'],
        "image/webp",
    ),
    (&[b'B', b'M', 1, 2, 3, 4], "image/bmp"),
    (b"<svg xmlns=\"org.tangled\"", "image/svg+xml"),
    (b"%PDF-1.7\n", "application/pdf"),
    (
        &[0, 0, 0, 32, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm'],
        "video/mp4",
    ),
];

fn body_of(token: u16) -> Vec<u8> {
    let (magic, _) = MAGICS[(token % MAGICS.len() as u16) as usize];
    let mut body = magic.to_vec();
    body.extend_from_slice(&token.to_be_bytes());
    body.extend(std::iter::repeat_n(0x5a, (token % 7) as usize));
    body
}

fn mime_of(token: u16) -> &'static str {
    MAGICS[(token % MAGICS.len() as u16) as usize].1
}

fn blob_cid(bytes: &[u8]) -> BlobCid {
    BlobCid::from_digest(Sha256Digest::hash(bytes))
}

fn commit_cid_of(response: &serde_json::Value) -> cid::Cid {
    cid::Cid::try_from(
        response["cid"]
            .as_str()
            .expect("the write response has a commit"),
    )
    .expect("the commit CID parses")
}

#[derive(Clone, Debug)]
enum Op {
    Upload(u16),
    Create(u16),
    Edit(u16, u16),
    Delete(u16),
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0u16..24).prop_map(Op::Upload),
        (0u16..24, 0u16..24).prop_map(|(a, b)| Op::Create(if b % 4 == 0 { a } else { a % 5 })),
        (0u16..24, 0u16..24, 0u16..24).prop_map(|(record, a, b)| {
            Op::Edit(record % 6, if b % 4 == 0 { a } else { a % 5 })
        }),
        (0u16..24).prop_map(|record| Op::Delete(record % 6)),
    ]
}

#[derive(Clone)]
struct LiveRecord {
    swap: cid::Cid,
    rev: Tid,
    blob: u16,
}

struct Model {
    uploaded: BTreeMap<u16, Vec<u8>>,
    live: Vec<(RecordRkey, LiveRecord)>,
}

impl Model {
    fn blob_json(&self, token: u16) -> serde_json::Value {
        let blob = json!({
            "ref": { "$link": blob_cid(&self.uploaded[&token]).to_string() },
            "mimeType": mime_of(token),
            "size": self.uploaded[&token].len(),
        });
        match mime_of(token) {
            "video/mp4" => json!({
                "$type": "org.tangled.markup.embed.video",
                "video": blob
            }),
            _ => json!({
                "$type": "org.tangled.markup.embed.image",
                "image": blob
            }),
        }
    }

    fn ticket_json(&self, repo: &RepoDid, title: &str, token: u16) -> serde_json::Value {
        json!({
            "$type": common::ticket_collection(),
            "repo": repo,
            "title": title,
            "body": {
                "$type": "org.tangled.markup.markdown",
                "text": title,
                "blobs": [self.blob_json(token)],
            },
            "createdAt": "2026-10-01T00:00:00Z",
        })
    }

    fn embed_cid(blob: &serde_json::Value) -> BlobCid {
        let inner = if blob["image"].is_null() {
            &blob["video"]
        } else {
            &blob["image"]
        };
        common::blob_cid_of(&inner["ref"]["$link"])
    }

    fn embeddable(token: u16) -> bool {
        let mime = mime_of(token);
        mime == "video/mp4" || mime.starts_with("image/")
    }

    fn at(&self, index: usize) -> Option<(&RecordRkey, &LiveRecord)> {
        self.live.get(index).map(|(rkey, record)| (rkey, record))
    }

    fn expected_listing(&self) -> Vec<BlobCid> {
        let mut latest: BTreeMap<u16, &Tid> = BTreeMap::new();
        self.live
            .iter()
            .for_each(|(_, record)| match latest.get(&record.blob) {
                Some(seen) if seen.as_str() >= record.rev.as_str() => (),
                _ => {
                    latest.insert(record.blob, &record.rev);
                }
            });
        let mut ordered: Vec<(&Tid, u16)> = latest
            .into_iter()
            .map(|(token, rev)| (rev, token))
            .collect();
        ordered.sort_by(|(a, _), (b, _)| a.as_str().cmp(b.as_str()));
        ordered
            .into_iter()
            .map(|(_, token)| blob_cid(&self.uploaded[&token]))
            .collect()
    }
}

async fn upload(world: &World, repo: &RepoDid, body: &[u8]) -> (StatusCode, serde_json::Value) {
    let request = Request::post("/xrpc/com.atproto.repo.uploadBlob")
        .header(
            header::AUTHORIZATION,
            format!(
                "Bearer {}",
                service_jwt_for(
                    &nsid("com.atproto.repo.uploadBlob"),
                    &owner(),
                    &ServiceDid::new(repo.as_str()).unwrap(),
                )
            ),
        )
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(body.to_vec()))
        .unwrap();
    let response = world.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

async fn drive(ops: Vec<Op>) -> Result<(), TestCaseError> {
    let world = World::unshed();
    let (did, _bare, _work) = empty_repo(&world, &RepoName::new("anemone").unwrap());
    enable_chain(&world, &did);
    let model = Model {
        uploaded: BTreeMap::new(),
        live: Vec::new(),
    };

    let model = futures::stream::iter(ops)
        .map(Ok)
        .try_fold(model, |mut model, op| {
            let (world, did) = (&world, &did);
            async move {
                match op {
                    Op::Upload(token) => {
                        let body = body_of(token);
                        let (status, response) = upload(world, did, &body).await;
                        prop_assert_eq!(status, StatusCode::OK, "{}", response);
                        model.uploaded.entry(token).or_insert(body);
                    }
                    Op::Create(token) => {
                        if !model.uploaded.contains_key(&token) || !Model::embeddable(token) {
                            return Ok(model);
                        }
                        let (status, written) = post_as(
                            world,
                            &nsid("com.atproto.repo.createRecord"),
                            &owner(),
                            &ServiceDid::new(did.as_str()).unwrap(),
                            json!({
                                "repo": did,
                                "collection": common::ticket_collection(),
                                "record": model.ticket_json(did, "kelp under test", token),
                            }),
                        )
                        .await;
                        prop_assert_eq!(status, StatusCode::OK, "{}", written);
                        model.live.push((
                            common::rkey_of(&written),
                            LiveRecord {
                                swap: commit_cid_of(&written),
                                rev: common::commit_rev_of(&written),
                                blob: token,
                            },
                        ));
                    }
                    Op::Edit(index, token) => {
                        let (rkey, swap) = match model.at(index as usize) {
                            Some((rkey, record)) => (rkey.clone(), record.swap),
                            None => return Ok(model),
                        };
                        if !model.uploaded.contains_key(&token) || !Model::embeddable(token) {
                            return Ok(model);
                        }
                        let (status, written) = post_as(
                            world,
                            &nsid("com.atproto.repo.putRecord"),
                            &owner(),
                            &ServiceDid::new(did.as_str()).unwrap(),
                            json!({
                                "repo": did,
                                "collection": common::ticket_collection(),
                                "rkey": rkey.to_string(),
                                "swapRecord": swap.to_string(),
                                "record": model.ticket_json(did, "kelp under test, again", token),
                            }),
                        )
                        .await;
                        prop_assert_eq!(status, StatusCode::OK, "{}", written);
                        let replaced = common::rkey_of(&written);
                        if let Some((_, record)) =
                            model.live.iter_mut().find(|(rkey, _)| *rkey == replaced)
                        {
                            record.swap = commit_cid_of(&written);
                            record.rev = common::commit_rev_of(&written);
                            record.blob = token;
                        }
                    }
                    Op::Delete(index) => {
                        let (rkey, swap) = match model.at(index as usize) {
                            Some((rkey, record)) => (rkey.clone(), record.swap),
                            None => return Ok(model),
                        };
                        let (status, response) = post_as(
                            world,
                            &nsid("com.atproto.repo.deleteRecord"),
                            &owner(),
                            &ServiceDid::new(did.as_str()).unwrap(),
                            json!({
                                "repo": did,
                                "collection": common::ticket_collection(),
                                "rkey": rkey.to_string(),
                                "swapRecord": swap.to_string(),
                            }),
                        )
                        .await;
                        prop_assert_eq!(status, StatusCode::OK, "{}", response);
                        model.live.retain(|(key, _)| key != &rkey);
                    }
                }

                let (status, _headers, listed) = get(
                    world,
                    &format!("/xrpc/com.atproto.sync.listBlobs?did={did}"),
                )
                .await;
                let listed: serde_json::Value = serde_json::from_slice(&listed).unwrap_or_default();
                prop_assert_eq!(status, StatusCode::OK);
                let served: Vec<BlobCid> = listed["cids"]
                    .as_array()
                    .map(|cids| cids.iter().map(common::blob_cid_of).collect())
                    .unwrap_or_default();
                prop_assert_eq!(
                    served,
                    model.expected_listing(),
                    "The listing holds one blob per live record, oldest reference first."
                );
                Ok(model)
            }
        })
        .await?;

    futures::stream::iter(&model.uploaded)
        .map(Ok)
        .try_for_each(|(token, bytes)| {
            let (world, did) = (&world, &did);
            async move {
                let (status, headers, served) = get(
                    world,
                    &format!(
                        "/xrpc/com.atproto.sync.getBlob?did={did}&cid={}",
                        blob_cid(bytes)
                    ),
                )
                .await;
                prop_assert_eq!(status, StatusCode::OK, "Blob {} serves.", token);
                prop_assert_eq!(served.as_ref(), bytes.as_slice());
                prop_assert_eq!(headers.get(header::CONTENT_TYPE).unwrap(), mime_of(*token));
                Ok(())
            }
        })
        .await?;

    futures::stream::iter(&model.live)
        .map(Ok)
        .try_for_each(|(rkey, record)| {
            let (world, did, uploaded) = (&world, &did, &model.uploaded);
            async move {
                let (status, _headers, response) = get(
                    world,
                    &format!(
                        "/xrpc/com.atproto.repo.getRecord?repo={did}&collection=org.tangled.track.ticket&rkey={rkey}"
                    ),
                )
                .await;
                let response: serde_json::Value =
                    serde_json::from_slice(&response).unwrap_or_default();
                prop_assert_eq!(status, StatusCode::OK, "{}", response);
                prop_assert_eq!(
                    response["value"]["body"]["blobs"]
                        .as_array()
                        .map(|blobs| blobs.iter().map(Model::embed_cid).collect::<Vec<_>>()),
                    Some(vec![blob_cid(&uploaded[&record.blob])]),
                    "{} has blob {} until it is deleted.",
                    rkey,
                    record.blob
                );
                Ok(())
            }
        })
        .await?;

    let git = world.layout.open(&did).unwrap();
    let warm = world.state.blobs.get(&git, &did).unwrap();
    let cold = knot_xrpc::BlobViews::default().get(&git, &did).unwrap();
    prop_assert_eq!(&warm.listed, &cold.listed);
    prop_assert_eq!(&warm.referenced, &cold.referenced);
    prop_assert_eq!(warm.coverage, cold.coverage);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn blob_listings_and_serves_follow_random_write_history(
        ops in proptest::collection::vec(op_strategy(), 0..24)
    ) {
        tokio::runtime::Runtime::new().unwrap().block_on(drive(ops))?;
    }
}
