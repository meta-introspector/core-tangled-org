use std::sync::Arc;

use jacquard_repo::storage::BlockStore;
use knot_atproto::ServiceAuth;
use knot_git::{RefClass, RefUpdate, Repo};
use knot_postreceive::Ci;
use knot_record::blocks::GitBlocks;
use knot_record::chain;
use knot_record::git_refs;
use knot_record::manifest::{MANIFEST_COLLECTION, MANIFEST_RKEY};
use knot_runtime::{Clock, HttpTransport, Signer};
use knot_types::{AccountDid, ObjectFormat, Oid, PushOptions, RefName, RepoDid, ServiceDid};

use crate::error::XrpcError;
use crate::run_blocking;
use crate::{XrpcState, firehose};

pub fn sync_refs<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    applied: &[RefUpdate],
) -> usize {
    let _guard = state.cob_locks.repo(did);
    let now = state.now();
    let signer = match state.secrets.signer(&state.knot_did) {
        Ok(signer) => signer,
        Err(error) => {
            tracing::error!(%error, "the signing key wouldn't load, so this repository's ref records stay unwritten");
            return 0;
        }
    };
    let refs_self = match git_refs::desired_record(git) {
        Ok(record) => record,
        Err(error) => {
            tracing::error!(
                repo = did.as_str(),
                %error,
                "the refs record wouldn't build, a restart resyncs it"
            );
            return 0;
        }
    };
    let mut emit = firehose::FirehoseEmit::new(&state.firehose, did, now);
    let chunks = match futures::executor::block_on(async {
        match (chain::tip(git), refs_self.is_empty()) {
            (Ok(None), true) => Ok(Vec::new()),
            (Ok(None), false) => {
                let seeded = chain::in_tree(refs_self);
                chain::materialize(git, did, &seeded, &signer, &mut emit, now).await
            }
            (Ok(Some(_)), _) => {
                chain::sync(
                    git,
                    did,
                    std::slice::from_ref(&git_refs::git_refs_collection()),
                    &chain::in_tree(refs_self),
                    &signer,
                    &mut emit,
                    now,
                )
                .await
            }
            (Err(error), _) => Err(error),
        }
    }) {
        Ok(chunks) => match emit.finish() {
            Ok(()) => chunks,
            Err(error) => {
                out_of_step(did, &error);
                return 0;
            }
        },
        Err(error) => {
            drop(emit);
            out_of_step(did, &error);
            return 0;
        }
    };
    let catch_up = applied.is_empty() && !chunks.is_empty();
    if chunks.first().is_some_and(|first| first.prev_rev.is_none()) || catch_up {
        let last = chunks
            .last()
            .expect("a non-empty chunk list has a last chunk");
        firehose::publish_sync(&state.firehose, did, &last.rev, &last.commit, now);
    }
    chunks.len()
}

fn out_of_step(did: &RepoDid, error: &dyn std::fmt::Display) {
    tracing::error!(
        repo = did.as_str(),
        %error,
        "chain fell out of step with refs, next push, or restart, resyncs that mr chain"
    );
}

pub(crate) async fn seal_ref_move<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    did: RepoDid,
    refname: RefName,
    old: Option<Oid>,
    new: Oid,
    _actor: AccountDid,
) -> Result<(), XrpcError> {
    let layout = state.layout.clone();
    let state = Arc::clone(state);
    run_blocking(move || -> Result<(), XrpcError> {
        let repo = layout.open(&did)?;
        let update = match old {
            Some(old) => RefUpdate::Update {
                name: refname,
                old,
                new,
            },
            None => RefUpdate::Create { name: refname, new },
        };
        sync_refs(&state, &repo, &did, std::slice::from_ref(&update));
        Ok(())
    })
    .await
}

pub(crate) async fn sync_after<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    did: &RepoDid,
    update: RefUpdate,
) {
    let state = Arc::clone(state);
    let layout = state.layout.clone();
    let target = did.clone();
    if let Err(error) = run_blocking(move || -> Result<(), XrpcError> {
        let repo = layout.open(&target)?;
        sync_refs(&state, &repo, &target, std::slice::from_ref(&update));
        Ok(())
    })
    .await
    {
        tracing::warn!(repo = did.as_str(), %error, "the deleted branch's repository wouldn't open for its ref-record pass");
    }
}

pub(crate) async fn sync_default_branch<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    did: &RepoDid,
) {
    let state = Arc::clone(state);
    let layout = state.layout.clone();
    let target = did.clone();
    if let Err(error) = run_blocking(move || -> Result<(), XrpcError> {
        let repo = layout.open(&target)?;
        sync_refs(&state, &repo, &target, &[]);
        Ok(())
    })
    .await
    {
        tracing::warn!(repo = did.as_str(), %error, "the repository wouldn't open for its default-branch record pass");
    }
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
    ) {
        sync_refs(&self.state, repo, repo_did, applied);
        match self.state.secrets.signer(&self.state.knot_did) {
            Ok(signer) => {
                firehose::publish_push(
                    &self.state.firehose,
                    repo_did,
                    pusher,
                    applied,
                    options,
                    &signer,
                    self.state.now(),
                );
                notify_spindle(&self.state, repo, repo_did, applied, options, &signer);
            }
            Err(error) => tracing::error!(
                repo = repo_did.as_str(),
                %error,
                "the signing key wouldn't load, so this push goes unannounced"
            ),
        }
    }
}

fn notify_spindle<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    repo: &Repo,
    did: &RepoDid,
    applied: &[RefUpdate],
    options: &PushOptions,
    signer: &dyn Signer,
) {
    if matches!(knot_receive::ci_from_push_options(options, None), Ci::Skip) {
        return;
    }
    let spindle = match get_repo_spindle(repo) {
        Ok(Some(spindle)) => spindle,
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(repo = did.as_str(), %error, "the manifest wouldn't read, so the spindle doesn't hear of this push");
            return;
        }
    };
    let auth = ServiceAuth::new(signer, state.entropy.as_ref());
    for update in applied
        .iter()
        .filter(|update| RefClass::of(update.name()) == RefClass::Public)
    {
        let body = push_event_body(repo.object_format(), did, update, options);
        let sent = futures::executor::block_on(state.atproto.notify_spindle(
            &auth,
            &spindle,
            body.to_string().into(),
        ));
        match sent {
            // TODO: show spindle-provided friendly messsage about scheduled pipeline
            Ok(pipeline) => tracing::info!(
                repo = did.as_str(),
                ref_name = update.name().as_str(),
                spindle = spindle.as_str(),
                pipeline = pipeline.as_ref().map(|uri| uri.as_str()),
                "the spindle heard of the push"
            ),
            Err(error) => tracing::warn!(
                repo = did.as_str(),
                ref_name = update.name().as_str(),
                spindle = spindle.as_str(),
                %error,
                "the spindle didn't take the push event"
            ),
        }
    }
}

fn push_event_body(
    format: ObjectFormat,
    did: &RepoDid,
    update: &RefUpdate,
    _options: &PushOptions,
) -> serde_json::Value {
    let transition = update.transition();
    let null = format.null_oid();
    serde_json::json!({
        "repo": did,
        "event": {
            "$type": "org.tangled.event.push",
            "repo": did,
            "ref": update.name(),
            "oldSha": transition.old_oid().unwrap_or(null).to_hex(),
            "newSha": transition.new_oid().unwrap_or(null).to_hex(),
            // TODO: include push options
        },
    })
}

fn get_repo_spindle(repo: &Repo) -> Result<Option<ServiceDid>, String> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        spindle: Option<ServiceDid>,
    }
    let Some(tip) = chain::tip(repo).map_err(|error| error.to_string())? else {
        return Ok(None);
    };
    let key = format!("{MANIFEST_COLLECTION}/{MANIFEST_RKEY}");
    futures::executor::block_on(async {
        let Some(cid) = chain::load_tree(repo, &tip)
            .get(&key)
            .await
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let Some(bytes) = GitBlocks::at(repo, tip.blocks)
            .get(&cid)
            .await
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        serde_ipld_dagcbor::from_slice::<Manifest>(&bytes)
            .map(|manifest| manifest.spindle)
            .map_err(|error| error.to_string())
    })
}
