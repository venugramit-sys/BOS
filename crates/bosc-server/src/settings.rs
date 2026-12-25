//! Daemon-only settings read from the `[observability]` and `[deploy]` tables of the node
//! TOML file, with environment overrides. `NodeConfig` ignores these tables.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

pub const DEFAULT_METRICS_BIND: &str = "127.0.0.1:9464";
pub const MIN_METRICS_TOKEN_LEN: usize = 16;
const SETUP_LINK_FILE_NAME: &str = "setup-url.txt";

#[derive(Debug, Default, Deserialize)]
struct RawFile {
    #[serde(default)]
    observability: RawObservability,
    #[serde(default)]
    deploy: RawDeploy,
    #[serde(default)]
    network: RawOrigin,
    #[serde(default)]
    security: RawOrigin,
}

#[derive(Debug, Default, Deserialize)]
struct RawObservability {
    metrics_bind: Option<String>,
    metrics_textfile_dir: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawDeploy {
    data_dir: Option<String>,
    setup_token_file: Option<String>,
    migrate_input: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RawOrigin {
    public_origin: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DaemonSettings {
    /// `None` disables the private metrics listener.
    pub metrics_bind: Option<SocketAddr>,
    pub metrics_token: Option<String>,
    pub metrics_textfile_dir: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub setup_token_file: PathBuf,
    pub migrate_input: Option<PathBuf>,
    pub public_origin: Option<String>,
}

fn non_empty(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

impl DaemonSettings {
    pub fn load(config_path: Option<&Path>) -> Result<Self> {
        let raw = match config_path {
            Some(path) => {
                let text = std::fs::read_to_string(path)
                    .with_context(|| format!("reading {}", path.display()))?;
                toml::from_str::<RawFile>(&text)
                    .with_context(|| format!("parsing [observability]/[deploy] in {}", path.display()))?
            }
            None => RawFile::default(),
        };
        Self::from_parts(raw, |k| std::env::var(k).ok())
    }

    fn from_parts(raw: RawFile, env: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let bind_raw = non_empty(env("BOS_METRICS_BIND"))
            .or(non_empty(raw.observability.metrics_bind))
            .unwrap_or_else(|| DEFAULT_METRICS_BIND.to_string());
        let metrics_bind = if bind_raw.eq_ignore_ascii_case("off") || bind_raw.eq_ignore_ascii_case("disabled") {
            None
        } else {
            Some(
                bind_raw
                    .parse::<SocketAddr>()
                    .with_context(|| format!("metrics_bind '{bind_raw}' is not an ip:port address"))?,
            )
        };

        let metrics_token = non_empty(env("BOS_METRICS_TOKEN"));
        if let Some(ref token) = metrics_token {
            if token.len() < MIN_METRICS_TOKEN_LEN {
                anyhow::bail!(
                    "BOS_METRICS_TOKEN must be at least {MIN_METRICS_TOKEN_LEN} characters"
                );
            }
        }

        let metrics_textfile_dir = non_empty(env("BOS_METRICS_TEXTFILE_DIR"))
            .or(non_empty(raw.observability.metrics_textfile_dir))
            .map(PathBuf::from);

        let data_dir = PathBuf::from(
            non_empty(env("BOS_DATA_DIR"))
                .or(non_empty(raw.deploy.data_dir))
                .unwrap_or_else(|| "./data".to_string()),
        );
        let setup_token_file = non_empty(env("BOS_SETUP_TOKEN_FILE"))
            .or(non_empty(raw.deploy.setup_token_file))
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join(SETUP_LINK_FILE_NAME));
        let migrate_input = non_empty(env("BOS_MIGRATE_INPUT"))
            .or(non_empty(raw.deploy.migrate_input))
            .map(PathBuf::from);
        let public_origin = non_empty(env("BOS_PUBLIC_ORIGIN"))
            .or(non_empty(raw.network.public_origin))
            .or(non_empty(raw.security.public_origin))
            .map(|o| o.trim_end_matches('/').to_string());

        Ok(Self {
            metrics_bind,
            metrics_token,
            metrics_textfile_dir,
            data_dir,
            setup_token_file,
            migrate_input,
            public_origin,
        })
    }
}

/// A metrics listener reachable beyond loopback must carry a scrape token in production.
pub fn validate_metrics_exposure(
    bind: Option<SocketAddr>,
    token: Option<&str>,
    production: bool,
) -> Result<()> {
    let Some(addr) = bind else {
        return Ok(());
    };
    if addr.ip().is_loopback() || token.is_some() {
        return Ok(());
    }
    if production {
        anyhow::bail!(
            "metrics listener {addr} is not loopback and BOS_METRICS_TOKEN is unset; refusing to expose unauthenticated metrics in production"
        );
    }
    tracing::warn!(%addr, "metrics listener is not loopback and has no scrape token (non-production profile)");
    Ok(())
}

pub fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

pub fn is_production() -> bool {
    std::env::var("BOS_ENV")
        .map(|v| v.trim().eq_ignore_ascii_case("production"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn settings(toml_src: &str, env: &[(&str, &str)]) -> Result<DaemonSettings> {
        let raw: RawFile = toml::from_str(toml_src).expect("valid toml");
        let map: HashMap<String, String> =
            env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        DaemonSettings::from_parts(raw, |k| map.get(k).cloned())
    }

    #[test]
    fn defaults_bind_metrics_to_loopback_and_setup_file_under_data_dir() {
        let s = settings("[node]\nname = \"x\"\n", &[]).expect("defaults");
        assert_eq!(s.metrics_bind, Some("127.0.0.1:9464".parse().expect("addr")));
        assert_eq!(s.setup_token_file, PathBuf::from("./data").join("setup-url.txt"));
        assert!(s.metrics_token.is_none());
    }

    #[test]
    fn env_overrides_file_and_off_disables_listener() {
        let s = settings(
            "[observability]\nmetrics_bind = \"0.0.0.0:9464\"\n[deploy]\ndata_dir = \"/srv/bos\"\n",
            &[("BOS_METRICS_BIND", "off")],
        )
        .expect("parsed");
        assert!(s.metrics_bind.is_none());
        assert_eq!(s.setup_token_file, PathBuf::from("/srv/bos").join("setup-url.txt"));
    }

    #[test]
    fn short_metrics_token_is_rejected() {
        let err = settings("", &[("BOS_METRICS_TOKEN", "short")]).expect_err("must fail");
        assert!(err.to_string().contains("at least"), "{err}");
    }

    #[test]
    fn public_origin_falls_back_to_network_then_security_tables() {
        let s = settings("[security]\npublic_origin = \"https://erp.example.in/\"\n", &[]).expect("parsed");
        assert_eq!(s.public_origin.as_deref(), Some("https://erp.example.in"));
    }

    #[test]
    fn non_loopback_metrics_without_token_fails_closed_in_production() {
        let public: SocketAddr = "0.0.0.0:9464".parse().expect("addr");
        let local: SocketAddr = "127.0.0.1:9464".parse().expect("addr");
        assert!(validate_metrics_exposure(Some(public), None, true).is_err());
        assert!(validate_metrics_exposure(Some(public), Some("0123456789abcdef"), true).is_ok());
        assert!(validate_metrics_exposure(Some(local), None, true).is_ok());
        assert!(validate_metrics_exposure(None, None, true).is_ok());
        assert!(validate_metrics_exposure(Some(public), None, false).is_ok());
    }
}
