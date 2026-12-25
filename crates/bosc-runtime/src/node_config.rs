use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum NodeConfigError {
    #[error("Failed to read node configuration file '{0}': {1}")]
    IoError(String, #[source] std::io::Error),
    #[error("Failed to parse TOML configuration from '{0}': {1}")]
    ParseError(String, #[source] toml::de::Error),
    #[error("Configuration validation error: {0}")]
    ValidationError(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeRole {
    /// Serves UI static files, API endpoints, and runs background BNW worker
    AllInOne,
    /// Interactive user node: serves UI static files and API endpoints (no BNW worker)
    Interactive,
    /// Headless BOS Server Node Application Server (BNW) worker: runs background batch jobs and outbox
    NasWorker,
    /// Headless API Gateway node optimized for external integrations
    ApiGateway,
}

impl Default for NodeRole {
    fn default() -> Self {
        NodeRole::AllInOne
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeSection {
    #[serde(default = "default_node_id")]
    pub id: String,
    #[serde(default = "default_node_name")]
    pub name: String,
    #[serde(default)]
    pub role: NodeRole,
}

fn default_node_id() -> String {
    "node-primary-01".to_string()
}

fn default_node_name() -> String {
    "BOS Enterprise Application Server Node".to_string()
}

impl Default for NodeSection {
    fn default() -> Self {
        Self {
            id: default_node_id(),
            name: default_node_name(),
            role: NodeRole::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkSection {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub cors_origins: Vec<String>,
    /// Externally visible origin (`https://erp.example.com`). Used for OIDC redirect URIs and the
    /// cookie-request Origin allow-list. Required in production when binding a non-loopback address.
    #[serde(default)]
    pub public_origin: Option<String>,
    /// CIDR blocks (or single IPs) of reverse proxies whose `X-Forwarded-For` / `X-Real-IP` /
    /// `X-Forwarded-Proto` headers are honoured. Empty means forwarding headers are ignored.
    #[serde(default)]
    pub trusted_proxies: Vec<String>,
    /// Outside production, permits a non-loopback bind (trusted LAN dev box). Production ignores this
    /// flag and always requires `public_origin`.
    #[serde(default)]
    pub allow_public_bind: bool,
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}

fn default_port() -> u16 {
    3000
}

impl Default for NetworkSection {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            cors_origins: Vec::new(),
            public_origin: None,
            trusted_proxies: Vec::new(),
            allow_public_bind: false,
        }
    }
}

/// True for `localhost`, `127.0.0.0/8`, and `::1` (with or without brackets).
pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost") {
        return true;
    }
    h.parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false)
}

/// Canonical `scheme://host[:port]` form of an http(s) origin, or `None` when it is not one.
pub fn normalize_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "*" {
        return None;
    }
    let url = reqwest::Url::parse(trimmed).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

/// An IPv4/IPv6 network in CIDR form; a bare address is a /32 or /128.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpCidr {
    addr: std::net::IpAddr,
    prefix: u8,
}

impl IpCidr {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let (addr_part, prefix_part) = match trimmed.split_once('/') {
            Some((a, p)) => (a.trim(), Some(p.trim())),
            None => (trimmed, None),
        };
        let addr: std::net::IpAddr = addr_part.parse().ok()?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix_part {
            Some(p) => p.parse::<u8>().ok().filter(|v| *v <= max)?,
            None => max,
        };
        Some(Self { addr, prefix })
    }

    pub fn contains(&self, ip: &std::net::IpAddr) -> bool {
        let ip = canonical_ip(*ip);
        match (canonical_ip(self.addr), ip) {
            (std::net::IpAddr::V4(net), std::net::IpAddr::V4(candidate)) => {
                let mask = u32::MAX.checked_shl(32 - u32::from(self.prefix)).unwrap_or(0);
                (u32::from(net) & mask) == (u32::from(candidate) & mask)
            }
            (std::net::IpAddr::V6(net), std::net::IpAddr::V6(candidate)) => {
                let mask = u128::MAX.checked_shl(128 - u32::from(self.prefix)).unwrap_or(0);
                (u128::from(net) & mask) == (u128::from(candidate) & mask)
            }
            _ => false,
        }
    }
}

/// IPv4-mapped IPv6 addresses (`::ffff:a.b.c.d`) compare as their IPv4 form.
pub fn canonical_ip(ip: std::net::IpAddr) -> std::net::IpAddr {
    match ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(std::net::IpAddr::V4)
            .unwrap_or(std::net::IpAddr::V6(v6)),
        v4 => v4,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiSection {
    #[serde(default = "default_ui_enabled")]
    pub enabled: bool,
    #[serde(default = "default_static_dir")]
    pub static_dir: String,
    #[serde(default = "default_index_file")]
    pub index_file: String,
}

fn default_ui_enabled() -> bool {
    true
}

fn default_static_dir() -> String {
    "./ui/dist".to_string()
}

fn default_index_file() -> String {
    "index.html".to_string()
}

impl Default for UiSection {
    fn default() -> Self {
        Self {
            enabled: default_ui_enabled(),
            static_dir: default_static_dir(),
            index_file: default_index_file(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseSection {
    /// No built-in default: set `[database].url` or `BOS_DATABASE_URL` / `DATABASE_URL`.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub owner_url: Option<String>,
    #[serde(default)]
    pub app_url: Option<String>,
    #[serde(default)]
    pub replica_url: Option<String>,
    /// Direct PostgreSQL URL used for LISTEN/NOTIFY (bypasses PgBouncer transaction pooling when set).
    #[serde(default)]
    pub listen_url: Option<String>,
    #[serde(default = "default_min_pool")]
    pub min_pool_size: u32,
    #[serde(default = "default_max_pool")]
    pub max_pool_size: u32,
    #[serde(default = "default_storage_strategy")]
    pub storage_strategy: String,
    #[serde(default = "default_connection_timeout")]
    pub connection_timeout_seconds: u64,
    #[serde(default = "default_idle_timeout")]
    pub idle_timeout_seconds: u64,
    #[serde(default = "default_max_lifetime")]
    pub max_lifetime_seconds: u64,
}

impl DatabaseSection {
    pub fn get_app_url(&self) -> &str {
        self.app_url.as_deref().unwrap_or(&self.url)
    }

    pub fn get_owner_url(&self) -> &str {
        self.owner_url.as_deref().unwrap_or(&self.url)
    }

    pub fn get_replica_url(&self) -> &str {
        self.replica_url.as_deref().unwrap_or(self.get_app_url())
    }

    pub fn get_listen_url(&self) -> &str {
        self.listen_url.as_deref().unwrap_or(self.get_owner_url())
    }
}

fn default_min_pool() -> u32 {
    5
}

fn default_max_pool() -> u32 {
    30
}

fn default_storage_strategy() -> String {
    "shared_rls".to_string()
}

fn default_connection_timeout() -> u64 {
    10
}

fn default_idle_timeout() -> u64 {
    600
}

fn default_max_lifetime() -> u64 {
    1800
}

impl Default for DatabaseSection {
    fn default() -> Self {
        Self {
            url: String::new(),
            owner_url: None,
            app_url: None,
            replica_url: None,
            listen_url: None,
            min_pool_size: default_min_pool(),
            max_pool_size: default_max_pool(),
            storage_strategy: default_storage_strategy(),
            connection_timeout_seconds: default_connection_timeout(),
            idle_timeout_seconds: default_idle_timeout(),
            max_lifetime_seconds: default_max_lifetime(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefaultsSection {
    #[serde(default = "default_tenant_code")]
    pub default_tenant: String,
    #[serde(default = "default_company_code")]
    pub default_company: String,
}

fn default_tenant_code() -> String {
    "DEFAULT".to_string()
}

fn default_company_code() -> String {
    "MAIN".to_string()
}

impl Default for DefaultsSection {
    fn default() -> Self {
        Self {
            default_tenant: default_tenant_code(),
            default_company: default_company_code(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NasWorkerSection {
    #[serde(default = "default_nas_enabled")]
    pub enabled: bool,
    #[serde(default = "default_poll_interval")]
    pub poll_interval_ms: u64,
    #[serde(default = "default_batch_size")]
    pub batch_size: i64,
    #[serde(default = "default_bool_true")]
    pub process_outbox: bool,
    #[serde(default = "default_bool_true")]
    pub process_job_queue: bool,
}

fn default_nas_enabled() -> bool {
    true
}

fn default_poll_interval() -> u64 {
    1000
}

fn default_batch_size() -> i64 {
    50
}

fn default_bool_true() -> bool {
    true
}

impl Default for NasWorkerSection {
    fn default() -> Self {
        Self {
            enabled: default_nas_enabled(),
            poll_interval_ms: default_poll_interval(),
            batch_size: default_batch_size(),
            process_outbox: default_bool_true(),
            process_job_queue: default_bool_true(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecuritySection {
    /// When true, enables emergency fallback super-admin access or bypasses auth in maintenance mode
    #[serde(default)]
    pub maintenance_mode: bool,
    /// Fallback emergency username
    #[serde(default = "default_emergency_username")]
    pub emergency_username: String,
    /// Fallback emergency display name
    #[serde(default = "default_emergency_name")]
    pub emergency_name: String,
    /// Roles assigned to the emergency super admin session
    #[serde(default = "default_emergency_roles")]
    pub emergency_roles: Vec<String>,
    /// When true, automatically activates emergency super-admin session if the .bos auth module fails/breaks
    #[serde(default)]
    pub auto_fallback_on_auth_failure: bool,
    /// When true, package install requires an ed25519 signature over the manifest checksum.
    #[serde(default)]
    pub require_signed_packages: bool,
    /// Hex-encoded ed25519 public key used when `require_signed_packages` is on.
    #[serde(default)]
    pub package_public_key: String,
    /// Optional WebAuthn Relying Party ID validated against authenticatorData rpIdHash.
    #[serde(default)]
    pub webauthn_rp_id: Option<String>,
    /// Optional explicit list of allowed WebAuthn clientDataJSON origins.
    #[serde(default)]
    pub webauthn_allowed_origins: Vec<String>,
    /// WebAuthn `userVerification` policy: `"required"` (default; the UV flag must be set on every
    /// assertion) or `"preferred"` (UV requested but not enforced; rejected in production).
    #[serde(default = "default_passkey_user_verification")]
    pub passkey_user_verification: String,
}

fn default_passkey_user_verification() -> String {
    "required".to_string()
}

impl SecuritySection {
    /// True unless the policy is explicitly `"preferred"`.
    pub fn passkey_uv_required(&self) -> bool {
        !self.passkey_user_verification.trim().eq_ignore_ascii_case("preferred")
    }
}

fn default_emergency_username() -> String {
    "emergency.admin".to_string()
}

fn default_emergency_name() -> String {
    "Emergency Maintenance Administrator".to_string()
}

fn default_emergency_roles() -> Vec<String> {
    vec![
        "SUPER".to_string(),
        "Admin".to_string(),
        "Global Admin".to_string(),
    ]
}

impl Default for SecuritySection {
    fn default() -> Self {
        Self {
            maintenance_mode: false,
            emergency_username: default_emergency_username(),
            emergency_name: default_emergency_name(),
            emergency_roles: default_emergency_roles(),
            auto_fallback_on_auth_failure: false,
            require_signed_packages: false,
            package_public_key: String::new(),
            webauthn_rp_id: None,
            webauthn_allowed_origins: Vec::new(),
            passkey_user_verification: default_passkey_user_verification(),
        }
    }
}

/// Compiled page artifacts (Svelte 5 page modules) served from disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PagesSection {
    #[serde(default = "default_bool_true")]
    pub enabled: bool,
    /// Root of the content-addressed artifact store (`<root>/<db_key>/<Page>.<hash>.js`).
    #[serde(default = "default_artifact_dir")]
    pub artifact_dir: String,
    /// Folder holding `svelte-compiler.js` and `version.json` from the UI runtime build.
    /// Defaults to `<ui.static_dir>/bos-runtime`.
    #[serde(default)]
    pub runtime_dir: Option<String>,
    /// Svelte compiler worker threads; 0 = min(CPU cores, 4).
    #[serde(default)]
    pub compiler_workers: usize,
    /// Folders searched for pre-built artifacts (`bosc package build` output) before compiling.
    #[serde(default = "default_seed_dirs")]
    pub seed_dirs: Vec<String>,
}

fn default_artifact_dir() -> String {
    "./data/page-artifacts".to_string()
}

fn default_seed_dirs() -> Vec<String> {
    vec!["./dist/packages".to_string()]
}

impl Default for PagesSection {
    fn default() -> Self {
        Self {
            enabled: true,
            artifact_dir: default_artifact_dir(),
            runtime_dir: None,
            compiler_workers: 0,
            seed_dirs: default_seed_dirs(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailSection {
    #[serde(default = "default_bool_true")]
    pub enabled: bool,
    #[serde(default = "default_email_connector")]
    pub connector: String,
    #[serde(default)]
    pub public_base_url: Option<String>,
    #[serde(default = "default_email_from_name")]
    pub from_name: String,
    #[serde(default = "default_email_from_address")]
    pub from_email: String,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub smtp_host: Option<String>,
    #[serde(default = "default_smtp_port")]
    pub smtp_port: u16,
    #[serde(default)]
    pub smtp_username: Option<String>,
    #[serde(default)]
    pub smtp_password: Option<String>,
    #[serde(default = "default_smtp_tls_mode")]
    pub smtp_tls_mode: String,
    #[serde(default)]
    pub api_endpoint: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default = "default_email_timeout")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub allow_private_relay: bool,
}

fn default_email_connector() -> String {
    if cfg!(feature = "dev-mailbox") {
        "dev_mailbox".to_string()
    } else {
        "smtp".to_string()
    }
}

fn default_email_from_name() -> String {
    "BOS Enterprise".to_string()
}

fn default_email_from_address() -> String {
    "noreply@bos.local".to_string()
}

fn default_smtp_port() -> u16 {
    587
}

fn default_smtp_tls_mode() -> String {
    "starttls".to_string()
}

fn default_email_timeout() -> u64 {
    15
}

impl Default for EmailSection {
    fn default() -> Self {
        Self {
            enabled: true,
            connector: default_email_connector(),
            public_base_url: None,
            from_name: default_email_from_name(),
            from_email: default_email_from_address(),
            reply_to: None,
            smtp_host: None,
            smtp_port: default_smtp_port(),
            smtp_username: None,
            smtp_password: None,
            smtp_tls_mode: default_smtp_tls_mode(),
            api_endpoint: None,
            api_key: None,
            timeout_seconds: default_email_timeout(),
            allow_private_relay: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NodeConfig {
    #[serde(default)]
    pub node: NodeSection,
    #[serde(default)]
    pub network: NetworkSection,
    #[serde(default)]
    pub ui: UiSection,
    #[serde(default)]
    pub database: DatabaseSection,
    #[serde(default)]
    pub defaults: DefaultsSection,
    #[serde(default)]
    pub nas_worker: NasWorkerSection,
    #[serde(default)]
    pub security: SecuritySection,
    #[serde(default)]
    pub pages: PagesSection,
    #[serde(default)]
    pub email: EmailSection,
}

/// Stamp file created by `bosc auth break-glass --enable` next to the node config.
pub fn break_glass_stamp_path(config_path: &Path) -> std::path::PathBuf {
    let parent = config_path.parent().unwrap_or_else(|| Path::new("."));
    parent.join(".bos-break-glass")
}

fn break_glass_enabled(config_path: &Path) -> bool {
    if std::env::var("BOS_BREAK_GLASS")
        .map(|v| {
            let t = v.trim();
            t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes")
        })
        .unwrap_or(false)
    {
        return true;
    }
    break_glass_stamp_path(config_path).is_file()
}

fn expand_env_vars(raw: &str) -> String {
    let mut result = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '$' && chars.peek() == Some(&'{') {
            chars.next(); // consume '{'
            let mut expr = String::new();
            while let Some(&c) = chars.peek() {
                chars.next();
                if c == '}' {
                    break;
                }
                expr.push(c);
            }

            let (var_name, default_val) = match expr.split_once(":-") {
                Some((var, def)) => (var.trim(), Some(def)),
                None => (expr.trim(), None),
            };

            if let Ok(val) = std::env::var(var_name) {
                result.push_str(&val);
            } else if let Some(def) = default_val {
                result.push_str(def);
            }
        } else {
            result.push(ch);
        }
    }

    result
}

fn inject_password_if_missing(url: &str, password: &str) -> String {
    if password.is_empty() {
        return url.to_string();
    }
    if let Some(scheme_idx) = url.find("://") {
        let after_scheme = &url[scheme_idx + 3..];
        if let Some(at_idx) = after_scheme.find('@') {
            let auth = &after_scheme[..at_idx];
            if !auth.contains(':') && !auth.is_empty() {
                let rest = &after_scheme[at_idx..];
                return format!("{}://{}:{}{}", &url[..scheme_idx], auth, password, rest);
            }
        }
    }
    url.to_string()
}

fn extract_db_username(url: &str) -> Option<String> {
    if let Some(scheme_idx) = url.find("://") {
        let after_scheme = &url[scheme_idx + 3..];
        if let Some(at_idx) = after_scheme.find('@') {
            let auth = &after_scheme[..at_idx];
            let user = auth.split(':').next().unwrap_or("").trim();
            if !user.is_empty() {
                return Some(user.to_ascii_lowercase());
            }
        }
    }
    None
}

impl NodeConfig {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self, NodeConfigError> {
        let path_ref = path.as_ref();
        let display_path = path_ref.display().to_string();
        let content = fs::read_to_string(path_ref)
            .map_err(|e| NodeConfigError::IoError(display_path.clone(), e))?;
        let expanded = expand_env_vars(&content);
        let mut config: NodeConfig =
            toml::from_str(&expanded).map_err(|e| NodeConfigError::ParseError(display_path, e))?;
        config.apply_env_overrides();
        config.validate()?;
        // Break-glass stamp / env enables maintenance after production TOML validation.
        if break_glass_enabled(path_ref) {
            config.security.maintenance_mode = true;
        }
        Ok(config)
    }

    /// Built-in defaults plus environment overrides, validated. Used when no config file exists;
    /// fails when no database URL is supplied through `BOS_DATABASE_URL` / `DATABASE_URL`.
    pub fn from_env() -> Result<Self, NodeConfigError> {
        let mut config = NodeConfig::default();
        config.apply_env_overrides();
        config.validate()?;
        Ok(config)
    }

    pub fn apply_env_overrides(&mut self) {
        if let Ok(url) = std::env::var("BOS_DATABASE_URL").or_else(|_| std::env::var("DATABASE_URL")) {
            if !url.trim().is_empty() {
                self.database.url = url;
            }
        }
        if let Ok(app_url) = std::env::var("BOS_DATABASE_APP_URL").or_else(|_| std::env::var("DATABASE_APP_URL")) {
            if !app_url.trim().is_empty() {
                self.database.app_url = Some(app_url);
            }
        }
        if let Ok(owner_url) = std::env::var("BOS_DATABASE_OWNER_URL").or_else(|_| std::env::var("DATABASE_OWNER_URL")) {
            if !owner_url.trim().is_empty() {
                self.database.owner_url = Some(owner_url);
            }
        }
        if let Ok(replica_url) = std::env::var("BOS_DATABASE_REPLICA_URL").or_else(|_| std::env::var("DATABASE_REPLICA_URL")) {
            if !replica_url.trim().is_empty() {
                self.database.replica_url = Some(replica_url);
            }
        }
        if let Ok(listen_url) = std::env::var("BOS_DATABASE_LISTEN_URL").or_else(|_| std::env::var("DATABASE_LISTEN_URL")) {
            if !listen_url.trim().is_empty() {
                self.database.listen_url = Some(listen_url);
            }
        }
        if let Ok(cors_raw) = std::env::var("BOS_CORS_ORIGINS") {
            let parsed: Vec<String> = cors_raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !parsed.is_empty() {
                self.network.cors_origins = parsed;
            }
        }
        if let Ok(origin) = std::env::var("BOS_PUBLIC_ORIGIN") {
            let trimmed = origin.trim();
            if !trimmed.is_empty() {
                self.network.public_origin = Some(trimmed.trim_end_matches('/').to_string());
            }
        }
        if let Ok(proxies_raw) = std::env::var("BOS_TRUSTED_PROXIES") {
            let parsed: Vec<String> = proxies_raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !parsed.is_empty() {
                self.network.trusted_proxies = parsed;
            }
        }
        if let Ok(rp_id) = std::env::var("BOS_WEBAUTHN_RP_ID") {
            let trimmed = rp_id.trim();
            if !trimmed.is_empty() {
                self.security.webauthn_rp_id = Some(trimmed.to_string());
            }
        }
        if let Ok(origins_raw) = std::env::var("BOS_WEBAUTHN_ALLOWED_ORIGINS") {
            let parsed: Vec<String> = origins_raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !parsed.is_empty() {
                self.security.webauthn_allowed_origins = parsed;
            }
        }

        if let Ok(pwd) = std::env::var("POSTGRES_APP_PASSWORD") {
            if !pwd.trim().is_empty() {
                if let Some(ref app_u) = self.database.app_url {
                    self.database.app_url = Some(inject_password_if_missing(app_u, &pwd));
                }
            }
        }
        if let Ok(pwd) = std::env::var("POSTGRES_PASSWORD") {
            if !pwd.trim().is_empty() {
                self.database.url = inject_password_if_missing(&self.database.url, &pwd);
                if let Some(ref owner_u) = self.database.owner_url {
                    self.database.owner_url = Some(inject_password_if_missing(owner_u, &pwd));
                }
                if let Some(ref listen_u) = self.database.listen_url {
                    self.database.listen_url = Some(inject_password_if_missing(listen_u, &pwd));
                }
                if self.database.app_url.is_none() && std::env::var("POSTGRES_APP_PASSWORD").is_err() {
                    // url is used as app_url
                } else if let Some(ref app_u) = self.database.app_url {
                    if std::env::var("POSTGRES_APP_PASSWORD").is_err() {
                        self.database.app_url = Some(inject_password_if_missing(app_u, &pwd));
                    }
                }
            }
        }

        self.apply_email_env_overrides();
    }

    pub fn apply_email_env_overrides(&mut self) {
        if let Ok(v) = std::env::var("BOS_EMAIL_ENABLED") {
            let clean = v.trim();
            if clean.eq_ignore_ascii_case("false") || clean == "0" {
                self.email.enabled = false;
            } else if clean.eq_ignore_ascii_case("true") || clean == "1" {
                self.email.enabled = true;
            }
        }
        if let Ok(v) = std::env::var("BOS_PUBLIC_BASE_URL") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.public_base_url = Some(clean.trim_end_matches('/').to_string());
            }
        }
        if let Ok(v) = std::env::var("BOS_EMAIL_FROM_NAME") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.from_name = clean.to_string();
            }
        }
        if let Ok(v) = std::env::var("BOS_EMAIL_FROM_ADDRESS") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.from_email = clean.to_string();
            }
        }
        if let Ok(v) = std::env::var("BOS_EMAIL_REPLY_TO") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.reply_to = Some(clean.to_string());
            }
        }
        if let Ok(v) = std::env::var("BOS_SMTP_HOST") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.smtp_host = Some(clean.to_string());
            }
        }
        if let Ok(v) = std::env::var("BOS_SMTP_PORT") {
            if let Ok(port) = v.trim().parse::<u16>() {
                if port > 0 {
                    self.email.smtp_port = port;
                }
            }
        }
        if let Ok(v) = std::env::var("BOS_SMTP_USERNAME") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.smtp_username = Some(clean.to_string());
            }
        }
        if let Ok(v) = std::env::var("BOS_SMTP_PASSWORD") {
            if !v.is_empty() {
                self.email.smtp_password = Some(v);
            }
        }
        if let Ok(v) = std::env::var("BOS_SMTP_TLS_MODE") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.smtp_tls_mode = clean.to_ascii_lowercase();
            }
        }
        if let Ok(v) = std::env::var("BOS_EMAIL_API_ENDPOINT") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.api_endpoint = Some(clean.to_string());
            }
        }
        if let Ok(v) = std::env::var("BOS_EMAIL_API_KEY") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.api_key = Some(clean.to_string());
            }
        }
        if let Ok(v) = std::env::var("BOS_EMAIL_TIMEOUT_SECS") {
            if let Ok(secs) = v.trim().parse::<u64>() {
                if secs > 0 {
                    self.email.timeout_seconds = secs;
                }
            }
        }
        if let Ok(v) = std::env::var("BOS_EMAIL_ALLOW_PRIVATE_RELAY") {
            let clean = v.trim();
            if clean.eq_ignore_ascii_case("true") || clean == "1" {
                self.email.allow_private_relay = true;
            } else if clean.eq_ignore_ascii_case("false") || clean == "0" {
                self.email.allow_private_relay = false;
            }
        }
        if let Ok(v) = std::env::var("BOS_EMAIL_CONNECTOR") {
            let clean = v.trim();
            if !clean.is_empty() {
                self.email.connector = clean.to_ascii_lowercase();
            }
        } else if self.email.connector == "dev_mailbox"
            && self
                .email
                .smtp_host
                .as_deref()
                .is_some_and(|h| !h.trim().is_empty())
        {
            self.email.connector = "smtp".to_string();
        }
    }

    pub fn validate(&self) -> Result<(), NodeConfigError> {
        let is_prod = std::env::var("BOS_ENV").map(|v| v.eq_ignore_ascii_case("production")).unwrap_or(false)
            || std::env::var("NODE_ENV").map(|v| v.eq_ignore_ascii_case("production")).unwrap_or(false);
        self.validate_internal(is_prod)
    }

    pub fn validate_internal(&self, is_prod: bool) -> Result<(), NodeConfigError> {
        if self.node.id.trim().is_empty() {
            return Err(NodeConfigError::ValidationError(
                "Node ID must not be empty".to_string(),
            ));
        }
        if self.database.url.trim().is_empty() {
            return Err(NodeConfigError::ValidationError(
                "No database URL configured. Set [database].url in the node TOML or the BOS_DATABASE_URL / DATABASE_URL environment variable; BOS has no built-in default connection string.".to_string(),
            ));
        }
        if self.database.max_pool_size < self.database.min_pool_size {
            return Err(NodeConfigError::ValidationError(
                "database.max_pool_size cannot be smaller than min_pool_size".to_string(),
            ));
        }
        if self.network.port == 0 {
            return Err(NodeConfigError::ValidationError(
                "network.port cannot be 0".to_string(),
            ));
        }
        for entry in &self.network.trusted_proxies {
            if IpCidr::parse(entry).is_none() {
                return Err(NodeConfigError::ValidationError(format!(
                    "network.trusted_proxies entry '{entry}' is not an IP address or CIDR block (e.g. '10.0.0.0/8')."
                )));
            }
        }
        if let Some(origin) = self.network.public_origin.as_deref() {
            if normalize_origin(origin).is_none() {
                return Err(NodeConfigError::ValidationError(format!(
                    "network.public_origin '{origin}' must be an http(s) origin such as 'https://erp.example.com'."
                )));
            }
        }
        self.validate_bind_policy(is_prod)?;

        if is_prod {
            if self.network.cors_origins.iter().any(|origin| origin.trim() == "*") {
                return Err(NodeConfigError::ValidationError(
                    "Production profile (BOS_ENV=production) refuses wildcard CORS origin '*' for security. Specify explicit allowed origins in [network.cors_origins].".to_string(),
                ));
            }
            if self.email.connector.trim().eq_ignore_ascii_case("dev_mailbox") {
                return Err(NodeConfigError::ValidationError(
                    "Production profile (BOS_ENV=production) refuses email connector 'dev_mailbox'. Configure smtp, resend, sendgrid, brevo or postmark in [email].".to_string(),
                ));
            }
            if self.security.maintenance_mode {
                return Err(NodeConfigError::ValidationError(
                    "Production profile (BOS_ENV=production) refuses security.maintenance_mode = true in bos-node.toml. Enable emergency access with `bosc auth break-glass --enable` (stamp + BOS_EMERGENCY_PASSWORD), or repair Day-0 admin via `bosc reset-admin-password`.".to_string(),
                ));
            }
            if !self.security.passkey_uv_required() {
                return Err(NodeConfigError::ValidationError(
                    "Production profile (BOS_ENV=production) requires security.passkey_user_verification = \"required\".".to_string(),
                ));
            }

            let app_url = self.database.get_app_url();
            if let Some(user) = extract_db_username(app_url) {
                if user == "postgres" || user == "root" {
                    return Err(NodeConfigError::ValidationError(
                        format!("Production profile (BOS_ENV=production) refuses connecting application database pool as superuser '{}'. Configure a non-superuser application role (e.g. 'bos_app' with NOSUPERUSER + NOBYPASSRLS) in [database.app_url].", user),
                    ));
                }
            }

            if self.security.auto_fallback_on_auth_failure {
                return Err(NodeConfigError::ValidationError(
                    "Production profile (BOS_ENV=production) refuses auto_fallback_on_auth_failure = true. Emergency fallback must be explicitly disabled in production.".to_string(),
                ));
            }
        }

        Ok(())
    }

    /// Loopback binds are always allowed. A non-loopback bind needs either production with a
    /// `public_origin` that is https (or a loopback http origin for local container runs), or,
    /// outside production only, `allow_public_bind = true`.
    pub fn validate_bind_policy(&self, is_prod: bool) -> Result<(), NodeConfigError> {
        if is_loopback_host(&self.network.host) {
            return Ok(());
        }
        let host = self.network.host.trim();
        if is_prod {
            let origin = self
                .network
                .public_origin
                .as_deref()
                .and_then(normalize_origin)
                .ok_or_else(|| {
                    NodeConfigError::ValidationError(format!(
                        "Refusing to bind non-loopback address '{host}' in production without network.public_origin (the https URL users reach through your TLS proxy)."
                    ))
                })?;
            let loopback_origin = reqwest::Url::parse(&origin)
                .ok()
                .and_then(|u| u.host_str().map(is_loopback_host))
                .unwrap_or(false);
            if !origin.starts_with("https://") && !loopback_origin {
                return Err(NodeConfigError::ValidationError(format!(
                    "Refusing to bind non-loopback address '{host}' in production: network.public_origin '{origin}' must use https (terminate TLS in front of BOS)."
                )));
            }
            return Ok(());
        }
        if self.network.allow_public_bind {
            return Ok(());
        }
        Err(NodeConfigError::ValidationError(format!(
            "Refusing to bind non-loopback address '{host}' outside production. Use host = \"127.0.0.1\", run with BOS_ENV=production and network.public_origin, or set network.allow_public_bind = true for a trusted LAN development node."
        )))
    }

    /// Parsed `network.trusted_proxies`; invalid entries are rejected earlier by `validate`.
    pub fn trusted_proxy_cidrs(&self) -> Vec<IpCidr> {
        self.network
            .trusted_proxies
            .iter()
            .filter_map(|entry| IpCidr::parse(entry))
            .collect()
    }

    /// Origins accepted for cookie-authenticated state-changing requests: `public_origin` plus
    /// every explicit (non-wildcard) CORS origin, normalized.
    pub fn allowed_request_origins(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let candidates = self
            .network
            .public_origin
            .iter()
            .chain(self.network.cors_origins.iter());
        for raw in candidates {
            if let Some(origin) = normalize_origin(raw) {
                if !out.contains(&origin) {
                    out.push(origin);
                }
            }
        }
        out
    }

    pub fn default_template() -> &'static str {
        r#"# =============================================================================
# BOS Server Node Profile (BOS Server Node Application Server / NST Equivalent)
# =============================================================================

[node]
id = "node-main-01"
name = "BOS Enterprise Primary Node"
# Operational Roles:
# - "all_in_one": Serves Svelte 5 UI, REST/GraphQL API, and runs background BNW worker
# - "interactive": Serves Svelte 5 UI and API (no background batch worker)
# - "nas_worker": Headless background batch daemon (processes job queue & outbox, no UI)
# - "api_gateway": Headless API-only node optimized for external integrations
role = "all_in_one"

[network]
# Loopback by default. A non-loopback host (e.g. "0.0.0.0") is refused unless BOS_ENV=production
# and public_origin is set (https), or allow_public_bind = true on a non-production LAN node.
host = "127.0.0.1"
port = 3000
cors_origins = []                         # explicit origins only; "*" is refused in production
# public_origin = "https://erp.example.com"   # OIDC redirect URIs + cookie Origin allow-list
# trusted_proxies = ["10.0.0.0/8"]            # proxies whose X-Forwarded-For / -Proto are honoured
# allow_public_bind = false

[ui]
# When true, the node serves compiled Svelte 5 UI assets on the same port
enabled = true
static_dir = "./ui/dist"
index_file = "index.html"

[database]
# Securely isolated on this node - clients never receive or see this connection string.
# There is no built-in default: keep the password out of this file and supply it through
# POSTGRES_PASSWORD, or set the whole URL with BOS_DATABASE_URL.
url = "postgres://bos_app@127.0.0.1:5432/bos_dev"
min_pool_size = 5
max_pool_size = 30
storage_strategy = "shared_rls" # "shared_rls" | "schema_per_tenant" | "db_per_tenant"
connection_timeout_seconds = 10

[defaults]
# Auto-resolve tenant & company for clients logging in with just User ID & Password
default_tenant = "DEFAULT"
default_company = "MAIN"

[nas_worker]
# Equivalent to BOS Server Node Application Server (BNW) background batch processor
enabled = true
poll_interval_ms = 1000
batch_size = 50
process_outbox = true
process_job_queue = true

[security]
# Emergency maintenance mode: break-glass login with BOS_EMERGENCY_PASSWORD to fix broken .bos scripts.
# Refused in production; rate limited like normal login.
maintenance_mode = false
passkey_user_verification = "required"    # "required" | "preferred" (production requires "required")
emergency_username = "emergency.admin"
emergency_name = "Emergency Maintenance Administrator"
emergency_roles = ["SUPER", "Admin", "Global Admin"]
auto_fallback_on_auth_failure = false
require_signed_packages = false
# package_public_key = ""   # hex ed25519 key; required only when require_signed_packages is true

[pages]
# Pages are compiled to Svelte 5 modules at node start (only when their content changed) and served from disk
enabled = true
artifact_dir = "./data/page-artifacts"
# runtime_dir = "./ui/dist/bos-runtime"   # svelte-compiler.js + version.json (defaults to <ui.static_dir>/bos-runtime)
compiler_workers = 0                      # 0 = min(CPU cores, 4)
seed_dirs = ["./dist/packages"]           # pre-built artifacts from `bosc package build`

[email]
# Fallback node-level outbound email transport (overridden by active EmailAccount records in bos.core)
enabled = true
connector = "smtp"                        # "smtp" | "resend" | "sendgrid" | "brevo" | "postmark" | "dev_mailbox" (dev builds with the dev-mailbox feature only)
from_name = "BOS Enterprise"
from_email = "noreply@bos.local"
smtp_port = 587
smtp_tls_mode = "starttls"                # "starttls" | "implicit_tls" | "none"
timeout_seconds = 15
allow_private_relay = false
"#
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_default_template() {
        let template = NodeConfig::default_template();
        let cfg: NodeConfig =
            toml::from_str(template).expect("Default template must parse cleanly");
        assert_eq!(cfg.node.id, "node-main-01");
        assert_eq!(cfg.node.role, NodeRole::AllInOne);
        assert_eq!(cfg.network.port, 3000);
        assert!(cfg.ui.enabled);
        assert_eq!(cfg.ui.static_dir, "./ui/dist");
        assert!(cfg.nas_worker.enabled);
        assert_eq!(cfg.defaults.default_tenant, "DEFAULT");
        assert_eq!(cfg.defaults.default_company, "MAIN");
        assert!(!cfg.security.maintenance_mode);
        assert_eq!(cfg.security.emergency_username, "emergency.admin");
        assert!(!cfg.security.auto_fallback_on_auth_failure);
        assert!(!cfg.security.require_signed_packages);
        assert!(cfg.security.package_public_key.is_empty());
        assert!(cfg.pages.enabled);
        assert_eq!(cfg.pages.artifact_dir, "./data/page-artifacts");
        assert_eq!(cfg.pages.compiler_workers, 0);
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn test_node_roles() {
        let roles = [
            ("all_in_one", NodeRole::AllInOne),
            ("interactive", NodeRole::Interactive),
            ("nas_worker", NodeRole::NasWorker),
            ("api_gateway", NodeRole::ApiGateway),
        ];

        for (str_val, expected) in roles {
            let toml_str = format!(
                "[node]\nrole = \"{}\"\n[database]\nurl = \"postgres://test\"\n",
                str_val
            );
            let cfg: NodeConfig = toml::from_str(&toml_str).unwrap();
            assert_eq!(cfg.node.role, expected);
        }
    }

    #[test]
    fn test_validation_empty_id() {
        let mut cfg = NodeConfig::default();
        cfg.node.id = "   ".to_string();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn test_validation_empty_db_url() {
        let mut cfg = NodeConfig::default();
        cfg.database.url = "".to_string();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn test_validation_invalid_pool_sizes() {
        let mut cfg = NodeConfig::default();
        cfg.database.min_pool_size = 50;
        cfg.database.max_pool_size = 10;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn test_validation_port_zero() {
        let mut cfg = NodeConfig::default();
        cfg.network.port = 0;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn test_expand_env_vars() {
        let raw = "port = 8080\nhost = \"${TEST_BOS_HOST_UNSET:-127.0.0.1}\"";
        let expanded = expand_env_vars(raw);
        assert!(expanded.contains("port = 8080"));
        assert!(expanded.contains("host = \"127.0.0.1\""));
    }

    #[test]
    fn test_inject_password_if_missing() {
        let u1 = "postgres://bos_app@postgres:5432/bos_prod";
        assert_eq!(
            inject_password_if_missing(u1, "secret123"),
            "postgres://bos_app:secret123@postgres:5432/bos_prod"
        );
        let u2 = "postgres://bos_app:existing_pass@postgres:5432/bos_prod";
        assert_eq!(
            inject_password_if_missing(u2, "secret123"),
            "postgres://bos_app:existing_pass@postgres:5432/bos_prod"
        );
    }

    #[test]
    fn test_extract_db_username() {
        assert_eq!(
            extract_db_username("postgres://postgres:pass@localhost:5432/bos_dev"),
            Some("postgres".to_string())
        );
        assert_eq!(
            extract_db_username("postgres://bos_app@localhost:5432/bos_dev"),
            Some("bos_app".to_string())
        );
        assert_eq!(extract_db_username("postgres://localhost:5432/bos_dev"), None);
    }

    #[test]
    fn test_production_profile_validation() {
        // 1. Rejects wildcard CORS
        let mut cfg = NodeConfig::default();
        cfg.database.url = "postgres://bos_owner@localhost:5432/bos_prod".to_string();
        cfg.email.connector = "smtp".to_string();
        cfg.network.cors_origins = vec!["*".to_string()];
        cfg.database.app_url = Some("postgres://bos_app:pass@localhost:5432/bos_prod".to_string());
        cfg.security.auto_fallback_on_auth_failure = false;
        assert!(cfg.validate_internal(true).is_err());

        // 2. Rejects superuser app role
        cfg.network.cors_origins = vec!["https://erp.mycompany.in".to_string()];
        cfg.database.app_url = Some("postgres://postgres:pass@localhost:5432/bos_prod".to_string());
        assert!(cfg.validate_internal(true).is_err());

        // 3. Rejects auto fallback in production
        cfg.database.app_url = Some("postgres://bos_app:pass@localhost:5432/bos_prod".to_string());
        cfg.security.auto_fallback_on_auth_failure = true;
        assert!(cfg.validate_internal(true).is_err());

        // 4. Passes with clean configuration in production
        cfg.security.auto_fallback_on_auth_failure = false;
        assert!(cfg.validate_internal(true).is_ok());

        // 5. In development (is_prod = false), superuser and wildcard CORS are permitted
        cfg.network.cors_origins = vec!["*".to_string()];
        cfg.database.app_url = Some("postgres://postgres:pass@localhost:5432/bos_dev".to_string());
        assert!(cfg.validate_internal(false).is_ok());
    }

    fn prod_ready() -> NodeConfig {
        let mut cfg = NodeConfig::default();
        cfg.database.url = "postgres://bos_owner@db:5432/bos_prod".to_string();
        cfg.database.app_url = Some("postgres://bos_app@db:5432/bos_prod".to_string());
        cfg.network.cors_origins = vec!["https://erp.example.com".to_string()];
        cfg.email.connector = "smtp".to_string();
        cfg
    }

    #[test]
    fn safe_defaults_loopback_no_cors_no_db_url() {
        let cfg = NodeConfig::default();
        assert_eq!(cfg.network.host, "127.0.0.1");
        assert!(cfg.network.cors_origins.is_empty());
        assert!(cfg.database.url.is_empty());
        assert!(cfg.network.trusted_proxies.is_empty());
        assert!(cfg.security.passkey_uv_required());
        let err = cfg.validate_internal(false).expect_err("missing DB URL must fail");
        assert!(err.to_string().contains("BOS_DATABASE_URL"), "{err}");
        let parsed: NodeConfig = toml::from_str("[node]\nid = \"n1\"\n").expect("url is optional in TOML");
        assert!(parsed.database.url.is_empty());
    }

    #[test]
    fn non_loopback_bind_requires_production_and_https_origin() {
        let mut cfg = prod_ready();
        cfg.network.host = "0.0.0.0".to_string();
        assert!(cfg.validate_internal(false).is_err(), "dev must refuse 0.0.0.0 by default");
        cfg.network.allow_public_bind = true;
        assert!(cfg.validate_internal(false).is_ok(), "explicit dev opt-in allows LAN bind");

        assert!(cfg.validate_internal(true).is_err(), "production needs public_origin even with the flag");
        cfg.network.public_origin = Some("http://erp.example.com".to_string());
        assert!(cfg.validate_internal(true).is_err(), "production public_origin must be https");
        cfg.network.public_origin = Some("http://localhost:3000".to_string());
        assert!(cfg.validate_internal(true).is_ok(), "loopback origin allowed for local containers");
        cfg.network.public_origin = Some("https://erp.example.com".to_string());
        assert!(cfg.validate_internal(true).is_ok());

        cfg.network.host = "::1".to_string();
        cfg.network.public_origin = None;
        cfg.network.allow_public_bind = false;
        assert!(cfg.validate_internal(false).is_ok(), "IPv6 loopback is always allowed");
    }

    #[test]
    fn production_rejects_dev_mailbox_maintenance_and_preferred_uv() {
        let mut cfg = prod_ready();
        assert!(cfg.validate_internal(true).is_ok());
        cfg.email.connector = "dev_mailbox".to_string();
        assert!(cfg.validate_internal(true).is_err());
        cfg.email.connector = "smtp".to_string();
        cfg.security.maintenance_mode = true;
        assert!(cfg.validate_internal(true).is_err());
        cfg.security.maintenance_mode = false;
        cfg.security.passkey_user_verification = "preferred".to_string();
        assert!(cfg.validate_internal(true).is_err());
        assert!(cfg.validate_internal(false).is_ok());
    }

    #[test]
    fn trusted_proxies_and_origins_are_validated() {
        let mut cfg = prod_ready();
        cfg.network.trusted_proxies = vec!["10.0.0.0/8".into(), "192.168.1.5".into(), "fd00::/8".into()];
        assert!(cfg.validate_internal(false).is_ok());
        let cidrs = cfg.trusted_proxy_cidrs();
        assert!(cidrs[0].contains(&"10.20.30.40".parse().unwrap()));
        assert!(!cidrs[0].contains(&"11.0.0.1".parse().unwrap()));
        assert!(cidrs[1].contains(&"::ffff:192.168.1.5".parse().unwrap()));
        assert!(cidrs[2].contains(&"fd12::1".parse().unwrap()));
        cfg.network.trusted_proxies = vec!["not-an-ip".into()];
        assert!(cfg.validate_internal(false).is_err());
        cfg.network.trusted_proxies.clear();
        cfg.network.public_origin = Some("ftp://x".into());
        assert!(cfg.validate_internal(false).is_err());
        cfg.network.public_origin = Some("https://ERP.example.com/".into());
        cfg.network.cors_origins = vec!["*".into(), "http://localhost:5173".into()];
        assert_eq!(
            cfg.allowed_request_origins(),
            vec!["https://erp.example.com".to_string(), "http://localhost:5173".to_string()]
        );
    }

    #[test]
    fn test_listen_url_and_webauthn_config_parsing() {
        let toml_str = r#"
[database]
url = "postgres://bos_app:pass@pgbouncer:6432/bos_prod"
owner_url = "postgres://postgres:pass@postgres:5432/bos_prod"
listen_url = "postgres://postgres:pass@postgres-direct:5432/bos_prod"

[security]
webauthn_rp_id = "erp.mycompany.in"
webauthn_allowed_origins = ["https://erp.mycompany.in", "https://admin.mycompany.in"]
"#;
        let cfg: NodeConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(
            cfg.database.get_listen_url(),
            "postgres://postgres:pass@postgres-direct:5432/bos_prod"
        );
        assert_eq!(
            cfg.security.webauthn_rp_id.as_deref(),
            Some("erp.mycompany.in")
        );
        assert_eq!(
            cfg.security.webauthn_allowed_origins,
            vec![
                "https://erp.mycompany.in".to_string(),
                "https://admin.mycompany.in".to_string()
            ]
        );
    }
}

