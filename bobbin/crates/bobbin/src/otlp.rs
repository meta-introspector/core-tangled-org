use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as Base64;
use bobbin_runtime::{Entropy as _, OsEntropy};
use opentelemetry::{KeyValue, global};
use opentelemetry_appender_tracing::layer::{OpenTelemetryTracingBridge, TracingSpanAttributes};
use opentelemetry_otlp::{
    LogExporter, MetricExporter, Protocol, WithExportConfig as _, WithHttpConfig as _,
};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::{PeriodicReader, SdkMeterProvider};
use serde::Deserialize;
use tracing::Subscriber;
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::registry::LookupSpan;
use url::Url;

use crate::config::OtlpConfig;

// suppress http client and otlp logs so exporting a record cannot trigger another export loop
const EXPORT_QUIET: [&str; 4] = ["h2", "hyper", "reqwest", "opentelemetry"];

const METRICS_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Deserialize)]
#[serde(try_from = "String")]
pub struct OtlpAuth(String);

impl TryFrom<String> for OtlpAuth {
    type Error = &'static str;

    fn try_from(credentials: String) -> Result<Self, Self::Error> {
        match credentials.split_once(':') {
            Some((user, _)) if !user.is_empty() => {
                Ok(Self(format!("Basic {}", Base64.encode(credentials))))
            }
            _ => Err("otlp.auth must be `user:pass`"),
        }
    }
}

impl fmt::Debug for OtlpAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OtlpAuth(<redacted>)")
    }
}

impl OtlpAuth {
    fn headers(&self) -> HashMap<String, String> {
        HashMap::from([("Authorization".to_owned(), self.0.clone())])
    }
}

pub struct Export {
    logs: SdkLoggerProvider,
    metrics: SdkMeterProvider,
}

impl Export {
    pub fn from_config(cfg: &OtlpConfig) -> Result<Option<Self>, String> {
        let Some(base) = &cfg.endpoint else {
            return Ok(None);
        };
        let headers = cfg.auth.as_ref().map(OtlpAuth::headers).unwrap_or_default();
        let logs = LogExporter::builder()
            .with_http()
            .with_protocol(Protocol::HttpBinary)
            .with_endpoint(signal_url(base, "logs").as_str())
            .with_headers(headers.clone())
            .build()
            .map_err(|e| format!("otlp log exporter for `{base}`: {e}"))?;
        let metrics = MetricExporter::builder()
            .with_http()
            .with_protocol(Protocol::HttpBinary)
            .with_endpoint(signal_url(base, "metrics").as_str())
            .with_headers(headers)
            .build()
            .map_err(|e| format!("otlp metric exporter for `{base}`: {e}"))?;
        Ok(Some(Self::new(logs, metrics, &cfg.service_name)))
    }

    fn new(
        logs: impl opentelemetry_sdk::logs::LogExporter + 'static,
        metrics: impl opentelemetry_sdk::metrics::exporter::PushMetricExporter,
        service_name: &str,
    ) -> Self {
        let resource = Resource::builder()
            .with_service_name(service_name.to_owned())
            .with_attribute(KeyValue::new(
                "service.instance.id",
                format!("{:016x}", OsEntropy.next_u64()),
            ))
            .build();
        let reader = PeriodicReader::builder(metrics)
            .with_interval(METRICS_INTERVAL)
            .build();
        Self {
            logs: SdkLoggerProvider::builder()
                .with_batch_exporter(logs)
                .with_resource(resource.clone())
                .build(),
            metrics: SdkMeterProvider::builder()
                .with_reader(reader)
                .with_resource(resource)
                .build(),
        }
    }

    pub fn layer<S>(&self) -> impl Layer<S> + use<S>
    where
        S: Subscriber + for<'a> LookupSpan<'a>,
    {
        OpenTelemetryTracingBridge::builder(&self.logs)
            .with_tracing_span_attributes(TracingSpanAttributes::all())
            .build()
            .with_filter(
                Targets::new()
                    .with_default(LevelFilter::TRACE)
                    .with_targets(EXPORT_QUIET.map(|target| (target, LevelFilter::OFF))),
            )
    }

    pub fn install_meters(&self) {
        global::set_meter_provider(self.metrics.clone());
    }

    pub fn flush(self) {
        if let Err(error) = self.logs.shutdown() {
            eprintln!("could not flush otlp logs: {error}");
        }
        if let Err(error) = self.metrics.shutdown() {
            eprintln!("could not flush otlp metrics: {error}");
        }
    }
}

fn signal_url(base: &Url, signal: &str) -> Url {
    let mut url = base.clone();
    let path = format!("{}/v1/{signal}", base.path().trim_end_matches('/'));
    url.set_path(&path);
    url
}

#[cfg(test)]
mod tests {
    use opentelemetry::logs::AnyValue;
    use opentelemetry::{Key, Value};
    use opentelemetry_sdk::logs::InMemoryLogExporter;
    use opentelemetry_sdk::metrics::InMemoryMetricExporter;
    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;

    #[test]
    fn unset_endpoint_disables_export() {
        let cfg = OtlpConfig {
            endpoint: None,
            auth: None,
            service_name: "bobbin-test".to_owned(),
        };
        assert!(Export::from_config(&cfg).unwrap().is_none());
    }

    #[test]
    fn signals_go_under_the_base_path() {
        let url = |base: &str| signal_url(&base.parse().unwrap(), "logs").to_string();
        assert_eq!(
            url("https://otel.example.com"),
            "https://otel.example.com/v1/logs"
        );
        assert_eq!(
            url("https://example.com/otel/"),
            "https://example.com/otel/v1/logs"
        );
        assert_eq!(
            url("http://collector:4318/otel"),
            "http://collector:4318/otel/v1/logs"
        );
    }

    #[test]
    fn export_ships_records_with_service_name_and_fields() {
        let exporter = InMemoryLogExporter::default();
        let export = Export::new(
            exporter.clone(),
            InMemoryMetricExporter::default(),
            "bobbin-test",
        );
        let subscriber = tracing_subscriber::registry().with(export.layer());
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "bobbin_xrpc", did = "did:plc:dawn", "slow request");
            tracing::warn!(target: "h2", "stream reset");
            tracing::warn!(target: "hyper_util::client::legacy", "connect failed");
            tracing::warn!(target: "reqwest::connect", "connect failed");
            tracing::error!(target: "opentelemetry_sdk", "export failed");
            tracing::warn!(target: "opentelemetry-otlp", "retries exhausted");
        });
        export.logs.force_flush().unwrap();

        let logs = exporter.get_emitted_logs().unwrap();
        let [log] = logs.as_slice() else {
            panic!("expected only the bobbin record, got {logs:?}");
        };
        assert_eq!(
            log.resource.get(&Key::from_static_str("service.name")),
            Some(Value::from("bobbin-test")),
        );
        assert_eq!(log.record.severity_text(), Some("WARN"));
        assert_eq!(log.record.body(), Some(&AnyValue::from("slow request")));
        assert!(
            log.record
                .attributes_iter()
                .any(|(k, v)| { k.as_str() == "did" && *v == AnyValue::from("did:plc:dawn") })
        );

        export.flush();
        assert!(exporter.is_shutdown_called());
    }

    #[test]
    fn auth_is_validated_encoded_and_redacted() {
        let auth = OtlpAuth::try_from("user:secretpass".to_owned()).unwrap();
        assert_eq!(
            auth.headers().get("Authorization").map(String::as_str),
            Some("Basic dXNlcjpzZWNyZXRwYXNz"),
        );
        assert_eq!(format!("{auth:?}"), "OtlpAuth(<redacted>)");
        assert!(OtlpAuth::try_from("no-colon".to_owned()).is_err());
        assert!(OtlpAuth::try_from(":pass".to_owned()).is_err());
    }

    #[tokio::test]
    async fn installed_meters_export_xrpc_metrics_per_instance() {
        use axum::routing::get;
        use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
        use tower::ServiceExt as _;

        let metrics = InMemoryMetricExporter::default();
        let export = Export::new(
            InMemoryLogExporter::default(),
            metrics.clone(),
            "bobbin-test",
        );
        export.install_meters();
        let app = axum::Router::new()
            .route("/xrpc/sh.tangled.test", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn(crate::metrics::xrpc));
        let request = axum::http::Request::get("/xrpc/sh.tangled.test")
            .body(axum::body::Body::empty())
            .unwrap();
        assert!(app.oneshot(request).await.unwrap().status().is_success());
        export.metrics.force_flush().unwrap();

        let exported = metrics.get_finished_metrics().unwrap();
        let resource = exported[0].resource();
        assert_eq!(
            resource.get(&Key::from_static_str("service.name")),
            Some(Value::from("bobbin-test")),
        );
        assert!(
            resource
                .get(&Key::from_static_str("service.instance.id"))
                .is_some()
        );
        let requests = exported
            .iter()
            .flat_map(|rm| rm.scope_metrics())
            .flat_map(|sm| sm.metrics())
            .find(|m| m.name() == "bobbin_xrpc_requests")
            .expect("request counter exported");
        let AggregatedMetrics::U64(MetricData::Sum(sum)) = requests.data() else {
            panic!("requests is not a u64 sum");
        };
        let point = sum.data_points().next().expect("one request");
        assert_eq!(point.value(), 1);
        let mut labels: Vec<String> = point
            .attributes()
            .map(|kv| format!("{}={}", kv.key, kv.value))
            .collect();
        labels.sort();
        assert_eq!(labels, ["route=/xrpc/sh.tangled.test", "status=200"]);
    }
}
