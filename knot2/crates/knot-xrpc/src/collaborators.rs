use std::sync::Arc;

use knot_index::Resolved;
use knot_runtime::{Clock, HttpTransport};
use knot_types::AccountDid;

use crate::error::XrpcError;
use crate::{XrpcState, run_blocking};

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
        let removed =
            crate::social::remove_banned_collaborator(state, repo.clone(), subject.clone()).await;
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
