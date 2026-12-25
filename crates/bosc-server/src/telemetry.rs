//! Logging (text or JSON), optional OTLP trace export (`otel` feature), optional Sentry
//! (`sentry` feature) and the structured panic hook.

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, Registry};

type BoxedLayer = Box<dyn Layer<Registry> + Send + Sync>;

/// JSON when `BOS_LOG_FORMAT=json`, or when `BOS_ENV=production` and no explicit
/// `BOS_LOG_FORMAT=text` override is set.
pub fn log_format_is_json(bos_env: Option<&str>, log_format: Option<&str>) -> bool {
    match log_format.map(|f| f.trim().to_ascii_lowercase()).as_deref() {
        Some("json") => true,
        Some("text") | Some("pretty") => false,
        _ => bos_env.is_some_and(|e| e.trim().eq_ignore_ascii_case("production")),
    }
}

pub struct TelemetryGuard {
    #[cfg(feature = "otel")]
    tracer_provider: Option<opentelemetry_sdk::trace::SdkTracerProvider>,
    #[cfg(feature = "sentry")]
    _sentry: Option<sentry::ClientInitGuard>,
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        #[cfg(feature = "otel")]
        if let Some(provider) = self.tracer_provider.take() {
            if let Err(e) = provider.shutdown() {
                eprintln!("OpenTelemetry tracer shutdown failed: {e}");
            }
        }
    }
}

fn env_non_empty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn otlp_requested() -> bool {
    env_non_empty("OTEL_EXPORTER_OTLP_ENDPOINT").is_some()
        || env_non_empty("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT").is_some()
}

#[cfg(feature = "otel")]
fn init_otel() -> Result<(opentelemetry_sdk::trace::SdkTracerProvider, BoxedLayer), String> {
    use opentelemetry::trace::TracerProvider as _;
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .build()
        .map_err(|e| e.to_string())?;
    let service_name = env_non_empty("OTEL_SERVICE_NAME").unwrap_or_else(|| "bosd".to_string());
    let resource = opentelemetry_sdk::Resource::builder()
        .with_service_name(service_name)
        .build();
    let provider = opentelemetry_sdk::trace::SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .with_resource(resource)
        .build();
    let tracer = provider.tracer("bosd");
    opentelemetry::global::set_tracer_provider(provider.clone());
    let layer = tracing_opentelemetry::layer().with_tracer(tracer).boxed();
    Ok((provider, layer))
}

#[cfg(feature = "sentry")]
fn init_sentry() -> Option<sentry::ClientInitGuard> {
    let dsn = env_non_empty("SENTRY_DSN")?;
    let options = sentry::ClientOptions {
        release: Some(env!("CARGO_PKG_VERSION").into()),
        environment: env_non_empty("BOS_ENV").map(Into::into),
        send_default_pii: false,
        ..Default::default()
    };
    Some(sentry::init((dsn, options)))
}

/// Must run before the Tokio runtime starts: the OTLP blocking HTTP client cannot be
/// constructed inside an async context.
pub fn init() -> TelemetryGuard {
    #[cfg(feature = "sentry")]
    let sentry_guard = init_sentry();

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let json = log_format_is_json(
        env_non_empty("BOS_ENV").as_deref(),
        env_non_empty("BOS_LOG_FORMAT").as_deref(),
    );
    let mut layers: Vec<BoxedLayer> = Vec::with_capacity(2);
    if json {
        layers.push(
            tracing_subscriber::fmt::layer()
                .json()
                .flatten_event(true)
                .with_current_span(true)
                .with_span_list(false)
                .with_target(true)
                .boxed(),
        );
    } else {
        layers.push(tracing_subscriber::fmt::layer().with_target(true).boxed());
    }

    let mut otel_status: Result<bool, String> = Ok(false);
    #[cfg(feature = "otel")]
    let mut tracer_provider = None;
    if otlp_requested() {
        #[cfg(feature = "otel")]
        match init_otel() {
            Ok((provider, layer)) => {
                layers.push(layer);
                tracer_provider = Some(provider);
                otel_status = Ok(true);
            }
            Err(e) => otel_status = Err(e),
        }
        #[cfg(not(feature = "otel"))]
        {
            otel_status = Err("bosd was built without the `otel` feature".to_string());
        }
    }

    if let Err(e) = tracing_subscriber::registry().with(layers).with(filter).try_init() {
        eprintln!("tracing subscriber already initialised: {e}");
    }
    match otel_status {
        Ok(true) => tracing::info!("OpenTelemetry OTLP trace export enabled"),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "OTEL_EXPORTER_OTLP_ENDPOINT is set but trace export is disabled"),
    }
    #[cfg(feature = "sentry")]
    if sentry_guard.is_some() {
        tracing::info!("Sentry crash reporting enabled");
    }
    #[cfg(not(feature = "sentry"))]
    if env_non_empty("SENTRY_DSN").is_some() {
        tracing::warn!("SENTRY_DSN is set but bosd was built without the `sentry` feature");
    }

    install_panic_hook();

    TelemetryGuard {
        #[cfg(feature = "otel")]
        tracer_provider,
        #[cfg(feature = "sentry")]
        _sentry: sentry_guard,
    }
}

pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

/// Chains to the previously installed hook (Sentry's, when enabled, then the default).
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        crate::metrics::PANICS_TOTAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let message = panic_message(info.payload());
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(
            panic.message = %message,
            panic.location = %location,
            panic.thread = %thread,
            panic.backtrace = %backtrace,
            "panic"
        );
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_logs_follow_env_and_explicit_format() {
        assert!(log_format_is_json(Some("production"), None));
        assert!(log_format_is_json(Some("PRODUCTION"), Some("")));
        assert!(log_format_is_json(None, Some("json")));
        assert!(!log_format_is_json(Some("production"), Some("text")));
        assert!(!log_format_is_json(Some("development"), None));
        assert!(!log_format_is_json(None, None));
    }

    #[test]
    fn panic_payloads_are_rendered() {
        let s: Box<dyn std::any::Any + Send> = Box::new("boom");
        assert_eq!(panic_message(s.as_ref()), "boom");
        let owned: Box<dyn std::any::Any + Send> = Box::new(String::from("owned boom"));
        assert_eq!(panic_message(owned.as_ref()), "owned boom");
        let other: Box<dyn std::any::Any + Send> = Box::new(7u32);
        assert_eq!(panic_message(other.as_ref()), "non-string panic payload");
    }
}
