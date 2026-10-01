use std::sync::LazyLock;

use bobbin_edge_index::Settlement;
use bobbin_types::RECORD_COLLECTIONS;
use opentelemetry::metrics::{Counter, Meter};
use opentelemetry::{KeyValue, global};

use crate::DisconnectKind;

struct Counters {
    records: Counter<u64>,
    frames_dropped: Counter<u64>,
    edges_dropped: Counter<u64>,
    disconnects: Counter<u64>,
    analytics_events: Counter<u64>,
}

static COUNTERS: LazyLock<Counters> =
    LazyLock::new(|| Counters::new(&global::meter("bobbin_ingest")));

impl Counters {
    fn new(meter: &Meter) -> Self {
        let counter = |name, description| {
            meter
                .u64_counter(name)
                .with_description(description)
                .build()
        };
        Self {
            records: counter(
                "bobbin_ingest_records",
                "records off the firehose by collection, outcome and rejection reason",
            ),
            frames_dropped: counter(
                "bobbin_ingest_frames_dropped",
                "record frames dropped before they became a record",
            ),
            edges_dropped: counter(
                "bobbin_ingest_edges_dropped",
                "edges dropped because their repo subject has no canonical did",
            ),
            disconnects: counter(
                "bobbin_ingest_disconnects",
                "hydrant sessions that ended in an error",
            ),
            analytics_events: counter(
                "bobbin_ingest_analytics_events",
                "posthog events by whether they reached posthog",
            ),
        }
    }

    fn settled(&self, settlement: &Settlement) {
        // collapse unknown collections so arbitrary firehose strings cant blow up metric
        // cardinality
        let collection = settlement
            .source
            .collection()
            .and_then(|c| RECORD_COLLECTIONS.binary_search(&c.as_ref()).ok())
            .map_or("other", |i| RECORD_COLLECTIONS[i]);
        let reason = settlement
            .outcome
            .rejection()
            .map_or("none", |r| r.as_str());
        self.records.add(
            1,
            &[
                KeyValue::new("collection", collection),
                KeyValue::new("outcome", settlement.outcome.as_str()),
                KeyValue::new("reason", reason),
            ],
        );
    }
}

#[derive(Clone, Copy)]
pub(crate) enum FrameDrop {
    MissingPayload,
    InvalidSource,
    UnknownAction,
}

#[derive(Clone, Copy)]
pub(crate) enum EdgeDrop {
    NoRepoDid,
    RepoUnresolvable,
}

#[derive(Clone, Copy)]
pub(crate) enum AnalyticsResult {
    Sent,
    Rejected,
    Unreachable,
    QueueFull,
    FlusherGone,
}

pub(crate) fn settled(settlement: &Settlement) {
    COUNTERS.settled(settlement);
}

pub(crate) fn frame_dropped(reason: FrameDrop) {
    let reason = match reason {
        FrameDrop::MissingPayload => "missing_payload",
        FrameDrop::InvalidSource => "invalid_source",
        FrameDrop::UnknownAction => "unknown_action",
    };
    COUNTERS
        .frames_dropped
        .add(1, &[KeyValue::new("reason", reason)]);
}

pub(crate) fn edge_dropped(reason: EdgeDrop) {
    let reason = match reason {
        EdgeDrop::NoRepoDid => "no_repo_did",
        EdgeDrop::RepoUnresolvable => "repo_unresolvable",
    };
    COUNTERS
        .edges_dropped
        .add(1, &[KeyValue::new("reason", reason)]);
}

pub(crate) fn disconnected(kind: DisconnectKind) {
    COUNTERS
        .disconnects
        .add(1, &[KeyValue::new("kind", kind.as_str())]);
}

pub(crate) fn analytics_events(result: AnalyticsResult, events: usize) {
    let result = match result {
        AnalyticsResult::Sent => "sent",
        AnalyticsResult::Rejected => "rejected",
        AnalyticsResult::Unreachable => "unreachable",
        AnalyticsResult::QueueFull => "queue_full",
        AnalyticsResult::FlusherGone => "flusher_gone",
    };
    let events = u64::try_from(events).unwrap_or(u64::MAX);
    COUNTERS
        .analytics_events
        .add(events, &[KeyValue::new("result", result)]);
}

#[cfg(test)]
mod tests {
    use bobbin_edge_index::{RecordOutcome, Rejection};
    use jacquard_common::types::string::AtUri;
    use opentelemetry::metrics::MeterProvider as _;
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};

    use super::*;

    fn settlement(uri: &str, outcome: RecordOutcome) -> Settlement {
        Settlement {
            source: AtUri::new_owned(uri).unwrap(),
            cid: None,
            outcome,
        }
    }

    #[test]
    fn records_are_labelled_by_known_collection_outcome_and_reason() {
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        let counters = Counters::new(&provider.meter("test"));
        counters.settled(&settlement(
            "at://did:plc:nel/org.tangled.feed.star/k1",
            RecordOutcome::Indexed,
        ));
        counters.settled(&settlement(
            "at://did:plc:nel/sh.tangled.made.up/k1",
            RecordOutcome::rejected(Rejection::UnknownCollection, Some("sh.tangled.made.up")),
        ));
        provider.force_flush().unwrap();

        let metrics = exporter.get_finished_metrics().unwrap();
        let records = metrics
            .iter()
            .flat_map(|rm| rm.scope_metrics())
            .flat_map(|sm| sm.metrics())
            .find(|m| m.name() == "bobbin_ingest_records")
            .expect("records counter exported");
        let AggregatedMetrics::U64(MetricData::Sum(sum)) = records.data() else {
            panic!("records is not a u64 sum");
        };
        let mut seen: Vec<Vec<String>> = sum
            .data_points()
            .map(|point| {
                let mut labels: Vec<String> = point
                    .attributes()
                    .map(|kv| format!("{}={}", kv.key, kv.value))
                    .collect();
                labels.sort();
                labels
            })
            .collect();
        seen.sort();
        assert_eq!(
            seen,
            [
                [
                    "collection=org.tangled.feed.star",
                    "outcome=indexed",
                    "reason=none"
                ],
                [
                    "collection=other",
                    "outcome=rejected",
                    "reason=unknownCollection"
                ],
            ],
        );
    }
}
