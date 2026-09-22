use axum::{
    Router,
    extract::MatchedPath,
    http::{Method, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use metrics::{counter, gauge, histogram};
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use std::sync::OnceLock;
use std::time::Instant;
use tracing::Instrument as _;

use crate::error::ErrorKind;

static PROMETHEUS_HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();

pub fn init_metrics() -> PrometheusHandle {
    let builder = PrometheusBuilder::new();
    let handle = builder
        .install_recorder()
        .expect("failed to install Prometheus recorder");

    PROMETHEUS_HANDLE.set(handle.clone()).ok();
    describe_metrics();

    handle
}

fn describe_metrics() {
    metrics::describe_counter!(
        "gitmirror_xrpc_requests_total",
        "Total number of XRPC requests"
    );
    metrics::describe_histogram!(
        "gitmirror_xrpc_duration_seconds",
        "XRPC request duration in seconds"
    );
    metrics::describe_gauge!(
        "gitmirror_xrpc_in_flight",
        "Number of XRPC requests currently being handled"
    );
    metrics::describe_gauge!(
        "gitmirror_blocking_queued",
        "Tasks waiting for a thread on the blocking pool"
    );
    metrics::describe_gauge!(
        "gitmirror_blocking_running",
        "Tasks currently occupying a thread on the blocking pool"
    );
    metrics::describe_histogram!(
        "gitmirror_blocking_queue_wait_seconds",
        "Time a task spent waiting for a blocking-pool thread"
    );
}

#[derive(Clone, Copy)]
pub(crate) enum BlockingKind {
    Git,
    Transport,
}

impl BlockingKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Transport => "transport",
        }
    }
}

struct RunningGuard(&'static str);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        gauge!("gitmirror_blocking_running", "kind" => self.0).decrement(1);
    }
}

pub(crate) async fn blocking<T>(
    kind: BlockingKind,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, tokio::task::JoinError>
where
    T: Send + 'static,
{
    let kind = kind.as_str();
    let queued_at = Instant::now();
    gauge!("gitmirror_blocking_queued", "kind" => kind).increment(1);

    #[allow(clippy::disallowed_methods)]
    tokio::task::spawn_blocking(move || {
        gauge!("gitmirror_blocking_queued", "kind" => kind).decrement(1);
        histogram!("gitmirror_blocking_queue_wait_seconds", "kind" => kind)
            .record(queued_at.elapsed().as_secs_f64());
        gauge!("gitmirror_blocking_running", "kind" => kind).increment(1);
        let _running = RunningGuard(kind);
        f()
    })
    .await
}

pub fn router() -> Router {
    Router::new().route("/metrics", get(metrics_handler))
}

pub async fn metrics_handler() -> impl IntoResponse {
    match PROMETHEUS_HANDLE.get() {
        Some(handle) => {
            handle.run_upkeep();
            (
                StatusCode::OK,
                [("content-type", "text/plain; version=0.0.4")],
                handle.render(),
            )
        }
        None => (
            StatusCode::INTERNAL_SERVER_ERROR,
            [("content-type", "text/plain")],
            "Metrics not initialized".to_string(),
        ),
    }
}

struct InFlightGuard {
    method: &'static str,
    path: String,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        gauge!(
            "gitmirror_xrpc_in_flight",
            "method" => self.method,
            "path" => self.path.clone()
        )
        .decrement(1);
    }
}

pub async fn metrics_middleware(request: Request<axum::body::Body>, next: Next) -> Response {
    let start = Instant::now();
    let method = normalize_method(request.method());
    let path = normalize_path(&request);

    let span = tracing::info_span!(
        "xrpc",
        method = %method,
        path = %path,
        repo = tracing::field::Empty,
        base_repo = tracing::field::Empty,
        status = tracing::field::Empty,
        error = tracing::field::Empty,
        duration_ms = tracing::field::Empty,
    );

    gauge!(
        "gitmirror_xrpc_in_flight",
        "method" => method,
        "path" => path.clone()
    )
    .increment(1);
    let _in_flight = InFlightGuard {
        method,
        path: path.clone(),
    };

    let response = next.run(request).instrument(span.clone()).await;

    let duration = start.elapsed().as_secs_f64();
    let status = response.status().as_u16().to_string();
    let error = response
        .extensions()
        .get::<ErrorKind>()
        .map_or("none", |kind| kind.0);

    counter!(
        "gitmirror_xrpc_requests_total",
        "method" => method,
        "path" => path.clone(),
        "status" => status.clone(),
        "error" => error
    )
    .increment(1);

    histogram!(
        "gitmirror_xrpc_duration_seconds",
        "method" => method,
        "path" => path
    )
    .record(duration);

    span.record("status", status.as_str());
    span.record("error", error);
    span.record("duration_ms", duration * 1e3);
    tracing::info!(parent: &span, "xrpc served");

    response
}

fn normalize_method(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::POST => "POST",
        _ => "other",
    }
}

fn normalize_path(request: &Request<axum::body::Body>) -> String {
    request
        .extensions()
        .get::<MatchedPath>()
        .map(|matched| matched.as_str().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}
