#![allow(unused)]
use std::sync::Arc;

use axum::extract::State;
use http::{HeaderMap, StatusCode};
use jacquard_axum::{ExtractXrpc, XrpcResponse};
use jacquard_common::types::ident::AtIdentifier;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{Oid, RefName, RepoDid};
use lexicons::sh_tangled::git::keep_commit::{self, KeepCommitSource};

use crate::error::XrpcError;
use crate::{XrpcState, run_blocking};

pub(crate) const KEEP_COMMIT_ROUTE: &str = "/xrpc/sh.tangled.git.keepCommit";

const KEEP_COMMIT_DENIED: &str = "only repository owner or a collaborator may execute keepCommit";

fn encode_ref_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '%' => out.push_str("%25"),
            ':' => out.push_str("%3A"),
            '~' => out.push_str("%7E"),
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn keep_ref(
    record_did: &str,
    address: &knot_types::RecordAddress,
    commit: Oid,
) -> Result<RefName, XrpcError> {
    RefName::new(format!(
        "refs/tngl/keep/{}/{}/{}/{}",
        encode_ref_component(record_did),
        address.collection().as_str(),
        encode_ref_component(address.rkey().as_str()),
        commit,
    ))
    .map_err(|_e| {
        XrpcError::from_status(
            StatusCode::BAD_REQUEST,
            "record doesn't map to a usable ref name",
        )
    })
}

pub(crate) async fn keep_commit<H: HttpTransport, C: Clock>(
    State(state): State<Arc<XrpcState<H, C>>>,
    headers: HeaderMap,
    method: crate::Method,
    ExtractXrpc(input): ExtractXrpc<keep_commit::KeepCommitRequest>,
) -> Result<XrpcResponse<keep_commit::KeepCommitRequest>, XrpcError> {
    let actor = state.authenticate_write(&headers, &method).await?;
    let repo_did = RepoDid::new(input.repo.as_str()).map_err(|_e| {
        XrpcError::from_status(StatusCode::BAD_REQUEST, "repo should be valid DID")
    })?;

    let (AtIdentifier::Did(record_did), Some(record_collection), Some(record_rkey)) = (
        input.record.authority(),
        input.record.collection(),
        input.record.rkey(),
    ) else {
        return Err(XrpcError::from_status(
            StatusCode::BAD_REQUEST,
            "record should be an AT-URI pointing to a record",
        ));
    };

    crate::authorize_push(&state, &actor, &repo_did, KEEP_COMMIT_DENIED).await?;

    let commit = match input.source {
        KeepCommitSource::Commit(commit) => {
            let commit_id = Oid::from_hex(commit.oid.as_str()).map_err(|_e| {
                XrpcError::from_status(StatusCode::BAD_REQUEST, "commit.oid must be valid OID")
            })?;
            if input.repo == commit.repo {
                // no-op
            } else {
                // TODO: fetch `{commit.oid}` from `{commit.repo}`
                return Err(XrpcError::from_status(
                    StatusCode::BAD_REQUEST,
                    "importing source from external repo is not supported yet.",
                ));
            }

            Ok(commit_id)
        }
        _ => Err(XrpcError::from_status(
            StatusCode::BAD_REQUEST,
            "only 'commit' source is supported yet.",
        )),
    }?;

    // set `refs/tngl/keep/{did}/{collection}/{rkey}/{oid}` to `{oid}`
    let layout = state.layout.clone();
    let opened = repo_did.clone();
    let address = knot_types::RecordAddress::new(
        knot_types::RecordCollection::new(record_collection.as_str()).map_err(|_e| {
            XrpcError::from_status(
                StatusCode::BAD_REQUEST,
                "record collection isn't a valid NSID",
            )
        })?,
        knot_types::RecordRkey::new(record_rkey.as_str()).map_err(|_e| {
            XrpcError::from_status(StatusCode::BAD_REQUEST, "record key isn't a usable rkey")
        })?,
    );
    let ref_name = keep_ref(record_did.as_str(), &address, commit)?;
    run_blocking(move || {
        let repo = layout.open(&opened)?;
        repo.set_reference(&ref_name, commit)?;
        Ok(())
    })
    .await?;

    Ok(XrpcResponse(keep_commit::KeepCommitOutput {
        commit: commit.to_hex().into(),
        ..Default::default()
    }))
}

#[cfg(test)]
mod tests {
    use super::encode_ref_component;
    use knot_types::RefName;

    const OID: &str = "81158e200ff7e520a20b5e7505960cee4f35e4b3";

    fn keep_ref(did: &str, collection: &str, rkey: &str) -> String {
        format!(
            "refs/tngl/keep/{}/{}/{}/{OID}",
            encode_ref_component(did),
            collection,
            encode_ref_component(rkey),
        )
    }

    #[test]
    fn keep_ref_for_a_did_and_tid_rkey_is_a_valid_ref_name() {
        let name = keep_ref(
            "did:plc:lpbyv7yk5vnegj63jmdwlxzx",
            "sh.tangled.repo.pull",
            "3ms6rk5d6gk22",
        );
        assert!(
            name.contains("did%3Aplc%3Alpbyv7yk5vnegj63jmdwlxzx"),
            "the did's colons must be encoded, got {name}"
        );
        assert!(RefName::new(&name).is_ok(), "{name} must be a valid ref");
    }

    #[test]
    fn keep_ref_for_a_vouch_whose_rkey_is_itself_a_did_is_valid() {
        let name = keep_ref(
            "did:plc:lpbyv7yk5vnegj63jmdwlxzx",
            "sh.tangled.graph.vouch",
            "did:plc:zgazxbjxy2dkmgqovbvbnxwx",
        );
        assert!(RefName::new(&name).is_ok(), "{name} must be a valid ref");
        assert!(!name.contains(':'), "no raw colon may survive, got {name}");
    }

    #[test]
    fn tilde_in_an_rkey_is_encoded() {
        let name = keep_ref("did:plc:alice", "sh.tangled.string", "a~b");
        assert!(name.contains("a%7Eb"), "got {name}");
        assert!(RefName::new(&name).is_ok(), "{name} must be a valid ref");
    }

    #[test]
    fn encoding_is_injective() {
        assert_ne!(
            encode_ref_component("did:web:foo:bar"),
            encode_ref_component("did:web:foo-bar")
        );
        assert_ne!(encode_ref_component("a%3Ab"), encode_ref_component("a:b"));
        assert_eq!(encode_ref_component("a%3Ab"), "a%253Ab");
    }

    #[test]
    fn structurally_invalid_rkey_is_rejected_rather_than_reaching_git() {
        let name = keep_ref("did:plc:alice", "sh.tangled.string", "a..b");
        assert!(RefName::new(&name).is_err(), "{name} must be rejected");
    }
}
