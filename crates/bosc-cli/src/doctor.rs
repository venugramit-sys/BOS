//! `bosc doctor`: production-readiness checks for a node config, its environment and its
//! database role. Exits non-zero when any check fails.

use crate::redact::mask_db_url;
use anyhow::Result;
use bosc_runtime::NodeConfig;
use std::net::IpAddr;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Level {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone)]
pub(crate) struct Finding {
    pub id: &'static str,
    pub level: Level,
    pub message: String,
}

impl Finding {
    fn new(id: &'static str, level: Level, message: impl Into<String>) -> Self {
        Self { id, level, message: message.into() }
    }
}

fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().trim_start_matches('[').trim_end_matches(']');
    h.eq_ignore_ascii_case("localhost") || h.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn raw_str<'a>(raw: &'a toml::Value, table: &str, key: &str) -> Option<&'a str> {
    raw.get(table)?.get(key)?.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn url_user_and_password(url: &str) -> (Option<String>, Option<String>) {
    let Some(scheme_end) = url.find("://") else {
        return (None, None);
    };
    let after = &url[scheme_end + 3..];
    let authority = &after[..after.find(['/', '?', '#']).unwrap_or(after.len())];
    let Some(at) = authority.rfind('@') else {
        return (None, None);
    };
    match authority[..at].split_once(':') {
        Some((u, p)) => (Some(u.to_string()), Some(p.to_string())),
        None => (Some(authority[..at].to_string()), None),
    }
}

/// Pure configuration checks (no network). `env` is injected for testability.
pub(crate) fn evaluate_config(
    cfg: &NodeConfig,
    raw: &toml::Value,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let production = env("BOS_ENV").is_some_and(|v| v.trim().eq_ignore_ascii_case("production"));

    if production {
        out.push(Finding::new("profile", Level::Pass, "BOS_ENV=production"));
    } else if is_loopback_host(&cfg.network.host) {
        out.push(Finding::new("profile", Level::Warn, "BOS_ENV is not 'production' (acceptable only for a loopback dev node)"));
    } else {
        out.push(Finding::new(
            "bind",
            Level::Fail,
            format!("network.host '{}' is reachable beyond loopback but BOS_ENV is not 'production'", cfg.network.host),
        ));
    }

    if cfg.network.cors_origins.iter().any(|o| o.trim() == "*") {
        out.push(Finding::new("cors", Level::Fail, "wildcard CORS origin '*' (set explicit https origins or BOS_CORS_ORIGINS)"));
    } else if cfg.network.cors_origins.iter().any(|o| o.trim().starts_with("http://") && !o.contains("localhost") && !o.contains("127.0.0.1")) {
        out.push(Finding::new("cors", Level::Warn, "a non-local CORS origin uses plain http://"));
    } else {
        out.push(Finding::new("cors", Level::Pass, "explicit CORS origins"));
    }

    if cfg.email.enabled && cfg.email.connector.eq_ignore_ascii_case("dev_mailbox") {
        out.push(Finding::new("email", Level::Fail, "email.connector = 'dev_mailbox' (password resets and MFA mail never leave the node)"));
    } else {
        out.push(Finding::new("email", Level::Pass, format!("email connector '{}'", cfg.email.connector)));
    }

    let public_origin = env("BOS_PUBLIC_ORIGIN")
        .filter(|v| !v.trim().is_empty())
        .or_else(|| raw_str(raw, "network", "public_origin").map(str::to_string))
        .or_else(|| raw_str(raw, "security", "public_origin").map(str::to_string));
    match public_origin {
        Some(origin) if origin.starts_with("https://") => {
            out.push(Finding::new("public_origin", Level::Pass, format!("public origin {origin}")))
        }
        Some(origin) => out.push(Finding::new("public_origin", Level::Fail, format!("public origin '{origin}' is not https"))),
        None => out.push(Finding::new(
            "public_origin",
            Level::Fail,
            "no public origin configured ([network].public_origin or BOS_PUBLIC_ORIGIN); links in mail and the setup URL cannot be trusted",
        )),
    }

    if !cfg.security.require_signed_packages {
        out.push(Finding::new("packages", Level::Fail, "security.require_signed_packages = false (unsigned .bospkg bundles are accepted)"));
    } else if cfg.security.package_public_key.trim().is_empty() {
        out.push(Finding::new("packages", Level::Fail, "require_signed_packages is on but security.package_public_key is empty"));
    } else {
        out.push(Finding::new("packages", Level::Pass, "signed packages required"));
    }

    if cfg.security.maintenance_mode {
        out.push(Finding::new("maintenance", Level::Fail, "security.maintenance_mode = true bypasses authentication"));
    }
    if cfg.security.auto_fallback_on_auth_failure {
        out.push(Finding::new("auth_fallback", Level::Fail, "security.auto_fallback_on_auth_failure = true grants emergency super-admin on auth errors"));
    }

    for (label, url) in [
        ("app", cfg.database.get_app_url()),
        ("owner", cfg.database.get_owner_url()),
    ] {
        let (user, password) = url_user_and_password(url);
        if user.as_deref() == Some("postgres") && password.as_deref() == Some("postgres") {
            out.push(Finding::new("db_credentials", Level::Fail, format!("{label} URL uses the default postgres:postgres credentials ({})", mask_db_url(url))));
        }
    }
    if cfg.database.get_app_url() == cfg.database.get_owner_url() {
        out.push(Finding::new("db_roles", Level::Fail, "app and owner database URLs are identical; the app must use a non-owner role"));
    }

    let metrics_bind = env("BOS_METRICS_BIND")
        .filter(|v| !v.trim().is_empty())
        .or_else(|| raw_str(raw, "observability", "metrics_bind").map(str::to_string))
        .unwrap_or_else(|| "127.0.0.1:9464".to_string());
    let metrics_token = env("BOS_METRICS_TOKEN").filter(|v| !v.trim().is_empty());
    let metrics_off = metrics_bind.eq_ignore_ascii_case("off") || metrics_bind.eq_ignore_ascii_case("disabled");
    let metrics_loopback = metrics_bind
        .rsplit_once(':')
        .map(|(host, _)| is_loopback_host(host))
        .unwrap_or(false);
    if !metrics_off && !metrics_loopback && metrics_token.is_none() {
        out.push(Finding::new("metrics", Level::Fail, format!("metrics listener {metrics_bind} is not loopback and BOS_METRICS_TOKEN is unset")));
    } else {
        out.push(Finding::new("metrics", Level::Pass, format!("metrics listener {metrics_bind}")));
    }

    let backup_method = env("BOS_BACKUP_METHOD")
        .filter(|v| !v.trim().is_empty())
        .or_else(|| raw_str(raw, "backup", "method").map(str::to_string));
    match backup_method.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("pgbackrest") => {
            let stanza = env("PGBACKREST_STANZA").or_else(|| raw_str(raw, "backup", "stanza").map(str::to_string));
            if stanza.is_some() {
                out.push(Finding::new("backup", Level::Pass, "pgBackRest backups configured"));
            } else {
                out.push(Finding::new("backup", Level::Fail, "backup method pgbackrest without a stanza ([backup].stanza or PGBACKREST_STANZA)"));
            }
        }
        Some("managed") | Some("logical") => {
            out.push(Finding::new("backup", Level::Pass, format!("backup method '{}'", backup_method.unwrap_or_default())))
        }
        Some(other) => out.push(Finding::new("backup", Level::Fail, format!("unknown backup method '{other}' (pgbackrest | logical | managed)"))),
        None => out.push(Finding::new("backup", Level::Fail, "no backup configuration ([backup].method or BOS_BACKUP_METHOD)")),
    }
    out
}

async fn evaluate_database(cfg: &NodeConfig, raw: &toml::Value) -> Vec<Finding> {
    let mut out = Vec::new();
    let url = cfg.database.get_app_url();
    let pool = match sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(cfg.database.connection_timeout_seconds.max(3)))
        .connect(url)
        .await
    {
        Ok(p) => p,
        Err(e) => {
            out.push(Finding::new("db_connect", Level::Fail, format!("cannot connect to {}: {e}", mask_db_url(url))));
            return out;
        }
    };
    match sqlx::query_as::<_, (bool, bool)>("SELECT rolsuper, rolbypassrls FROM pg_roles WHERE rolname = current_user")
        .fetch_one(&pool)
        .await
    {
        Ok((true, _)) => out.push(Finding::new("db_role", Level::Fail, "app database role is a PostgreSQL superuser")),
        Ok((false, true)) => out.push(Finding::new("db_role", Level::Fail, "app database role has BYPASSRLS (tenant isolation is not enforced)")),
        Ok((false, false)) => out.push(Finding::new("db_role", Level::Pass, "app role is NOSUPERUSER NOBYPASSRLS")),
        Err(e) => out.push(Finding::new("db_role", Level::Fail, format!("could not read role attributes: {e}"))),
    }
    let method = raw_str(raw, "backup", "method").map(str::to_ascii_lowercase)
        .or_else(|| std::env::var("BOS_BACKUP_METHOD").ok().map(|v| v.to_ascii_lowercase()));
    if method.as_deref() == Some("pgbackrest") {
        match sqlx::query_scalar::<_, String>("SELECT current_setting('archive_mode')").fetch_one(&pool).await {
            Ok(mode) if mode == "on" || mode == "always" => {
                out.push(Finding::new("wal_archive", Level::Pass, format!("archive_mode = {mode}")))
            }
            Ok(mode) => out.push(Finding::new("wal_archive", Level::Fail, format!("archive_mode = {mode}; PITR is impossible"))),
            Err(e) => out.push(Finding::new("wal_archive", Level::Warn, format!("could not read archive_mode: {e}"))),
        }
    }
    pool.close().await;
    out
}

pub(crate) async fn run_doctor(config: &Path, offline: bool, json: bool) -> Result<()> {
    let config = crate::node_cmd::resolve_node_config_path(config)
        .unwrap_or_else(|| config.to_path_buf());
    let config = config.as_path();
    let raw_text = std::fs::read_to_string(config)
        .map_err(|e| anyhow::anyhow!("cannot read '{}': {e}", config.display()))?;
    let raw: toml::Value = toml::from_str(&raw_text)
        .map_err(|e| anyhow::anyhow!("'{}' is not valid TOML: {e}", config.display()))?;
    // Deserialize without NodeConfig::validate so doctor can report bind/CORS/security
    // findings instead of aborting before any check runs (e.g. host = "0.0.0.0" in bos-node.toml).
    let cfg: NodeConfig = toml::from_str(&raw_text)
        .map_err(|e| anyhow::anyhow!("'{}' is not a valid node config: {e}", config.display()))?;
    let mut findings = evaluate_config(&cfg, &raw, &|k| std::env::var(k).ok());
    match cfg.validate() {
        Ok(()) => findings.push(Finding::new("config_validate", Level::Pass, "NodeConfig::validate ok")),
        Err(e) => findings.push(Finding::new(
            "config_validate",
            Level::Fail,
            format!("NodeConfig::validate: {e}"),
        )),
    }
    if !offline {
        findings.extend(evaluate_database(&cfg, &raw).await);
    }
    let failures = findings.iter().filter(|f| f.level == Level::Fail).count();
    let warnings = findings.iter().filter(|f| f.level == Level::Warn).count();

    if json {
        let items: Vec<serde_json::Value> = findings
            .iter()
            .map(|f| serde_json::json!({
                "id": f.id,
                "level": match f.level { Level::Pass => "pass", Level::Warn => "warn", Level::Fail => "fail" },
                "message": f.message,
            }))
            .collect();
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({
            "config": config.display().to_string(),
            "failures": failures,
            "warnings": warnings,
            "findings": items,
        }))?);
    } else {
        println!("bosc doctor: {}", config.display());
        for f in &findings {
            let tag = match f.level {
                Level::Pass => "PASS",
                Level::Warn => "WARN",
                Level::Fail => "FAIL",
            };
            println!("  [{tag}] {:<15} {}", f.id, f.message);
        }
        println!("{failures} failure(s), {warnings} warning(s)");
    }
    if failures > 0 {
        anyhow::bail!("bosc doctor found {failures} failing check(s)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn run(toml_src: &str, env: &[(&str, &str)]) -> Vec<Finding> {
        let raw: toml::Value = toml::from_str(toml_src).expect("toml");
        let cfg: NodeConfig = toml::from_str(toml_src).expect("node config");
        let map: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        evaluate_config(&cfg, &raw, &|k| map.get(k).cloned())
    }

    fn level(findings: &[Finding], id: &str) -> Option<Level> {
        findings.iter().find(|f| f.id == id).map(|f| f.level)
    }

    const UNSAFE: &str = r#"
[network]
host = "0.0.0.0"
cors_origins = ["*"]
[database]
url = "postgres://postgres:postgres@db:5432/bos"
[email]
connector = "dev_mailbox"
"#;

    const SAFE: &str = r#"
[network]
host = "0.0.0.0"
cors_origins = ["https://erp.example.in"]
public_origin = "https://erp.example.in"
[database]
url = "postgres://bos_app:x@pgbouncer:6432/bos"
owner_url = "postgres://bos_owner:y@postgres:5432/bos"
[security]
require_signed_packages = true
package_public_key = "ab12"
[email]
connector = "smtp"
[backup]
method = "pgbackrest"
stanza = "bos"
"#;

    #[test]
    fn unsafe_defaults_fail_each_check() {
        let f = run(UNSAFE, &[]);
        for id in ["bind", "cors", "email", "public_origin", "packages", "db_credentials", "db_roles", "backup"] {
            assert_eq!(level(&f, id), Some(Level::Fail), "{id} should fail: {f:?}");
        }
    }

    #[test]
    fn hardened_config_passes() {
        let f = run(SAFE, &[("BOS_ENV", "production"), ("BOS_METRICS_TOKEN", "0123456789abcdef")]);
        let fails: Vec<_> = f.iter().filter(|x| x.level == Level::Fail).collect();
        assert!(fails.is_empty(), "unexpected failures: {fails:?}");
    }

    #[test]
    fn exposed_metrics_without_token_fail() {
        let f = run(SAFE, &[("BOS_ENV", "production"), ("BOS_METRICS_BIND", "0.0.0.0:9464")]);
        assert_eq!(level(&f, "metrics"), Some(Level::Fail));
        let f = run(SAFE, &[("BOS_ENV", "production"), ("BOS_METRICS_BIND", "[::1]:9464")]);
        assert_eq!(level(&f, "metrics"), Some(Level::Pass));
    }

    #[test]
    fn loopback_dev_node_only_warns_about_profile() {
        let f = run("[network]\nhost = \"127.0.0.1\"\n[database]\nurl = \"postgres://a:b@localhost/x\"\n", &[]);
        assert_eq!(level(&f, "profile"), Some(Level::Warn));
        assert_eq!(level(&f, "bind"), None);
    }
}
