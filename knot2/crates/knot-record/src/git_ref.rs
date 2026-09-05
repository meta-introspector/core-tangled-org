use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::blocks::GitBlocks;
use crate::chain::{self, ChainError};
use futures::StreamExt;
use futures::TryStreamExt as _;
use jacquard_repo::storage::BlockStore;
use knot_git::{RefUpdate, Repo};
use knot_types::{AccountDid, MstKey, Oid, PushOption, RecordBody};
use serde::{Deserialize, Serialize};

pub const GIT_REF_COLLECTION: &str = "sh.tangled.git.ref";

const MST_KEY_BUDGET: usize = 256;

pub const MAX_RKEY_BYTES: usize = MST_KEY_BUDGET - GIT_REF_COLLECTION.len() - 1;

const fn plain(byte: u8) -> bool {
    matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_')
}

pub fn escape(refname: &str) -> Option<String> {
    let out = refname
        .bytes()
        .fold(String::with_capacity(refname.len()), |mut out, byte| {
            if plain(byte) {
                out.push(byte as char);
            } else {
                out.push_str(&format!("~{byte:02x}"));
            }
            out
        });
    (out.len() <= MAX_RKEY_BYTES).then_some(out)
}

pub fn unescape(rkey: &str) -> Option<String> {
    fn literal(chunk: &[u8]) -> Option<Vec<u8>> {
        chunk
            .iter()
            .copied()
            .map(|byte| plain(byte).then_some(byte))
            .collect()
    }
    fn escaped(chunk: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![nibble(chunk.first().copied()?)? << 4 | nibble(chunk.get(1).copied()?)?];
        out.extend(literal(&chunk[2..])?);
        Some(out)
    }
    let mut chunks = rkey.split('~');
    let decoded = literal(chunks.next()?.as_bytes())?;
    let decoded = chunks.try_fold(decoded, |mut out, chunk| {
        out.extend(escaped(chunk.as_bytes())?);
        Some(out)
    })?;
    String::from_utf8(decoded).ok()
}

fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefRecord {
    sha: String,
    #[serde(rename = "$type")]
    record_type: &'static str,
    #[serde(rename = "x-tngl-editor", skip_serializing_if = "Option::is_none")]
    editor: Option<AccountDid>,
    #[serde(
        rename = "x-tngl-push-options",
        skip_serializing_if = "Option::is_none"
    )]
    push_options: Option<Vec<PushOption>>,
}

impl RefRecord {
    pub fn new(target: Oid, editor: Option<&AccountDid>, push_options: &[PushOption]) -> Self {
        Self {
            sha: target.to_hex(),
            record_type: GIT_REF_COLLECTION,
            editor: editor.cloned(),
            push_options: (!push_options.is_empty()).then(|| push_options.to_vec()),
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        serde_ipld_dagcbor::to_vec(self).expect("text fields always encode as dag-cbor")
    }

    pub fn body(&self) -> Result<RecordBody, knot_types::RecordBodyError> {
        RecordBody::new(self.bytes())
    }
}

pub fn sha_of(bytes: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Stored {
        sha: String,
    }
    serde_ipld_dagcbor::from_slice::<Stored>(bytes)
        .ok()
        .map(|stored| stored.sha)
}

pub fn desired_records(
    repo: &Repo,
    applied: &[RefUpdate],
    editor: Option<&AccountDid>,
    push_options: &[PushOption],
) -> Result<BTreeMap<MstKey, RecordBody>, ChainError> {
    let prefix = format!("{GIT_REF_COLLECTION}/");
    let stored = stored_records(repo, &prefix)?;
    let served = repo
        .branches()?
        .into_iter()
        .chain(repo.tags()?)
        .collect::<Vec<_>>();
    let touched = applied
        .iter()
        .filter(|update| match update {
            RefUpdate::Delete { name, .. } => !served.iter().any(|record| &record.name == name),
            RefUpdate::Create { name, new } | RefUpdate::Update { name, new, .. } => served
                .iter()
                .any(|record| &record.name == name && &record.target == new),
        })
        .map(|update| update.name().as_str())
        .collect::<BTreeSet<_>>();
    let served = served
        .into_iter()
        .filter_map(|record| match escape(record.name.as_str()) {
            Some(rkey) => Some((format!("{prefix}{rkey}"), record)),
            None => {
                tracing::warn!(
                    ref_name = record.name.as_str(),
                    "the refname once escaped is over the {MAX_RKEY_BYTES} byte record-key budget, so it gets no record"
                );
                None
            }
        })
        .map(|(key, record)| {
            let kept = stored.get(key.as_str()).filter(|body| {
                sha_of(body.as_bytes()).is_some_and(|sha| sha == record.target.to_hex())
            });
            let body = match touched.contains(record.name.as_str()) {
                true => RefRecord::new(record.target, editor, push_options).body(),
                false => match kept.cloned() {
                    Some(body) => Ok(body),
                    None => RefRecord::new(record.target, None, &[]).body(),
                },
            };
            body.map(|body| {
                (
                    MstKey::new(key).expect("Escaped ref key fits mst"),
                    body,
                )
            })
            .map_err(|error| ChainError::Malformed(error.to_string()))
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    Ok(served)
}

fn stored_records(repo: &Repo, prefix: &str) -> Result<BTreeMap<MstKey, RecordBody>, ChainError> {
    let tip = match chain::tip(repo)? {
        Some(tip) => tip,
        None => return Ok(BTreeMap::new()),
    };
    let blocks = Arc::new(GitBlocks::at(repo, tip.blocks));
    futures::executor::block_on(async {
        futures::stream::iter(chain::load_tree(repo, &tip).leaves().await?)
            .filter(|(key, _)| std::future::ready(key.as_str().starts_with(prefix)))
            .then(|(key, cid)| {
                let blocks = Arc::clone(&blocks);
                async move {
                    match blocks.get(&cid).await.ok().flatten() {
                        Some(bytes) => Some(
                            RecordBody::new(bytes.to_vec()).map(|body| {
                                (
                                    MstKey::new(key.as_str().to_owned())
                                        .expect("Stored ref key fits mst"),
                                    body,
                                )
                            }),
                        ),
                        None => {
                            tracing::warn!(
                                key = key.as_str(),
                                "a stored ref record block wouldn't read off the chain, so its next sync rewrites it bare"
                            );
                            None
                        }
                    }
                }
            })
            .filter_map(std::future::ready)
            .try_collect::<BTreeMap<MstKey, RecordBody>>()
            .await
            .map_err(|error: knot_types::RecordBodyError| {
                ChainError::Malformed(error.to_string())
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use knot_types::{RecordCollection, RepoDid};

    const PUSHED: &str = "a4637368617828616261626162616261626162616261626162616261626162616261626162616261626162616261626524747970657273682e74616e676c65642e6769742e7265666d782d746e676c2d656469746f726e6469643a706c633a6c696d70657473782d746e676c2d707573682d6f7074696f6e738167736b69702d6369";
    const BARE: &str = "a2637368617840636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646364636463646524747970657273682e74616e676c65642e6769742e726566";

    fn editor() -> AccountDid {
        AccountDid::new("did:plc:limpet").unwrap()
    }

    fn frozen(hex: &str) -> Vec<u8> {
        hex.as_bytes()
            .chunks_exact(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn the_ref_record_bytes_are_frozen() {
        let pushed = RefRecord::new(
            Oid::from_hex(&"ab".repeat(20)).unwrap(),
            Some(&editor()),
            &[PushOption::new("skip-ci").unwrap()],
        )
        .bytes();
        assert_eq!(
            pushed,
            frozen(PUSHED),
            "the first emitted record freezes this wire format: length-first key order, \
             and the x-tngl fields stay undeclared by any lexicon"
        );
        let bare = RefRecord::new(Oid::from_hex(&"cd".repeat(32)).unwrap(), None, &[]).bytes();
        assert_eq!(
            bare,
            frozen(BARE),
            "Catch-up record leaves editor out and options empty, and sha256 oid fits"
        );
        assert_eq!(
            sha_of(&bare),
            Some("cd".repeat(32)),
            "the sha check reads exactly what the drift comparison needs"
        );
        assert_eq!(sha_of(b"\xa2\x63ab"), None);
    }

    #[test]
    fn the_rkey_encoding_round_trips_every_unicode_scalar() {
        (0u32..=0x10FFFF)
            .filter_map(char::from_u32)
            .for_each(|scalar| {
                let raw = format!("refs/heads/x{scalar}y");
                let rkey = escape(&raw).unwrap();
                assert_eq!(
                    unescape(&rkey).unwrap(),
                    raw,
                    "scalar U+{:04X} round trips",
                    scalar as u32
                );
                assert!(
                    rkey.bytes().all(|out| plain(out) || out == b'~'),
                    "scalar U+{:04X} escapes into the record-key alphabet",
                    scalar as u32
                );
            });
        assert_eq!(
            escape("refs/heads/main").unwrap(),
            "refs~2fheads~2fmain",
            "the ruled example"
        );
        [
            "refs/tags/v1.0.2",
            "refs/heads/feature/with--dashes_and.underscores",
            "refs/heads/ünïcödé",
        ]
        .into_iter()
        .for_each(|raw| {
            let rkey = escape(raw).unwrap();
            assert_eq!(unescape(&rkey).unwrap(), raw);
            jacquard_repo::mst::util::validate_key(&format!("{GIT_REF_COLLECTION}/{rkey}"))
                .unwrap_or_else(|error| panic!("{raw}'s key {rkey} failed: {error}"));
        });
        [
            "refs~2",
            "refs~zzmain",
            "refs~2fheads~",
            "re fs",
            "refs/heads/main",
            "refs~2Fmain",
            "refs~~2f",
        ]
        .into_iter()
        .for_each(|torn| {
            assert_eq!(unescape(torn), None, "{torn} mustn't decode");
        });
        let head = escape("refs/heads/").unwrap().len();
        let fits = format!("refs/heads/{}", "a".repeat(MAX_RKEY_BYTES - head));
        assert_eq!(escape(&fits).unwrap().len(), MAX_RKEY_BYTES);
        assert!(escape(&format!("refs/heads/{}", "a".repeat(MAX_RKEY_BYTES))).is_none());
        assert!(
            escape(&format!("refs/heads/{}", "a/".repeat(MAX_RKEY_BYTES / 2))).is_none(),
            "each slash costs three characters"
        );
    }

    #[tokio::test]
    async fn a_landed_sha_outliving_its_report_keeps_its_stored_provenance() {
        let dir = tempfile::tempdir().unwrap();
        let layout = knot_git::Layout::new(dir.path());
        let repo = layout
            .create(&knot_types::RepoDid::new("did:plc:squid").unwrap())
            .unwrap();
        let signer = knot_runtime::K256Signer::from_slice(&[7u8; 32]).unwrap();
        futures::executor::block_on(crate::chain::initialize(
            &repo,
            &RepoDid::new("did:web:knot.example").unwrap(),
            &signer,
            &mut jacquard_common::types::tid::Ticker::new(),
            knot_types::UnixSeconds::new(1),
        ))
        .unwrap();
        let tip = chain::tip(&repo).unwrap().unwrap().git;
        let stored =
            RefRecord::new(tip, Some(&editor()), &[PushOption::new("skip-ci").unwrap()]).bytes();
        repo.update_ref(&RefUpdate::Create {
            name: knot_types::RefName::new("refs/heads/main".to_string()).unwrap(),
            new: tip,
        })
        .unwrap();
        let key = format!(
            "{GIT_REF_COLLECTION}/{}",
            escape("refs/heads/main").unwrap()
        );
        futures::executor::block_on(chain::sync(
            &repo,
            &RepoDid::new("did:web:knot.example").unwrap(),
            &RecordCollection::new(GIT_REF_COLLECTION).unwrap(),
            &BTreeMap::from([(
                MstKey::new(key.clone()).unwrap(),
                RecordBody::new(stored.clone()).unwrap(),
            )]),
            &signer,
            &mut jacquard_common::types::tid::Ticker::new(),
            knot_types::UnixSeconds::new(2),
        ))
        .unwrap();
        let name = knot_types::RefName::new("refs/heads/main".to_string()).unwrap();
        let applied = [RefUpdate::Delete {
            name: name.clone(),
            old: tip,
        }];
        let desired = desired_records(&repo, &applied, None, &[]).unwrap();
        assert_eq!(
            desired[key.as_str()].as_bytes(),
            stored,
            "the branch reappeared between the delete and the projection, so the push that owns this sha stays named"
        );
        let applied = [RefUpdate::Update {
            name,
            old: Oid::from_hex(&"cd".repeat(20)).unwrap(),
            new: Oid::from_hex(&"ef".repeat(20)).unwrap(),
        }];
        let desired = desired_records(&repo, &applied, None, &[]).unwrap();
        assert_eq!(
            desired[key.as_str()].as_bytes(),
            stored,
            "only a sha that landed can replace the stored provenance"
        );
    }
}
