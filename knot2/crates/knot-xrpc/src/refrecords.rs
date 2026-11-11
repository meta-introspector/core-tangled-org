use std::sync::{Arc, PoisonError};

use knot_cob2::Committed;
use knot_index::{RepoIndex, chain_address};

use knot_acl::ReadGrant;
use knot_git::{RefClass, RefUpdate, Repo};
use knot_record::git_refs;
use knot_record::manifest::{MANIFEST_RKEY, manifest_collection};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{
    AccountDid, ObjectFormat, PushOptions, RecordAddress, RecordBody, RecordRkey, RepoDid,
    ServiceDid, UnixSeconds,
};

use crate::error::XrpcError;
use crate::run_blocking;
use crate::{XrpcState, firehose};

pub fn sync_refs<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    applied: &[RefUpdate],
) -> Option<Committed> {
    try_sync_refs(state, &*firehose::feed_of(state, did), git, did, applied).unwrap_or_else(
        |error| {
            out_of_step(did, &error);
            None
        },
    )
}

pub(crate) fn try_sync_refs<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    feed: &dyn firehose::Feed,
    git: &Repo,
    did: &RepoDid,
    applied: &[RefUpdate],
) -> Result<Option<Committed>, XrpcError> {
    let _guard = state.cob_locks.repo(did);
    let now = state.now();
    let signer = state.secrets.signer(&state.knot_did)?;
    let refs_self = git_refs::desired_record(git)?;
    let mut emit = feed.emit(did, now);
    let Some(committed) = write_refs(
        &state.repo_indexes,
        &mut *emit,
        did,
        refs_self,
        &signer,
        now,
    )?
    else {
        return Ok(None);
    };
    firehose::publish_commit(emit, did, &committed);
    if committed.since.is_none() || applied.is_empty() {
        feed.publish_sync(did, &committed.rev, &committed.commit, now);
    }
    Ok(Some(committed))
}

fn write_refs(
    repo_indexes: &knot_acl::RepoIndexes,
    emit: &mut dyn firehose::ChainEmit,
    repo: &RepoDid,
    desired: Option<RecordBody>,
    signer: &dyn Signer,
    now: UnixSeconds,
) -> Result<Option<Committed>, XrpcError> {
    let handle = repo_indexes.of(&ReadGrant::internal(repo.clone()))?;
    let mut guard = handle.lock().unwrap_or_else(PoisonError::into_inner);
    let RepoIndex { store, mst, .. } = &mut *guard;
    let address = chain_address(&git_refs::self_address());
    let tip = store
        .record_bytes_at_tip(&address)?
        .map(RecordBody::new)
        .transpose()?
        .map(|tip| tip.cid());
    if desired.as_ref().map(RecordBody::cid) == tip {
        return Ok(None);
    }
    let tip = tip.map(|tip| tip.cid());
    let mut tx = futures::executor::block_on(store.begin(mst))?;
    match desired {
        Some(body) => tx.put_bytes(address, tip, body.as_bytes())?,
        None => tx.delete(address, tip)?,
    }
    let committed = futures::executor::block_on(tx.commit(
        &repo.into(),
        &knot_record::CommitSigner::new(signer),
        |prev| knot_record::chain::Emit::rev(emit, prev),
        &crate::out::datetime_of(now),
    ))?;
    Ok(Some(committed))
}

fn out_of_step(did: &RepoDid, error: &dyn std::fmt::Display) {
    tracing::error!(
        repo = did.as_str(),
        %error,
        "chain fell out of step with refs, next push, or restart, resyncs that mr chain"
    );
}

pub(crate) async fn sync_after<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: &ReadGrant,
    update: RefUpdate,
) {
    if let Err(error) = sync_refs_blocking(state, grant, vec![update]).await {
        tracing::warn!(repo = grant.repo().as_str(), %error, "the deleted branch's repository wouldn't open for its ref-record pass");
    }
}

async fn sync_refs_blocking<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: &ReadGrant,
    updates: Vec<RefUpdate>,
) -> Result<(), XrpcError> {
    let state = Arc::clone(state);
    let grant = grant.clone();
    run_blocking(move || {
        let repo = state.repos.open(&grant)?;
        sync_refs(&state, &repo, grant.repo(), &updates);
        Ok(())
    })
    .await
}

pub struct RefProjection<H: HttpTransport, C: Clock> {
    pub state: Arc<XrpcState<H, C>>,
}

impl<H: HttpTransport, C: Clock> knot_receive::RefSurface for RefProjection<H, C> {
    fn project(
        &self,
        repo: &Repo,
        repo_did: &RepoDid,
        applied: &[RefUpdate],
        pusher: &AccountDid,
        options: &PushOptions,
    ) -> Vec<knot_receive::SpindleReply> {
        sync_refs(&self.state, repo, repo_did, applied);
        // queued, so it doesn't need the signer, the outbox signs per attempt
        let replies = notify_spindle(&self.state, repo, repo_did, applied, pusher, options);
        match self.state.secrets.signer(&self.state.knot_did) {
            Ok(signer) => firehose::feed_of(&self.state, repo_did).publish_push(
                repo_did,
                pusher,
                applied,
                options,
                &signer,
                self.state.now(),
            ),
            Err(error) => tracing::error!(
                repo = repo_did.as_str(),
                %error,
                "the signing key wouldn't load, so this push goes unannounced"
            ),
        }
        replies
    }
}

fn notify_spindle<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &Repo,
    did: &RepoDid,
    applied: &[RefUpdate],
    pusher: &AccountDid,
    options: &PushOptions,
) -> Vec<knot_receive::SpindleReply> {
    let spindle = match get_repo_spindle(repo) {
        Ok(Some(spindle)) => spindle,
        Ok(None) => return Vec::new(),
        Err(error) => {
            tracing::warn!(repo = did.as_str(), %error, "the manifest wouldn't read, so the spindle doesn't hear of this push");
            return Vec::new();
        }
    };
    let events: Vec<_> = applied
        .iter()
        .filter(|update| RefClass::of(update.name()) == RefClass::Public)
        .filter_map(|update| {
            let body = bounded_push_event_body(repo.object_format(), did, update, pusher, options)?;
            Some((update.name().as_str().to_string(), body))
        })
        .collect();
    state.outbox.enqueue_all(&spindle, did, events, state.now())
}

/// real events are a few hundred bytes, so this only bites ref names and push options built to bloat the queue
const MAX_EVENT_BYTES: usize = 8 * 1024;

fn bounded_push_event_body(
    format: ObjectFormat,
    did: &RepoDid,
    update: &RefUpdate,
    pusher: &AccountDid,
    options: &PushOptions,
) -> Option<serde_json::Value> {
    let fits = |body: &serde_json::Value| body.to_string().len() <= MAX_EVENT_BYTES;
    let body = push_event_body(format, did, update, pusher, options);
    if fits(&body) {
        return Some(body);
    }
    tracing::warn!(
        repo = did.as_str(),
        ref_name = update.name().as_str(),
        "the push options are too big to queue, so the spindle gets the push without them"
    );
    Some(push_event_body(
        format,
        did,
        update,
        pusher,
        &PushOptions::default(),
    ))
    .filter(fits)
}

fn push_event_body(
    format: ObjectFormat,
    did: &RepoDid,
    update: &RefUpdate,
    pusher: &AccountDid,
    options: &PushOptions,
) -> serde_json::Value {
    let transition = update.transition();
    let null = format.null_oid();
    let mut event = serde_json::json!({
        "$type": "org.tangled.event.push",
        "repo": did,
        "ref": update.name(),
        "oldSha": transition.old_oid().unwrap_or(null).to_hex(),
        "newSha": transition.new_oid().unwrap_or(null).to_hex(),
        "actor": pusher,
    });
    if !options.is_empty() {
        event["pushOptions"] = serde_json::json!(options);
    }
    serde_json::json!({ "repo": did, "event": event })
}

#[derive(serde::Deserialize)]
struct Manifest {
    spindle: Option<ServiceDid>,
}

pub(crate) fn get_repo_spindle(repo: &Repo) -> Result<Option<ServiceDid>, String> {
    let store = crate::atproto::chain_store(repo);
    let address = knot_index::chain_address(&RecordAddress::new(
        manifest_collection(),
        RecordRkey::new(MANIFEST_RKEY).expect("Manifest rkey is a valid record key"),
    ));
    let Some(bytes) = store
        .record_bytes_at_tip(&address)
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    serde_ipld_dagcbor::from_slice::<Manifest>(&bytes)
        .map(|manifest| manifest.spindle)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use knot_types::{Oid, PushOption, RefName};

    use super::*;

    fn body(options: &[&str]) -> serde_json::Value {
        let update = RefUpdate::Create {
            name: RefName::new("refs/heads/main").unwrap(),
            new: Oid::from_hex(&"ab".repeat(20)).unwrap(),
        };
        let options = PushOptions::new(options.iter().map(|o| PushOption::new(*o).unwrap()));
        push_event_body(
            ObjectFormat::SHA1,
            &RepoDid::new("did:plc:squid").unwrap(),
            &update,
            &AccountDid::new("did:plc:pusher").unwrap(),
            &options,
        )
    }

    #[test]
    fn push_event_names_the_pusher() {
        let event = &body(&[])["event"];
        assert_eq!(event["actor"], "did:plc:pusher");
        assert_eq!(event["ref"], "refs/heads/main");
    }

    #[test]
    fn push_event_omits_empty_push_options() {
        assert!(body(&[])["event"].get("pushOptions").is_none());
    }

    #[test]
    fn push_event_carries_push_options_in_order() {
        let event = &body(&["ci-skip", "foo=bar"])["event"];
        assert_eq!(
            event["pushOptions"],
            serde_json::json!(["ci-skip", "foo=bar"])
        );
    }

    fn bounded(ref_name: &str, options: &[&str]) -> Option<serde_json::Value> {
        let update = RefUpdate::Create {
            name: RefName::new(ref_name).unwrap(),
            new: Oid::from_hex(&"ab".repeat(20)).unwrap(),
        };
        let options = PushOptions::new(options.iter().map(|o| PushOption::new(*o).unwrap()));
        bounded_push_event_body(
            ObjectFormat::SHA1,
            &RepoDid::new("did:plc:squid").unwrap(),
            &update,
            &AccountDid::new("did:plc:pusher").unwrap(),
            &options,
        )
    }

    #[test]
    fn an_ordinary_push_event_keeps_its_options() {
        let event = &bounded("refs/heads/main", &["ci.skip"]).unwrap()["event"];
        assert_eq!(event["pushOptions"][0], "ci.skip");
    }

    #[test]
    fn bloated_push_options_are_dropped_but_the_event_stays() {
        let big = "x".repeat(1024);
        let options = vec![big.as_str(); 20];
        let event = &bounded("refs/heads/main", &options).unwrap()["event"];
        assert!(event.get("pushOptions").is_none());
        assert_eq!(event["ref"], "refs/heads/main");
    }

    #[test]
    fn a_ref_name_that_alone_blows_the_budget_is_skipped() {
        let name = format!("refs/heads/{}", "a".repeat(MAX_EVENT_BYTES));
        assert!(bounded(&name, &[]).is_none());
    }
}
