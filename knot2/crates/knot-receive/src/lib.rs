//! # How we go about receiving a push!
//!
//! `land` will run the pack ingest and the pull-link lookup at the same time,
//! then will merge both into a single post-receive pass. Whatever the repo's
//! spindle says about the push comes last, and we only wait
//! `SPINDLE_REPLY_WAIT` for it.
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
//!     |                                and the spindle's reply slots
//!   wait for the spindle's replies
//!     |
//!   note this push for maintenance
//!     |
//!   frame report for the client
//! ```
//!
//! *Figure 1: the tasks of a push.*

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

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
    AccountDid, ActorId, AppviewEndpoint, Handle, KnotHostname, OwnerDid, PushOptions, RepoDid,
};
use tokio::sync::oneshot;

type Applied = Vec<RefUpdate>;

pub type SpindleReply = oneshot::Receiver<Option<String>>;

const SPINDLE_REPLY_WAIT: Duration = Duration::from_secs(2);
const MAX_SPINDLE_LINES: usize = 10;
const MAX_SPINDLE_CHARS: usize = 1000;

pub trait RefSurface: Send + Sync {
    fn project(
        &self,
        repo: &Repo,
        repo_did: &RepoDid,
        applied: &[RefUpdate],
        pusher: &AccountDid,
        options: &PushOptions,
    ) -> Vec<SpindleReply>;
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

    let (mut messages, replies) = match applied.is_empty() {
        true => (Vec::new(), Vec::new()),
        false => {
            let ci = ci_from_push_options(&outcome.push_options);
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
                let replies = match ref_surface.as_deref() {
                    Some(project) => {
                        project.project(&repo, &did, &applied, &committer, &push_options)
                    }
                    None => Vec::new(),
                };
                (messages.collect::<Vec<_>>(), replies)
            })
        }
        .await
        .unwrap_or_else(|error| {
            tracing::error!(repo = repo_did.as_str(), %error, "post-receive task panicked");
            (Vec::new(), Vec::new())
        }),
    };
    messages.extend(spindle_messages(replies).await);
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

pub fn ci_from_push_options(options: &PushOptions) -> Ci {
    let directives: Vec<PushDirective> = options
        .as_slice()
        .iter()
        .filter_map(|option| PushDirective::parse(option.as_str()))
        .collect();
    match directives.contains(&PushDirective::SkipCi) {
        true => Ci::Skip,
        false => Ci::Compile {
            verbose: directives.contains(&PushDirective::VerboseCi),
        },
    }
}

/// a spindle can send anything, keep only plain printable lines before it reaches a terminal
async fn spindle_messages(replies: Vec<SpindleReply>) -> Vec<String> {
    let deadline = tokio::time::Instant::now() + SPINDLE_REPLY_WAIT;
    let mut said = Vec::new();
    for reply in replies {
        if let Ok(Ok(Some(text))) = tokio::time::timeout_at(deadline, reply).await
            && !said.contains(&text)
        {
            said.push(text);
        }
    }
    said.iter().flat_map(|text| terminal_lines(text)).collect()
}

fn terminal_lines(text: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut chars = text.chars().take(MAX_SPINDLE_CHARS).peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => skip_escape(&mut chars),
            '\n' => plain.push(c),
            c if c.is_control() => {}
            c => plain.push(c),
        }
    }
    plain
        .lines()
        .take(MAX_SPINDLE_LINES)
        .map(str::to_string)
        .collect()
}

// csi runs to a final byte in @..~, osc to bel or esc \, anything else is one char
fn skip_escape(chars: &mut std::iter::Peekable<impl Iterator<Item = char>>) {
    match chars.next() {
        Some('[') => {
            chars.find(|c| ('@'..='~').contains(c));
        }
        Some(']') => {
            if chars.find(|c| matches!(c, '\u{7}' | '\u{1b}')) == Some('\u{1b}') {
                chars.next_if_eq(&'\\');
            }
        }
        _ => {}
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spindles_text_loses_escape_sequences_and_control_characters_but_keeps_its_lines() {
        let text = "-> \u{1b}[31;1mBrowse\u{1b}[0m CI logs:\r\n   ssh -t \u{1b}]8;;https://evil.test\u{7}here\u{1b}]8;;\u{1b}\\\u{7}\u{8}\u{9b}2J";
        assert_eq!(
            terminal_lines(text),
            ["-> Browse CI logs:", "   ssh -t here2J"]
        );
    }

    #[test]
    fn a_spindles_text_is_capped_in_lines_and_length() {
        let many = (0..50).map(|n| format!("line {n}\n")).collect::<String>();
        assert_eq!(terminal_lines(&many).len(), MAX_SPINDLE_LINES);
        let long = "x".repeat(5 * MAX_SPINDLE_CHARS);
        assert_eq!(terminal_lines(&long), ["x".repeat(MAX_SPINDLE_CHARS)]);
    }

    #[tokio::test]
    async fn each_distinct_spindle_message_is_printed_once_and_a_silent_spindle_is_not_waited_on() {
        let reply = |text: Option<&str>| {
            let (pusher, reply) = oneshot::channel();
            pusher.send(text.map(str::to_string)).unwrap();
            reply
        };
        let (_silent, hung) = oneshot::channel();
        let started = tokio::time::Instant::now();
        let lines = spindle_messages(vec![
            reply(Some("follow it")),
            reply(None),
            reply(Some("follow it")),
            hung,
            reply(Some("and this")),
        ])
        .await;
        assert_eq!(lines, ["follow it", "and this"]);
        assert!(started.elapsed() < SPINDLE_REPLY_WAIT + Duration::from_secs(1));
    }
}
