use std::sync::Arc;

use knot_git::{RefUpdate, Repo};
use knot_record::chain;
use knot_record::git_ref::{self, GIT_REF_COLLECTION};
use knot_record::git_refs;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, Oid, PushOptions, RefName, RepoDid};

use crate::error::XrpcError;
use crate::run_blocking;
use crate::{XrpcState, firehose};

pub fn sync_refs<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    git: &Repo,
    did: &RepoDid,
    applied: &[RefUpdate],
    editor: Option<&AccountDid>,
    push_options: &PushOptions,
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
    let records = match git_ref::desired_records(git, applied, editor, push_options.as_slice()) {
        Ok(records) => records,
        Err(error) => {
            tracing::error!(
                repo = did.as_str(),
                %error,
                "the ref record set wouldn't build, a restart resyncs it"
            );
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
        match (chain::tip(git), records.is_empty() && refs_self.is_empty()) {
            (Ok(None), true) => Ok(Vec::new()),
            (Ok(None), false) => {
                let seeded = chain::in_tree(records.into_iter().chain(refs_self).collect());
                chain::materialize(git, did, &seeded, &signer, &mut emit, now).await
            }
            (Ok(Some(_)), _) => {
                let mut chunks = chain::sync(
                    git,
                    did,
                    std::slice::from_ref(
                        &knot_types::RecordCollection::new(GIT_REF_COLLECTION)
                            .expect("Git ref collection is valid nsid"),
                    ),
                    &chain::in_tree(records),
                    &signer,
                    &mut emit,
                    now,
                )
                .await?;
                chunks.extend(
                    chain::sync(
                        git,
                        did,
                        std::slice::from_ref(&git_refs::git_refs_collection()),
                        &chain::in_tree(refs_self),
                        &signer,
                        &mut emit,
                        now,
                    )
                    .await?,
                );
                Ok(chunks)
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
    actor: AccountDid,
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
        sync_refs(
            &state,
            &repo,
            &did,
            std::slice::from_ref(&update),
            Some(&actor),
            &PushOptions::default(),
        );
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
        sync_refs(
            &state,
            &repo,
            &target,
            std::slice::from_ref(&update),
            None,
            &PushOptions::default(),
        );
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
        sync_refs(&state, &repo, &target, &[], None, &PushOptions::default());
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
        sync_refs(&self.state, repo, repo_did, applied, Some(pusher), options);
        match self.state.secrets.signer(&self.state.knot_did) {
            Ok(signer) => firehose::publish_push(
                &self.state.firehose,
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
    }
}
