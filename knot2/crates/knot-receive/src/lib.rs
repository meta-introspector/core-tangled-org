//! # How we go about receiving a push!
//!
//! `land` will run the pack ingest and the pull-link lookup at the same time,
//! then will merge both into a single post-receive pass.
//! The pack receiver seals each applied ref-update while the ref lock is held,
//! so post-receive sees exactly the updates that moved a ref, in ref order.
//!
//! ```text
//!   request task                       blocking pool
//!   ---------------------------------  ------------------------------
//!   read the push preamble
//!     |
//!     +---- spawn -------------------> open repo
//!     |                                  |
//!   creates a branch? no -> no link    receive pack
//!     | yes                              |
//!   look up pull link                  seal: collect applied updates
//!     | repo-DID -> owner, rkey, handle  |
//!     v                                  v
//!   join <---------------------------- updates handed back sealed
//!     |
//!   any refs applied? no -> no messages
//!     | yes
//!   owner & rkey for this repo-DID
//!     |
//!   ci flags from push options
//!     |
//!     +---- spawn -------------------> ack lines
//!     |                                  |
//!     |                                post_receive runs per update,
//!     v                                  then the ref projection
//!   messages <------------------------ ..and returns its messages
//!     |
//!   note this push for maintenance
//!     |
//!   frame report for the client
//! ```
//!
//! *Figure 1: the tasks of a push.*

use std::cell::RefCell;
use std::sync::Arc;

use knot_atproto::Atproto;
use knot_cob::CobHome;
use knot_git::{Layout, RefUpdate, Repo};
use knot_index::{Index, Resolved};
use knot_maintenance::{MaintenanceHandle, PushBytes};
use knot_messages::{Catalog, PushAckKey, count_refs};
use knot_pack::{
    PackError, PackLimits, PushGuard, ReceiveOutcome, ReceivedPack, frame_report,
    receive_pack_guarded_streamed, receive_preflight,
};
use knot_postreceive::{Actor, Ci, OwnerLabel, PullLink, post_receive};
use knot_resource::ResolveSlots;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{
    AccountDid, ActorId, AppviewEndpoint, CiLogsAddr, Handle, KnotHostname, OwnerDid, PushOptions,
    RepoDid,
};

type Applied = Vec<RefUpdate>;

pub trait RefSurface: Send + Sync {
    fn project(
        &self,
        repo: &Repo,
        repo_did: &RepoDid,
        applied: &[RefUpdate],
        pusher: &AccountDid,
        options: &PushOptions,
    );
}

pub struct Push<'a, H: HttpTransport, C: Clock> {
    pub layout: &'a Layout,
    pub repo_did: &'a RepoDid,
    pub received: ReceivedPack,
    pub limits: PackLimits,
    pub knot_actor: ActorId,
    pub committer: AccountDid,
    pub index: &'a Index,
    pub atproto: &'a Atproto<H, C>,
    pub resolve_slots: &'a ResolveSlots,
    pub appview: &'a AppviewEndpoint,
    pub maintenance: &'a MaintenanceHandle,
    pub hostname: &'a KnotHostname,
    pub ci_logs: Option<CiLogsAddr>,
    pub catalog: Arc<Catalog>,
    pub ref_surface: Option<Arc<dyn RefSurface>>,
}

pub async fn land<H: HttpTransport, C: Clock>(push: Push<'_, H, C>) -> Result<Vec<u8>, PackError> {
    let Push {
        layout,
        repo_did,
        received,
        limits,
        knot_actor,
        committer,
        index,
        atproto,
        resolve_slots,
        appview,
        maintenance,
        hostname,
        catalog,
        ci_logs,
        ref_surface,
    } = push;

    let preflight = receive_preflight(received.preamble());
    let body_len = received.len();
    let home = CobHome::from(repo_did);

    let receive = {
        let layout = layout.clone();
        let did = repo_did.clone();
        let catalog = Arc::clone(&catalog);
        tokio::task::spawn_blocking(
            move || -> Result<(Repo, ReceiveOutcome, Applied), PackError> {
                let repo = layout.open(&did)?;
                let guard = PushGuard {
                    cob_authority: knot_actor,
                    home,
                    messages: Arc::clone(&catalog),
                };
                let stash: RefCell<Applied> = RefCell::new(Vec::new());
                let seal = |updates: &[RefUpdate]| {
                    updates
                        .iter()
                        .for_each(|update| stash.borrow_mut().push(update.clone()));
                };
                let outcome = receive_pack_guarded_streamed(
                    &repo,
                    &received,
                    &limits,
                    &guard,
                    &seal,
                    &catalog.reject,
                )?;
                Ok((repo, outcome, stash.into_inner()))
            },
        )
    };
    let pull = async {
        match preflight.creates_branch {
            true => resolve_pull_link(index, atproto, resolve_slots, appview, repo_did).await,
            false => None,
        }
    };
    let (received, pull) = tokio::join!(receive, pull);
    let (repo, outcome, applied) = match received {
        Ok(Ok(triple)) => triple,
        Ok(Err(error)) => return Err(error),
        Err(_) => return Err(PackError::Pack("receive-pack task panicked".to_string())),
    };

    let messages = match applied.is_empty() {
        true => Vec::new(),
        false => {
            let ci = ci_from_push_options(&outcome.push_options, ci_logs.clone());
            let push_options = outcome.push_options.clone();
            let did = repo_did.clone();
            let catalog = Arc::clone(&catalog);
            let knot = hostname.clone();
            tokio::task::spawn_blocking(move || {
                if let Err(error) = repo.ensure_valid_head(&applied) {
                    tracing::warn!(
                        repo = did.as_str(),
                        %error,
                        "failed to ensure valid HEAD",
                    );
                }
                let actor = Actor {
                    committer: committer.clone(),
                    repo: did.clone(),
                };
                let ack = catalog.push.ack.lines(|key| match key {
                    PushAckKey::Knot => knot.as_str().to_string(),
                    PushAckKey::Refs => count_refs(applied.len()),
                });
                let messages = ack.into_iter().chain(post_receive(
                    &repo,
                    &actor,
                    &applied,
                    &ci,
                    pull.as_ref(),
                    &catalog.push,
                ));
                if let Some(project) = ref_surface.as_deref() {
                    project.project(&repo, &did, &applied, &committer, &push_options);
                }
                messages.collect::<Vec<_>>()
            })
        }
        .await
        .unwrap_or_else(|error| {
            tracing::error!(repo = repo_did.as_str(), %error, "post-receive task panicked");
            Vec::new()
        }),
    };
    maintenance.note_push(repo_did, PushBytes::new(body_len as u64));
    Ok(frame_report(&outcome.report, &messages, outcome.side_band))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PushDirective {
    SkipCi,
    VerboseCi,
}

impl PushDirective {
    fn parse(option: &str) -> Option<Self> {
        match option {
            "skip-ci" | "ci-skip" => Some(Self::SkipCi),
            "verbose-ci" | "ci-verbose" => Some(Self::VerboseCi),
            _ => None,
        }
    }
}

pub fn ci_from_push_options(options: &PushOptions, logs: Option<CiLogsAddr>) -> Ci {
    let directives: Vec<PushDirective> = options
        .as_slice()
        .iter()
        .filter_map(|option| PushDirective::parse(option.as_str()))
        .collect();
    match directives.contains(&PushDirective::SkipCi) {
        true => Ci::Skip,
        false => Ci::Compile {
            logs,
            verbose: directives.contains(&PushDirective::VerboseCi),
        },
    }
}

async fn resolve_pull_link<H: HttpTransport, C: Clock>(
    index: &Index,
    atproto: &Atproto<H, C>,
    resolve_slots: &ResolveSlots,
    appview: &AppviewEndpoint,
    repo_did: &RepoDid,
) -> Option<PullLink> {
    let owner = match index.owner_of(repo_did) {
        Resolved::Ready(Some(owner)) => owner,
        _ => return None,
    };
    let rkey = match index.rkey_of(repo_did) {
        Resolved::Ready(Some(rkey)) => rkey,
        _ => return None,
    };
    Some(PullLink {
        appview: appview.clone(),
        owner: resolve_owner_label(atproto, resolve_slots, &owner).await,
        rkey,
    })
}

async fn resolve_owner_label<H: HttpTransport, C: Clock>(
    atproto: &Atproto<H, C>,
    resolve_slots: &ResolveSlots,
    owner: &OwnerDid,
) -> OwnerLabel {
    let did = AccountDid::from(owner.clone());
    match resolve_handle(atproto, resolve_slots, &did).await {
        Some(handle) => OwnerLabel::Handle(handle),
        None => OwnerLabel::Did(owner.clone()),
    }
}

pub async fn resolve_handle<H: HttpTransport, C: Clock>(
    atproto: &Atproto<H, C>,
    resolve_slots: &ResolveSlots,
    did: &AccountDid,
) -> Option<Handle> {
    let _permit = resolve_slots.try_acquire()?;
    let identity = atproto.resolve_identity(did).await.ok()?;
    identity.primary_handle().cloned()
}
