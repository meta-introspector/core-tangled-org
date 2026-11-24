use std::sync::{Arc, LazyLock};
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use bobbin_edge_index::{CoverageWatch, StreamHealth, StreamState};
use bobbin_ingest::{RepoIdResolver, WarmingBuffer};
use bobbin_record_lru::RecordStore;
use bobbin_resolver::IdentityResolver;
use bobbin_runtime::MemoryBudget;
use bobbin_runtime::visibility::{KEY as VISIBILITY, Visibility};
use bobbin_xrpc::HeavyLimiter;
use opentelemetry::metrics::{Counter, Histogram, Meter, UpDownCounter};
use opentelemetry::{KeyValue, global};

mod process;

// the sdk default buckets assume milliseconds, so seconds get a 1, 2.5, 5 ladder from 100µs
// to 50s instead
const DURATION_BOUNDARIES: [f64; 18] = ladder(-4);

// dividing by an exact power of ten rounds to the same float as the decimal literal, so the
// `le` labels come out clean
const fn ladder<const N: usize>(lowest_exponent: i32) -> [f64; N] {
    const STEPS: [f64; 3] = [1.0, 2.5, 5.0];
    let mut out = [0.0; N];
    let mut i = 0;
    while i < N {
        let exponent = lowest_exponent + (i / 3) as i32;
        let mut scale = 1.0;
        let mut k = 0;
        while k < exponent.unsigned_abs() {
            scale *= 10.0;
            k += 1;
        }
        out[i] = if exponent < 0 {
            STEPS[i % 3] / scale
        } else {
            STEPS[i % 3] * scale
        };
        i += 1;
    }
    out
}

struct Xrpc {
    requests: Counter<u64>,
    duration: Histogram<f64>,
    in_flight: UpDownCounter<i64>,
}

static XRPC: LazyLock<Xrpc> = LazyLock::new(|| {
    let meter = meter();
    Xrpc {
        requests: meter
            .u64_counter("bobbin_xrpc_requests")
            .with_description("xrpc requests by route and status")
            .build(),
        duration: meter
            .f64_histogram("bobbin_xrpc_duration")
            .with_unit("s")
            .with_description("xrpc request duration by route")
            .with_boundaries(DURATION_BOUNDARIES.to_vec())
            .build(),
        in_flight: meter
            .i64_up_down_counter("bobbin_xrpc_in_flight")
            .with_description("xrpc requests being handled right now")
            .build(),
    }
});

fn meter() -> Meter {
    global::meter("bobbin")
}

// decrements on drop so cancelled or timed out requests don't leak in-flight counts
struct InFlight([KeyValue; 2]);

impl Drop for InFlight {
    fn drop(&mut self) {
        XRPC.in_flight.add(-1, &self.0);
    }
}

pub async fn xrpc(request: Request, next: Next) -> Response {
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map_or("unmatched".to_owned(), |path| path.as_str().to_owned());
    let route = KeyValue::new("route", route);
    let inflight = [
        route.clone(),
        KeyValue::new(VISIBILITY, Visibility::Unknown.as_str()),
    ];
    XRPC.in_flight.add(1, &inflight);
    let _in_flight = InFlight(inflight);
    let start = Instant::now();
    let response = next.run(request).await;
    let status = KeyValue::new("status", i64::from(response.status().as_u16()));
    let visibility = KeyValue::new(
        VISIBILITY,
        response
            .extensions()
            .get::<Visibility>()
            .copied()
            .unwrap_or_default()
            .as_str(),
    );
    XRPC.requests
        .add(1, &[route.clone(), status, visibility.clone()]);
    XRPC.duration
        .record(start.elapsed().as_secs_f64(), &[route, visibility]);
    response
}

pub struct Observed {
    pub resolver: Arc<RepoIdResolver>,
    pub identity: Arc<IdentityResolver>,
    pub records: Arc<dyn RecordStore>,
    pub coverage: Arc<CoverageWatch>,
    pub warming: Arc<WarmingBuffer>,
    pub stream: Arc<StreamHealth>,
    pub limiter: Option<Arc<HeavyLimiter>>,
    pub budget: Option<MemoryBudget>,
}

pub fn observe(observed: Observed) {
    let meter = meter();
    let Observed {
        resolver,
        identity,
        records,
        coverage,
        warming,
        stream,
        limiter,
        budget,
    } = observed;
    process::observe(&meter, budget);
    if let Some(limiter) = limiter {
        observe_limiter(&meter, limiter);
    }

    let latency = resolver.clone();
    meter
        .u64_observable_counter("bobbin_resolver_lookups")
        .with_description("repo did lookups by result")
        .with_callback(move |o| {
            let s = resolver.stats();
            for (result, value) in [
                ("hit", s.hits),
                ("mapped", s.misses_mapped),
                ("no_repo_did", s.misses_no_repo_did),
                ("unresolvable", s.misses_unresolvable),
                ("transient", s.misses_transient),
                ("no_client", s.misses_no_client),
            ] {
                o.observe(value, &[KeyValue::new("result", result)]);
            }
        })
        .build();
    meter
        .f64_observable_counter("bobbin_resolver_miss_latency")
        .with_unit("s")
        .with_description("time spent resolving repo did misses upstream")
        .with_callback(move |o| {
            o.observe(latency.stats().miss_latency_micros_sum as f64 / 1e6, &[]);
        })
        .build();

    let lookups = identity.clone();
    meter
        .u64_observable_counter("bobbin_identity_lookups")
        .with_description("identity cache lookups by result")
        .with_callback(move |o| {
            let s = lookups.stats();
            o.observe(s.hits, &[KeyValue::new("result", "hit")]);
            o.observe(s.misses, &[KeyValue::new("result", "miss")]);
        })
        .build();
    let warm = identity.clone();
    meter
        .u64_observable_counter("bobbin_identity_warm")
        .with_description("background identity warming by result")
        .with_callback(move |o| {
            let s = warm.stats();
            for (result, value) in [
                ("queued", s.warm_queued),
                ("dropped", s.warm_dropped),
                ("resolved", s.warm_resolved),
                ("failed", s.warm_failed),
            ] {
                o.observe(value, &[KeyValue::new("result", result)]);
            }
        })
        .build();
    let backlog = identity.clone();
    meter
        .u64_observable_gauge("bobbin_identity_warm_backlog")
        .with_description("identities queued or being warmed")
        .with_callback(move |o| {
            o.observe(
                u64::try_from(backlog.warm_backlog()).unwrap_or(u64::MAX),
                &[],
            );
        })
        .build();
    meter
        .u64_observable_gauge("bobbin_identity_entries")
        .with_description("identities held in the cache")
        .with_callback(move |o| {
            o.observe(
                u64::try_from(identity.stats().entries).unwrap_or(u64::MAX),
                &[],
            );
        })
        .build();

    let cache = records.clone();
    meter
        .u64_observable_gauge("bobbin_record_cache_size")
        .with_unit("By")
        .with_description("bytes held by the record cache, next to its capacity")
        .with_callback(move |o| {
            if let Some(s) = cache.cache_stats() {
                o.observe(s.weight, &[KeyValue::new("kind", "used")]);
                o.observe(s.capacity, &[KeyValue::new("kind", "capacity")]);
            }
        })
        .build();
    meter
        .u64_observable_gauge("bobbin_record_cache_entries")
        .with_description("records held by the record cache")
        .with_callback(move |o| {
            if let Some(s) = records.cache_stats() {
                o.observe(s.len, &[]);
            }
        })
        .build();

    let ready = coverage.clone();
    meter
        .u64_observable_gauge("bobbin_ingest_ready")
        .with_description("1 once ingest has caught up with the firehose")
        .with_callback(move |o| o.observe(u64::from(ready.snapshot().is_ready()), &[]))
        .build();
    let cursor = coverage.clone();
    meter
        .u64_observable_gauge("bobbin_ingest_cursor")
        .with_description("last hydrant cursor ingest committed")
        .with_callback(move |o| o.observe(cursor.snapshot().last_cursor().raw(), &[]))
        .build();
    meter
        .u64_observable_counter("bobbin_ingest_events")
        .with_description("hydrant events ingest has committed")
        .with_callback(move |o| o.observe(coverage.snapshot().events_processed(), &[]))
        .build();
    meter
        .u64_observable_gauge("bobbin_ingest_connected")
        .with_description("1 while the hydrant stream is connected")
        .with_callback(move |o| {
            o.observe(
                u64::from(stream.snapshot().state == StreamState::Connected),
                &[],
            );
        })
        .build();

    let parked = warming.clone();
    meter
        .u64_observable_gauge("bobbin_ingest_parked")
        .with_description("upserts parked until their repo dids resolve")
        .with_callback(move |o| o.observe(parked.snapshot().current_entries, &[]))
        .build();
    meter
        .u64_observable_counter("bobbin_ingest_parked_outcomes")
        .with_description("what happened to parked upserts")
        .with_callback(move |o| {
            let s = warming.snapshot();
            for (outcome, value) in [
                ("parked", s.enqueued_total),
                ("drained_observe", s.drained_observe_total),
                ("drained_promote", s.drained_promote_total),
                ("evicted", s.evicted_total),
                ("rejected_after_seal", s.rejected_after_seal),
            ] {
                o.observe(value, &[KeyValue::new("outcome", outcome)]);
            }
        })
        .build();
}

fn observe_limiter(meter: &Meter, limiter: Arc<HeavyLimiter>) {
    let usage = limiter.clone();
    meter
        .u64_observable_gauge("bobbin_heavy_requests")
        .with_description("heavy requests in flight, next to the limit memory pressure sets")
        .with_callback(move |o| {
            o.observe(
                usage.in_flight() as u64,
                &[KeyValue::new("kind", "in_flight")],
            );
            o.observe(usage.limit() as u64, &[KeyValue::new("kind", "limit")]);
        })
        .build();
    meter
        .u64_observable_counter("bobbin_heavy_rejected")
        .with_description("heavy requests shed as overloaded")
        .with_callback(move |o| o.observe(limiter.rejected(), &[]))
        .build();
}
