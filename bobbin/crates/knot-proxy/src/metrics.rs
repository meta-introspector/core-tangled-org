use std::sync::LazyLock;

use bobbin_runtime::Clock;
use bobbin_runtime::visibility::{KEY as VISIBILITY, Visibility};
use http::StatusCode;
use opentelemetry::metrics::{Counter, Histogram, Meter, UpDownCounter};
use opentelemetry::{KeyValue, global};
use tokio::time::Instant;

use crate::{KnotProxyError, ProxyResponse};

// the sdk default buckets assume milliseconds, and the mirror gives up after seconds
const DURATION_BOUNDARIES: [f64; 13] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 15.0, 30.0,
];

pub(crate) struct MirrorMetrics {
    calls: Counter<u64>,
    duration: Histogram<f64>,
    in_flight: UpDownCounter<i64>,
}

pub(crate) static MIRROR: LazyLock<MirrorMetrics> =
    LazyLock::new(|| MirrorMetrics::new(&global::meter("bobbin")));

impl MirrorMetrics {
    fn new(meter: &Meter) -> Self {
        Self {
            calls: meter
                .u64_counter("bobbin_mirror_calls")
                .with_description("mirror calls by endpoint, outcome and response status")
                .build(),
            duration: meter
                .f64_histogram("bobbin_mirror_duration")
                .with_unit("s")
                .with_description(
                    "time until the mirror answered with response headers, by endpoint and outcome",
                )
                .with_boundaries(DURATION_BOUNDARIES.to_vec())
                .build(),
            in_flight: meter
                .i64_up_down_counter("bobbin_mirror_in_flight")
                .with_description("mirror calls waiting for response headers right now")
                .build(),
        }
    }

    // endpoint is an nsid from the registered routes, never a repo name
    pub(crate) fn start<'a>(&'a self, endpoint: &str, clock: &'a dyn Clock) -> Call<'a> {
        let endpoint = KeyValue::new("endpoint", endpoint.to_owned());
        let labels = [
            endpoint,
            KeyValue::new(VISIBILITY, Visibility::current().as_str()),
        ];
        self.in_flight.add(1, &labels);
        Call {
            metrics: self,
            clock,
            labels,
            started: clock.now_instant(),
            finished: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Outcome {
    Ok(StatusCode),
    Upstream(StatusCode),
    CircuitOpen,
    Blocked,
    Connect,
    Timeout,
    Redirect,
    Transport,
    Cancelled,
}

impl Outcome {
    pub(crate) fn of(result: &Result<ProxyResponse, KnotProxyError>) -> Self {
        match result {
            Ok(response) => Self::Ok(response.status()),
            Err(err) => match err {
                KnotProxyError::CircuitOpen => Self::CircuitOpen,
                KnotProxyError::BlockedHost { .. } | KnotProxyError::PlaintextHttp { .. } => {
                    Self::Blocked
                }
                KnotProxyError::Connect(_) => Self::Connect,
                KnotProxyError::Timeout(_) => Self::Timeout,
                KnotProxyError::Redirect(_) => Self::Redirect,
                KnotProxyError::Transport(_) => Self::Transport,
                KnotProxyError::Upstream { status, .. } => Self::Upstream(*status),
            },
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Ok(_) => "ok",
            Self::Upstream(_) => "upstream",
            Self::CircuitOpen => "circuit_open",
            Self::Blocked => "blocked",
            Self::Connect => "connect",
            Self::Timeout => "timeout",
            Self::Redirect => "redirect",
            Self::Transport => "transport",
            Self::Cancelled => "cancelled",
        }
    }

    fn status(self) -> Option<StatusCode> {
        match self {
            Self::Ok(status) | Self::Upstream(status) => Some(status),
            _ => None,
        }
    }
}

// a dropped call counts as cancelled to keep in-flight from leaking
pub(crate) struct Call<'a> {
    metrics: &'a MirrorMetrics,
    clock: &'a dyn Clock,
    labels: [KeyValue; 2],
    started: Instant,
    finished: bool,
}

impl Call<'_> {
    pub(crate) fn finish(mut self, outcome: Outcome) {
        self.record(outcome);
    }

    fn record(&mut self, outcome: Outcome) {
        self.finished = true;
        let elapsed = self
            .clock
            .now_instant()
            .saturating_duration_since(self.started);
        let mut attrs = Vec::with_capacity(4);
        attrs.extend(self.labels.iter().cloned());
        attrs.push(KeyValue::new("outcome", outcome.label()));
        self.metrics.duration.record(elapsed.as_secs_f64(), &attrs);
        attrs.extend(
            outcome
                .status()
                .map(|status| KeyValue::new("status", i64::from(status.as_u16()))),
        );
        self.metrics.calls.add(1, &attrs);
        self.metrics.in_flight.add(-1, &self.labels);
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.record(Outcome::Cancelled);
        }
    }
}

#[cfg(test)]
mod tests {
    use bobbin_runtime::SystemClock;
    use opentelemetry::metrics::MeterProvider as _;
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};

    use super::*;

    fn labels<'a>(attributes: impl Iterator<Item = &'a KeyValue>) -> Vec<String> {
        let mut labels: Vec<String> = attributes
            .map(|kv| format!("{}={}", kv.key, kv.value))
            .collect();
        labels.sort();
        labels
    }

    fn series(exporter: &InMemoryMetricExporter, name: &str) -> Vec<(Vec<String>, f64)> {
        let metrics = exporter.get_finished_metrics().unwrap();
        let metric = metrics
            .iter()
            .flat_map(|rm| rm.scope_metrics())
            .flat_map(|sm| sm.metrics())
            .find(|m| m.name() == name)
            .unwrap_or_else(|| panic!("{name} exported"));
        let mut points: Vec<_> = match metric.data() {
            AggregatedMetrics::U64(MetricData::Sum(sum)) => sum
                .data_points()
                .map(|p| (labels(p.attributes()), p.value() as f64))
                .collect(),
            AggregatedMetrics::I64(MetricData::Sum(sum)) => sum
                .data_points()
                .map(|p| (labels(p.attributes()), p.value() as f64))
                .collect(),
            AggregatedMetrics::F64(MetricData::Histogram(histogram)) => histogram
                .data_points()
                .map(|p| (labels(p.attributes()), p.count() as f64))
                .collect(),
            _ => panic!("{name} has an unexpected shape"),
        };
        points.sort_by(|a, b| a.0.cmp(&b.0));
        points
    }

    fn row(labels: &[&str], value: f64) -> (Vec<String>, f64) {
        let labels = labels.iter().copied().chain(["tangled.visibility=unknown"]);
        (labels.map(str::to_owned).collect(), value)
    }

    #[test]
    fn calls_are_labelled_by_endpoint_outcome_and_status() {
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        let metrics = MirrorMetrics::new(&provider.meter("test"));
        let clock = SystemClock::new();
        let tree = "org.tangled.temp.git.getTree";
        let diff = "sh.tangled.git.temp2.getDiff";

        metrics
            .start(tree, &clock)
            .finish(Outcome::Ok(StatusCode::OK));
        metrics
            .start(tree, &clock)
            .finish(Outcome::Upstream(StatusCode::BAD_GATEWAY));
        metrics.start(tree, &clock).finish(Outcome::Timeout);
        let waiting = metrics.start(tree, &clock);
        drop(metrics.start(diff, &clock));
        provider.force_flush().unwrap();

        let tree = format!("endpoint={tree}");
        let diff = format!("endpoint={diff}");
        assert_eq!(
            series(&exporter, "bobbin_mirror_calls"),
            [
                row(&[&tree, "outcome=ok", "status=200"], 1.0),
                row(&[&tree, "outcome=timeout"], 1.0),
                row(&[&tree, "outcome=upstream", "status=502"], 1.0),
                row(&[&diff, "outcome=cancelled"], 1.0),
            ],
        );
        assert_eq!(
            series(&exporter, "bobbin_mirror_duration"),
            [
                row(&[&tree, "outcome=ok"], 1.0),
                row(&[&tree, "outcome=timeout"], 1.0),
                row(&[&tree, "outcome=upstream"], 1.0),
                row(&[&diff, "outcome=cancelled"], 1.0),
            ],
        );
        assert_eq!(
            series(&exporter, "bobbin_mirror_in_flight"),
            [row(&[&tree], 1.0), row(&[&diff], 0.0)],
            "only the call still waiting counts, the cancelled one must not leak",
        );
        drop(waiting);
    }
}
