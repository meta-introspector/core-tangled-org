use std::sync::Arc;

use axum::response::Response;

use knot_acl::{KnotAcl, ReadGrant, Viewer, can_manage_collaborators};
use knot_cob::{CobHome, CobStore};
use knot_cobs::{CollaboratorsChange, CollaboratorsCob, Grant, Removal};
use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::{AccountDid, RepoDid, UnixSeconds};

use crate::cob::{Authorized, grant_list_apply};
use crate::error::XrpcError;
use crate::{XrpcState, ok_empty, run_blocking};

fn registered_owner<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    repo: &RepoDid,
) -> Result<knot_types::OwnerDid, XrpcError> {
    match state.index.owner_of(repo) {
        Resolved::Ready(Some(owner)) => Ok(owner),
        Resolved::Ready(None) => Err(XrpcError::not_found(
            "repository isn't registered on this knot",
        )),
        Resolved::Warming => Err(crate::reads::warming()),
    }
}

fn require_owner<H: HttpTransport, C: Clock>(
    state: &XrpcState<H, C>,
    actor: &AccountDid,
    viewer: &Viewer,
    repo: &RepoDid,
) -> Result<(knot_types::OwnerDid, ReadGrant), XrpcError> {
    let grant = crate::reads::require_hosted(state, repo.clone(), viewer)?;
    let owner = registered_owner(state, repo)?;
    let acl = KnotAcl::new(&state.admins, state.admission, &state.index);
    if can_manage_collaborators(&acl, actor, repo).is_allowed() {
        Ok((owner, grant))
    } else {
        Err(XrpcError::forbidden(
            "only repository owner may manage collaborators",
        ))
    }
}

pub(crate) async fn collaborator_add<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    viewer: &Viewer,
    repo: &RepoDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    let (owner, grant) = require_owner(state, actor, viewer, repo)?;
    let now = state.now();
    commit_collaborators(
        state,
        grant,
        owner,
        Change::Add(Grant {
            subject,
            added_by: actor.clone(),
            created_at: now,
        }),
        now,
    )
    .await
    .map(|_| ())
}

pub(crate) struct Revocation {
    subject: AccountDid,
    actor: AccountDid,
}

impl Revocation {
    pub(crate) fn subject(&self) -> &AccountDid {
        &self.subject
    }

    pub(crate) fn actor(&self) -> &AccountDid {
        &self.actor
    }
}

enum Change {
    Add(Grant),
    Remove(Revocation),
}

impl Change {
    fn subject(&self) -> &AccountDid {
        match self {
            Self::Add(grant) => &grant.subject,
            Self::Remove(revocation) => revocation.subject(),
        }
    }
}

async fn commit_collaborators<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    grant: ReadGrant,
    owner: knot_types::OwnerDid,
    change: Change,
    now: UnixSeconds,
) -> Result<Response, XrpcError> {
    let signer = state.secrets.signer(&state.knot_did)?;
    let repos = state.repos.clone();
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let surfaces = Arc::clone(state);
    run_blocking(move || {
        let repo = grant.repo();
        let _guard = cob_locks.repo(repo);
        owner_unmoved(&index, repo, &owner)?;
        if owner.is(change.subject()) {
            return Ok(());
        }
        let git = repos.open(&grant)?;
        let change = match change {
            Change::Add(grant) => match index.is_blocked(&grant.subject) {
                Resolved::Ready(false) => CollaboratorsChange::Add(grant),
                Resolved::Ready(true) => {
                    return Err(XrpcError::forbidden(
                        "that account is banned from this knot, so it can't be a collaborator",
                    ));
                }
                Resolved::Warming => return Err(crate::reads::warming_for("blocklist")),
            },
            Change::Remove(revocation) => {
                index.ensure_collaborators(repo)?;
                crate::social::erase_indexers_of_leaving_collaborator(
                    &surfaces,
                    &git,
                    &grant,
                    &signer,
                    &revocation,
                    now,
                )?;
                let subject = revocation.subject;
                crate::grants::sync_collaborators(&surfaces, &git, repo, Some(&subject)).map_err(
                    |error| {
                        XrpcError::internal(format!(
                            "{subject}'s collaborator record on {repo} wouldn't go, so they stay a \
                             collaborator: {error}"
                        ))
                    },
                )?;
                CollaboratorsChange::Remove(Removal { subject })
            }
        };
        grant_list_apply::<CollaboratorsCob>(
            &CobStore::new(&git),
            &CobHome::from(repo),
            Authorized::by_decree(change),
            &signer,
            now,
        )?;
        index.refresh_collaborators(repo)?;
        crate::grants::noted(
            crate::grants::sync_collaborators(&surfaces, &git, repo, None),
            knot_record::grant::GrantCollection::Collaborator,
        );
        Ok(())
    })
    .await?;

    Ok(ok_empty())
}

fn owner_unmoved(
    index: &knot_index::Index,
    repo: &RepoDid,
    owner: &knot_types::OwnerDid,
) -> Result<(), XrpcError> {
    match index.owner_of(repo) {
        Resolved::Ready(Some(current)) if current == *owner => Ok(()),
        _ => Err(XrpcError::conflict(
            "repository is no longer registered to owner who authorized this request",
        )),
    }
}

// one repo that fails doesn't stop the others. the ban is already committed,
// and the cascade picks up what failed
pub(crate) async fn remove_everywhere<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    banned: Vec<AccountDid>,
) -> Result<(), XrpcError> {
    let index = Arc::clone(&state.index);
    let cob_locks = Arc::clone(&state.cob_locks);
    let (collaborating, mut failed) = run_blocking(move || {
        let (mut collaborating, mut failed) = (Vec::new(), None);
        for repo in index.hosted_repos()? {
            // under the lock, an add that's halfway through is either visible here or will see the ban
            let _guard = cob_locks.repo(&repo);
            if let Err(error) = index.ensure_collaborators(&repo) {
                failed.get_or_insert(XrpcError::from(error));
                continue;
            }
            for subject in &banned {
                match index.effective_collaborator(&repo, subject) {
                    Resolved::Ready(true) => collaborating.push((repo.clone(), subject.clone())),
                    Resolved::Ready(false) => {}
                    Resolved::Warming => {
                        failed.get_or_insert(crate::reads::warming_for("collaborators"));
                    }
                }
            }
        }
        Ok((collaborating, failed))
    })
    .await?;
    for (repo, subject) in collaborating {
        let removed = async {
            let owner = registered_owner(state, &repo)?;
            commit_collaborators(
                state,
                ReadGrant::internal(repo.clone()),
                owner,
                Change::Remove(Revocation {
                    subject: subject.clone(),
                    actor: AccountDid::new(state.knot_did.as_str()).expect("the knot has a DID"),
                }),
                state.now(),
            )
            .await
        }
        .await;
        if let Err(error) = removed {
            tracing::warn!(
                repo = repo.as_str(),
                subject = subject.as_str(),
                %error,
                "a banned collaborator wasn't removed yet, the ban cascade retries it"
            );
            failed.get_or_insert(error);
        }
    }
    failed.map_or(Ok(()), Err)
}

pub(crate) async fn collaborator_remove<H: HttpTransport, C: Clock>(
    state: &Arc<XrpcState<H, C>>,
    actor: &AccountDid,
    viewer: &Viewer,
    repo: &RepoDid,
    subject: AccountDid,
) -> Result<(), XrpcError> {
    let (owner, grant) = require_owner(state, actor, viewer, repo)?;

    commit_collaborators(
        state,
        grant,
        owner,
        Change::Remove(Revocation {
            subject,
            actor: actor.clone(),
        }),
        state.now(),
    )
    .await
    .map(|_| ())
}
