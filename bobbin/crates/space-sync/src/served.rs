use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

tokio::task_local! {
    static SERVED: Arc<AtomicBool>;
}

/// a mark from a `tokio::spawn` inside `work` is dropped, task locals don't follow it
pub async fn track_served<F: Future>(work: F) -> (F::Output, bool) {
    let served = Arc::new(AtomicBool::new(false));
    let output = SERVED.scope(served.clone(), work).await;
    (output, served.load(Ordering::Relaxed))
}

pub(crate) fn mark_served() {
    let _ = SERVED.try_with(|served| served.store(true, Ordering::Relaxed));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_work_that_marks_is_served() {
        assert!(track_served(async { mark_served() }).await.1);
        assert!(!track_served(async {}).await.1);
    }

    #[test]
    fn marking_outside_any_work_is_harmless() {
        mark_served();
    }
}
