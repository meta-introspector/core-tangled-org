use axum::{
    Router,
    extract::MatchedPath,
    http::{Method, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use bobbin_runtime::visibility::{KEY as VISIBILITY, Scope as VisibilityScope, Visibility};
use metrics::{counter, gauge, histogram};
use metrics_exporter_prometheus::{Matcher, PrometheusBuilder, PrometheusHandle};
use std::sync::OnceLock;
use std::time::Instant;
use tracing::Instrument as _;

use crate::error::ErrorKind;

static PROMETHEUS_HANDLE: OnceLock<PrometheusHandle> = OnceLock::new();

const XRPC_DURATION_BUCKETS: &[f64] = &[
    0.00025, 0.0005, 0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
    30.0, 60.0,
];

const BLOCKING_WAIT_BUCKETS: &[f64] = &[
    0.00001, 0.000025, 0.00005, 0.0001, 0.00025, 0.0005, 0.001, 0.0025, 0.005, 0.01, 0.05, 0.25,
    1.0,
];

const COUNT_BUCKETS: &[f64] = &[1.0, 10.0, 100.0, 1e3, 1e4, 1e5, 1e6, 1e7];

const SYNC_TASK_DURATION_BUCKETS: &[f64] = &[
    0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0,
];

pub fn init_metrics() -> PrometheusHandle {
    let builder = PrometheusBuilder::new()
        .set_buckets_for_metric(
            Matcher::Full("gitmirror_xrpc_duration_seconds".to_owned()),
            XRPC_DURATION_BUCKETS,
        )
        .expect("xrpc duration buckets should not be empty")
        .set_buckets_for_metric(
            Matcher::Full("gitmirror_blocking_queue_wait_seconds".to_owned()),
            BLOCKING_WAIT_BUCKETS,
        )
        .expect("blocking wait buckets should not be empty")
        .set_buckets_for_metric(
            Matcher::Full("gitmirror_sync_task_duration_seconds".to_owned()),
            SYNC_TASK_DURATION_BUCKETS,
        )
        .expect("sync task duration buckets should not be empty")
        .set_buckets_for_metric(
            Matcher::Prefix("gitmirror_last_commit_".to_owned()),
            COUNT_BUCKETS,
        )
        .expect("count buckets should not be empty");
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
    metrics::describe_gauge!(
        "gitmirror_sync_repos",
        "Repos by sync state and whether they are due for a sync"
    );
    metrics::describe_gauge!("gitmirror_sync_in_flight", "Sync tasks currently running");
    metrics::describe_histogram!(
        "gitmirror_sync_task_duration_seconds",
        "Sync task duration in seconds"
    );
    metrics::describe_gauge!(
        "gitmirror_process_memory_bytes",
        "Resident memory of this process by kind"
    );
    metrics::describe_gauge!(
        "gitmirror_cgroup_memory_bytes",
        "Memory usage of this process's cgroup by kind"
    );
    metrics::describe_gauge!(
        "gitmirror_cgroup_memory_max_bytes",
        "Memory limit of this process's cgroup"
    );
    metrics::describe_gauge!(
        "gitmirror_last_commit_walks_running",
        "Last-commit walks currently running"
    );
    metrics::describe_counter!(
        "gitmirror_last_commit_walks_total",
        "Finished last-commit walks by outcome"
    );
    metrics::describe_histogram!(
        "gitmirror_last_commit_commits_walked",
        "Commits visited per last-commit walk"
    );
}

fn field(text: &str, key: &str) -> Option<f64> {
    text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        (words.next()? == key).then(|| words.next()?.parse().ok())?
    })
}

fn record_memory() {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for (key, kind) in [
            ("RssAnon:", "anon"),
            ("RssFile:", "file"),
            ("RssShmem:", "shmem"),
        ] {
            if let Some(kb) = field(&status, key) {
                gauge!("gitmirror_process_memory_bytes", "kind" => kind).set(kb * 1024.0);
            }
        }
    }

    let Some(dir) = std::fs::read_to_string("/proc/self/cgroup")
        .ok()
        .and_then(|cgroup| {
            let path = cgroup.lines().find_map(|line| line.strip_prefix("0::"))?;
            Some(format!("/sys/fs/cgroup{}", path.trim_end_matches('/')))
        })
    else {
        return;
    };
    let read = |file: &str| std::fs::read_to_string(format!("{dir}/{file}")).ok();

    if let Some(current) = read("memory.current").and_then(|v| v.trim().parse::<f64>().ok()) {
        gauge!("gitmirror_cgroup_memory_bytes", "kind" => "current").set(current);
    }
    if let Some(max) = read("memory.max").and_then(|v| v.trim().parse::<f64>().ok()) {
        gauge!("gitmirror_cgroup_memory_max_bytes").set(max);
    }
    if let Some(stat) = read("memory.stat") {
        for kind in [
            "anon",
            "file",
            "file_mapped",
            "active_file",
            "inactive_file",
        ] {
            if let Some(value) = field(&stat, kind) {
                gauge!("gitmirror_cgroup_memory_bytes", "kind" => kind).set(value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::field;

    #[test]
    fn field_matches_whole_key() {
        let stat = "anon_thp 7\nanon 4096\nfile 8\n";
        assert_eq!(field(stat, "anon"), Some(4096.0));
        assert_eq!(field("RssAnon:\t  123 kB\n", "RssAnon:"), Some(123.0));
        assert_eq!(field(stat, "shmem"), None);
    }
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

struct RunningGuard(metrics::Gauge);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.decrement(1);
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
    let visibility = Visibility::current().as_str();
    let queued = gauge!("gitmirror_blocking_queued", "kind" => kind, VISIBILITY => visibility);
    queued.increment(1);

    #[allow(clippy::disallowed_methods)]
    tokio::task::spawn_blocking(VisibilityScope::carry_blocking(move || {
        queued.decrement(1);
        histogram!(
            "gitmirror_blocking_queue_wait_seconds",
            "kind" => kind,
            VISIBILITY => visibility
        )
        .record(queued_at.elapsed().as_secs_f64());
        let running =
            gauge!("gitmirror_blocking_running", "kind" => kind, VISIBILITY => visibility);
        running.increment(1);
        let _running = RunningGuard(running);
        f()
    }))
    .await
}

pub fn router() -> Router {
    Router::new().route("/metrics", get(metrics_handler))
}

pub async fn metrics_handler() -> impl IntoResponse {
    match PROMETHEUS_HANDLE.get() {
        Some(handle) => {
            record_memory();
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
            "path" => self.path.clone(),
            VISIBILITY => Visibility::Unknown.as_str()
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
        tangled.visibility = tracing::field::Empty,
        status = tracing::field::Empty,
        error = tracing::field::Empty,
        duration_ms = tracing::field::Empty,
    );

    gauge!(
        "gitmirror_xrpc_in_flight",
        "method" => method,
        "path" => path.clone(),
        VISIBILITY => Visibility::Unknown.as_str()
    )
    .increment(1);
    let _in_flight = InFlightGuard {
        method,
        path: path.clone(),
    };

    let scope = VisibilityScope::new(span.clone());
    let response = scope.run(next.run(request).instrument(span.clone())).await;
    let visibility = scope.visibility().as_str();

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
        "error" => error,
        VISIBILITY => visibility
    )
    .increment(1);

    histogram!(
        "gitmirror_xrpc_duration_seconds",
        "method" => method,
        "path" => path,
        VISIBILITY => visibility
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
