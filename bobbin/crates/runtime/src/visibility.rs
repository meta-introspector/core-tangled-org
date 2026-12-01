use std::future::Future;
use std::sync::{Arc, OnceLock};

use tracing::{Instrument as _, Span};

pub const KEY: &str = "tangled.visibility";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Unknown,
    Public,
    Private,
}

impl Visibility {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Public => "public",
            Self::Private => "private",
        }
    }

    pub fn current() -> Self {
        REQUEST.try_with(Scope::visibility).unwrap_or_default()
    }

    pub fn resolve(self) {
        let _ = REQUEST.try_with(|scope| scope.resolve(self));
    }
}

tokio::task_local! {
    static REQUEST: Scope;
}

#[derive(Clone)]
pub struct Scope {
    span: Span,
    visibility: Arc<OnceLock<Visibility>>,
}

impl Scope {
    pub fn new(span: Span) -> Self {
        Self {
            span,
            visibility: Arc::default(),
        }
    }

    pub fn visibility(&self) -> Visibility {
        self.visibility.get().copied().unwrap_or_default()
    }

    fn resolve(&self, visibility: Visibility) {
        // record only a settled answer because the otlp bridge appends span attributes instead of replacing them
        if visibility != Visibility::Unknown && self.visibility.set(visibility).is_ok() {
            self.span.record(KEY, visibility.as_str());
        }
    }

    pub async fn run<F: Future>(&self, work: F) -> F::Output {
        REQUEST.scope(self.clone(), work).await
    }

    pub fn carry_stream<S: futures::Stream>(work: S) -> impl futures::Stream<Item = S::Item> {
        let scope = REQUEST.try_with(Clone::clone).ok();
        let span = Span::current();
        let mut work = Box::pin(work);
        futures::stream::poll_fn(move |cx| {
            span.in_scope(|| match &scope {
                Some(scope) => REQUEST.sync_scope(scope.clone(), || work.as_mut().poll_next(cx)),
                None => work.as_mut().poll_next(cx),
            })
        })
    }

    pub fn carry_future<F: Future>(work: F) -> impl Future<Output = F::Output> {
        let scope = REQUEST.try_with(Clone::clone).ok();
        async move {
            match scope {
                Some(scope) => scope.run(work).await,
                None => work.await,
            }
        }
        .in_current_span()
    }

    pub fn carry_blocking<F, T>(work: F) -> impl FnOnce() -> T
    where
        F: FnOnce() -> T,
    {
        let scope = REQUEST.try_with(Clone::clone).ok();
        let span = Span::current();
        move || {
            span.in_scope(|| match scope {
                Some(scope) => REQUEST.sync_scope(scope, work),
                None => work(),
            })
        }
    }
}

#[cfg(feature = "otlp")]
#[derive(Debug)]
pub struct UnknownLogVisibility;

#[cfg(feature = "otlp")]
impl opentelemetry_sdk::logs::LogProcessor for UnknownLogVisibility {
    fn emit(
        &self,
        record: &mut opentelemetry_sdk::logs::SdkLogRecord,
        _scope: &opentelemetry::InstrumentationScope,
    ) {
        use opentelemetry::logs::LogRecord as _;

        if !record.attributes_iter().any(|(key, _)| key.as_str() == KEY) {
            record.add_attribute(KEY, Visibility::Unknown.as_str());
        }
    }

    fn force_flush(&self) -> opentelemetry_sdk::error::OTelSdkResult {
        Ok(())
    }

    fn shutdown_with_timeout(
        &self,
        _timeout: std::time::Duration,
    ) -> opentelemetry_sdk::error::OTelSdkResult {
        Ok(())
    }
}
