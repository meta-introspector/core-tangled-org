use std::collections::HashMap;
use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as Base64;
use opentelemetry_appender_tracing::layer::{OpenTelemetryTracingBridge, TracingSpanAttributes};
use opentelemetry_otlp::{LogExporter, Protocol, WithExportConfig as _, WithHttpConfig as _};
use opentelemetry_sdk::{Resource, logs::SdkLoggerProvider};
use serde::Deserialize;
use tracing::Subscriber;
use tracing_subscriber::Layer;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::registry::LookupSpan;
use url::Url;

use crate::config::OtlpConfig;

// suppress http client and otlp logs so exporting a record cannot trigger another export loop
const EXPORT_QUIET: [&str; 4] = ["h2", "hyper", "reqwest", "opentelemetry"];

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

pub struct LogExport {
    provider: SdkLoggerProvider,
}

impl LogExport {
    pub fn from_config(cfg: &OtlpConfig) -> Result<Option<Self>, String> {
        let Some(base) = &cfg.endpoint else {
            return Ok(None);
        };
        let endpoint = signal_url(base, "logs");
        let exporter = LogExporter::builder()
            .with_http()
            .with_protocol(Protocol::HttpBinary)
            .with_endpoint(endpoint.as_str())
            .with_headers(cfg.auth.as_ref().map(OtlpAuth::headers).unwrap_or_default())
            .build()
            .map_err(|e| format!("OTLP log exporter for `{endpoint}`: {e}"))?;
        Ok(Some(Self::batched(exporter, &cfg.service_name)))
    }

    fn batched(
        exporter: impl opentelemetry_sdk::logs::LogExporter + 'static,
        service_name: &str,
    ) -> Self {
        let resource = Resource::builder()
            .with_service_name(service_name.to_owned())
            .build();
        Self {
            provider: SdkLoggerProvider::builder()
                .with_batch_exporter(exporter)
                .with_resource(resource)
                .build(),
        }
    }

    pub fn layer<S>(&self) -> impl Layer<S> + use<S>
    where
        S: Subscriber + for<'a> LookupSpan<'a>,
    {
        OpenTelemetryTracingBridge::builder(&self.provider)
            .with_tracing_span_attributes(TracingSpanAttributes::all())
            .build()
            .with_filter(
                Targets::new()
                    .with_default(LevelFilter::TRACE)
                    .with_targets(EXPORT_QUIET.map(|target| (target, LevelFilter::OFF))),
            )
    }

    pub fn flush(self) {
        if let Err(error) = self.provider.shutdown() {
            eprintln!("could not flush OTLP log export: {error}");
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
    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;

    #[test]
    fn unset_endpoint_disables_export() {
        let cfg = OtlpConfig {
            endpoint: None,
            auth: None,
            service_name: "bobbin-test".to_owned(),
        };
        assert!(LogExport::from_config(&cfg).unwrap().is_none());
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
        let export = LogExport::batched(exporter.clone(), "bobbin-test");
        let subscriber = tracing_subscriber::registry().with(export.layer());
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "bobbin_xrpc", did = "did:plc:dawn", "slow request");
            tracing::warn!(target: "h2", "stream reset");
            tracing::warn!(target: "hyper_util::client::legacy", "connect failed");
            tracing::warn!(target: "reqwest::connect", "connect failed");
            tracing::error!(target: "opentelemetry_sdk", "export failed");
            tracing::warn!(target: "opentelemetry-otlp", "retries exhausted");
        });
        export.provider.force_flush().unwrap();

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
}
