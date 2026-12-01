use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use jacquard_common::DefaultStr;
use jacquard_common::types::did::Did;
use parking_lot::Mutex;

const SERVED: u8 = 1;
const SEALED: u8 = 2;

pub type Updating = (Did<DefaultStr>, Did<DefaultStr>);

tokio::task_local! {
    static SCOPE: Arc<AtomicU8>;
    static UPDATING: Arc<Mutex<Vec<Updating>>>;
}

/// once `work` returns nobody is admitted unless `work` admitted someone. a lazy body or a
/// `tokio::spawn` admits nobody at all unless it runs through [`ServedScope::carry`]
pub async fn track_served<F: Future>(work: F) -> (F::Output, bool) {
    let scope = Arc::new(AtomicU8::new(0));
    let output = SCOPE.scope(scope.clone(), work).await;
    let state = scope.fetch_or(SEALED, Ordering::Relaxed);
    (output, state & SERVED != 0)
}

/// members locked out only by a roster change, worth asking again once it settles
pub async fn track_updating<F: Future>(work: F) -> (F::Output, Vec<Updating>) {
    let updating = Arc::default();
    let output = UPDATING.scope(Arc::clone(&updating), work).await;
    let updating = std::mem::take(&mut *updating.lock());
    (output, updating)
}

/// the scope of the running request, captured while its handler runs
#[derive(Clone)]
pub struct ServedScope(Option<Arc<AtomicU8>>, Option<Arc<Mutex<Vec<Updating>>>>);

impl ServedScope {
    pub fn current() -> Self {
        Self(
            SCOPE.try_with(Arc::clone).ok(),
            UPDATING.try_with(Arc::clone).ok(),
        )
    }

    pub async fn carry<F: Future>(self, work: F) -> F::Output {
        let work = async move {
            match self.1 {
                Some(updating) => UPDATING.scope(updating, work).await,
                None => work.await,
            }
        };
        match self.0 {
            Some(scope) => SCOPE.scope(scope, work).await,
            None => work.await,
        }
    }
}

pub(crate) fn updating(repo: &Did<DefaultStr>, viewer: &Did<DefaultStr>) {
    let _ = UPDATING.try_with(|updating| updating.lock().push((repo.clone(), viewer.clone())));
}

// once sealed the headers are out, only an answer that is already no-store lets anyone in
pub(crate) fn admit() -> bool {
    SCOPE
        .try_with(|scope| {
            scope
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |state| {
                    (state & SEALED == 0).then_some(state | SERVED)
                })
                .map_or_else(|sealed| sealed & SERVED != 0, |_| true)
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_lookup_polled_after_the_seal_needs_an_earlier_admit() {
        let (unmarked, served) = track_served(async { ServedScope::current() }).await;
        assert!(!served);
        assert!(!unmarked.carry(async { admit() }).await);
        let (marked, served) = track_served(async {
            admit();
            ServedScope::current()
        })
        .await;
        assert!(served);
        assert!(marked.carry(async { admit() }).await);
    }

    #[tokio::test]
    async fn a_spawned_task_is_admitted_only_with_the_carried_scope() {
        let (bare, _) = track_served(async {
            admit();
            tokio::spawn(async { admit() }).await.unwrap()
        })
        .await;
        assert!(!bare);
        let (carried, served) = track_served(async {
            admit();
            tokio::spawn(ServedScope::current().carry(async { admit() }))
                .await
                .unwrap()
        })
        .await;
        assert!(carried && served);
    }
}
