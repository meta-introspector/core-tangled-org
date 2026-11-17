use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

const SERVED: u8 = 1;
const SEALED: u8 = 2;

tokio::task_local! {
    static SCOPE: Arc<AtomicU8>;
}

/// once `work` returns nobody is admitted unless `work` admitted someone. a lazy body or a
/// `tokio::spawn` admits nobody at all unless it runs through [`ServedScope::carry`]
pub async fn track_served<F: Future>(work: F) -> (F::Output, bool) {
    let scope = Arc::new(AtomicU8::new(0));
    let output = SCOPE.scope(scope.clone(), work).await;
    let state = scope.fetch_or(SEALED, Ordering::Relaxed);
    (output, state & SERVED != 0)
}

/// the scope of the running request, taken while its handler runs
#[derive(Clone)]
pub struct ServedScope(Option<Arc<AtomicU8>>);

impl ServedScope {
    pub fn current() -> Self {
        Self(SCOPE.try_with(Arc::clone).ok())
    }

    pub async fn carry<F: Future>(self, work: F) -> F::Output {
        match self.0 {
            Some(scope) => SCOPE.scope(scope, work).await,
            None => work.await,
        }
    }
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
    async fn only_work_that_admits_is_served() {
        assert!(track_served(async { admit() }).await.1);
        assert!(!track_served(async {}).await.1);
    }

    #[test]
    fn nobody_is_admitted_outside_any_work() {
        assert!(!admit());
    }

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
