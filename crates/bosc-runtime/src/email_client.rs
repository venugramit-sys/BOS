//! Native BOS Outbound Email Client & Transactional Outbox Delivery Engine.
//!
//! Architecture:
//! - Enqueue phase (`enqueue_in_session` / `enqueue_templated_in_session`) validates addresses and
//!   headers synchronously and persists rows into `"email_outbox"` inside the caller's `DbSession`
//!   transaction, emitting `pg_notify('bos_event_outbox_channel', message_id)` so delivery commits
//!   if and only if the business transaction commits.
//! - Delivery phase (`process_outbox_batch`) claims due rows in a short `<2ms` transaction
//!   (`FOR UPDATE SKIP LOCKED`), releases all DB connections before performing any SMTP or HTTPS
//!   network I/O, and records `'Sent'` or exponential-backoff retry status in a separate short DB
//!   update.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use base64::Engine as _;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart, header::ContentType};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use serde::{Deserialize, Serialize};
use serde_json::{Map as JsonMap, Value as JsonValue};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::db_session::DbSession;
use crate::node_config::EmailSection;
use crate::{RuntimeError, SessionContext};

const MAX_DEFAULT_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
const MAX_RETRY_BACKOFF_SECS: i64 = 3600;

static EMAIL_HTTP_CLIENT: std::sync::LazyLock<Result<reqwest::Client, String>> =
    std::sync::LazyLock::new(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| format!("Failed to initialize outbound email HTTP client: {e}"))
    });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmailConnector {
    Smtp,
    Resend,
    SendGrid,
    Brevo,
    Postmark,
    DevMailbox,
}

impl EmailConnector {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "smtp" => Ok(Self::Smtp),
            "resend" => Ok(Self::Resend),
            "sendgrid" => Ok(Self::SendGrid),
            "brevo" | "sendinblue" => Ok(Self::Brevo),
            "postmark" => Ok(Self::Postmark),
            "devmailbox" | "dev" => Ok(Self::DevMailbox),
            other => Err(format!(
                "Unknown email connector '{other}'. Allowed: smtp, resend, sendgrid, brevo, postmark, dev_mailbox."
            )),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Smtp => "SMTP",
            Self::Resend => "Resend",
            Self::SendGrid => "SendGrid",
            Self::Brevo => "Brevo",
            Self::Postmark => "Postmark",
            Self::DevMailbox => "DevMailbox",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmailTlsMode {
    StartTls,
    ImplicitTls,
    None,
}

impl EmailTlsMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "implicittls" | "smtps" | "tls" | "ssl" => Self::ImplicitTls,
            "none" | "plain" | "insecure" => Self::None,
            _ => Self::StartTls,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailAttachment {
    pub filename: String,
    #[serde(default = "default_attachment_content_type")]
    pub content_type: String,
    pub content_base64: String,
}

fn default_attachment_content_type() -> String {
    "application/octet-stream".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboundEmailRequest {
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub bcc: Vec<String>,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub from_name: Option<String>,
    pub subject: String,
    #[serde(default)]
    pub text_body: Option<String>,
    #[serde(default)]
    pub html_body: Option<String>,
    #[serde(default = "default_scenario")]
    pub scenario: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub template_code: Option<String>,
    #[serde(default = "default_priority")]
    pub priority: String,
    #[serde(default)]
    pub attachments: Vec<EmailAttachment>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub correlation_id: Option<String>,
    #[serde(default)]
    pub queued_by: Option<String>,
}

fn default_scenario() -> String {
    "Default".to_string()
}

fn default_priority() -> String {
    "Normal".to_string()
}

#[derive(Debug, Clone)]
pub struct ResolvedEmailAccount {
    pub account_id: String,
    pub connector: EmailConnector,
    pub sender_name: String,
    pub sender_email: String,
    pub reply_to_email: Option<String>,
    pub smtp_host: Option<String>,
    pub smtp_port: u16,
    pub tls_mode: EmailTlsMode,
    pub smtp_username: Option<String>,
    pub smtp_password: Option<String>,
    pub api_endpoint: Option<String>,
    pub api_key: Option<String>,
    pub timeout_seconds: u64,
    pub allow_invalid_certs: bool,
    pub allow_private_relay: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailDeliveryReceipt {
    pub provider_message_id: String,
    pub transport: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProcessEmailOutboxSummary {
    pub processed: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub remaining: usize,
}

#[derive(Debug, Clone)]
pub struct BuiltinEmailTemplate {
    pub code: &'static str,
    pub name: &'static str,
    pub scenario: &'static str,
    pub subject_template: &'static str,
    pub html_body: &'static str,
    pub text_body: &'static str,
    pub available_placeholders: &'static str,
}

pub fn builtin_email_templates() -> &'static [BuiltinEmailTemplate] {
    &[
        BuiltinEmailTemplate {
            code: "AUTH_PASSWORD_RESET",
            name: "Authentication Password Reset",
            scenario: "PasswordReset",
            subject_template: "Reset your {{appTitle}} password",
            html_body: r#"<div style="font-family:Inter,Segoe UI,Arial,sans-serif;max-width:600px;margin:0 auto;padding:24px;color:#0f172a;background:#ffffff;border:1px solid #e2e8f0;border-radius:12px;"><h2 style="margin:0 0 12px;font-size:20px;color:#0f172a;">Reset your password</h2><p style="margin:0 0 16px;line-height:1.6;">Hello {{fullName}},</p><p style="margin:0 0 20px;line-height:1.6;">We received a request to reset the password for your <strong>{{appTitle}}</strong> account (<code>{{username}}</code>). Click the button below to choose a new password:</p><p style="margin:0 0 24px;"><a href="{{claimUrl}}" style="display:inline-block;padding:12px 22px;background:#4f46e5;color:#ffffff;text-decoration:none;border-radius:8px;font-weight:600;">Reset Password</a></p><p style="margin:0 0 12px;font-size:13px;color:#475569;word-break:break-all;">Or copy and paste this link: {{claimUrl}}</p><p style="margin:0 0 12px;font-size:13px;color:#475569;">This single-use link expires in {{expiresMinutes}} minutes (from IP {{ipAddress}}).</p><hr style="border:none;border-top:1px solid #e2e8f0;margin:20px 0;"/><p style="margin:0;font-size:12px;color:#64748b;">If you did not request a password reset, you can safely ignore this message or contact {{supportEmail}}.</p></div>"#,
            text_body: "Reset your {{appTitle}} password\n\nHello {{fullName}},\n\nWe received a request to reset the password for your account ({{username}}).\nOpen this single-use link to set a new password (expires in {{expiresMinutes}} minutes):\n{{claimUrl}}\n\nRequest origin IP: {{ipAddress}}\nIf you did not request this, ignore this email or contact {{supportEmail}}.",
            available_placeholders: "fullName,username,claimUrl,claimPath,expiresMinutes,expiresAt,appTitle,supportEmail,ipAddress",
        },
        BuiltinEmailTemplate {
            code: "AUTH_USER_INVITE",
            name: "User Account Invitation & Activation",
            scenario: "UserInvite",
            subject_template: "Activate your {{appTitle}} account",
            html_body: r#"<div style="font-family:Inter,Segoe UI,Arial,sans-serif;max-width:600px;margin:0 auto;padding:24px;color:#0f172a;background:#ffffff;border:1px solid #e2e8f0;border-radius:12px;"><h2 style="margin:0 0 12px;font-size:20px;color:#0f172a;">Welcome to {{appTitle}}</h2><p style="margin:0 0 16px;line-height:1.6;">Hello {{fullName}},</p><p style="margin:0 0 20px;line-height:1.6;">Your account (<code>{{username}}</code>) has been created. Activate your account and set your password using the single-use link below:</p><p style="margin:0 0 24px;"><a href="{{claimUrl}}" style="display:inline-block;padding:12px 22px;background:#4f46e5;color:#ffffff;text-decoration:none;border-radius:8px;font-weight:600;">Activate Account</a></p><p style="margin:0 0 12px;font-size:13px;color:#475569;word-break:break-all;">Direct link: {{claimUrl}}</p><p style="margin:0;font-size:12px;color:#64748b;">This link expires in {{expiresHours}} hours. Support: {{supportEmail}}</p></div>"#,
            text_body: "Welcome to {{appTitle}}\n\nHello {{fullName}},\n\nActivate your account ({{username}}) and set your password:\n{{claimUrl}}\n\nThis link expires in {{expiresHours}} hours.\nSupport: {{supportEmail}}",
            available_placeholders: "fullName,username,claimUrl,claimPath,expiresHours,expiresMinutes,appTitle,supportEmail",
        },
        BuiltinEmailTemplate {
            code: "AUTH_MFA_OTP",
            name: "Multi-Factor Verification Code",
            scenario: "MfaOtp",
            subject_template: "{{code}} is your {{appTitle}} verification code",
            html_body: r#"<div style="font-family:Inter,Segoe UI,Arial,sans-serif;max-width:600px;margin:0 auto;padding:24px;color:#0f172a;background:#ffffff;border:1px solid #e2e8f0;border-radius:12px;"><h2 style="margin:0 0 12px;font-size:20px;color:#0f172a;">Verification Code</h2><p style="margin:0 0 16px;line-height:1.6;">Hello {{fullName}},</p><p style="margin:0 0 16px;line-height:1.6;">Use this one-time verification code to complete your sign-in to <strong>{{appTitle}}</strong>:</p><div style="margin:0 0 20px;padding:16px;background:#f8fafc;border:1px solid #cbd5e1;border-radius:8px;text-align:center;font-size:28px;font-weight:700;letter-spacing:6px;font-family:monospace;color:#0f172a;">{{code}}</div><p style="margin:0;font-size:13px;color:#475569;">This code expires in {{expiresMinutes}} minutes. Never share it with anyone. Support: {{supportEmail}}</p></div>"#,
            text_body: "{{appTitle}} Verification Code\n\nHello {{fullName}},\n\nYour one-time verification code is: {{code}}\nThis code expires in {{expiresMinutes}} minutes. Never share this code.\nSupport: {{supportEmail}}",
            available_placeholders: "fullName,username,code,expiresMinutes,appTitle,supportEmail",
        },
        BuiltinEmailTemplate {
            code: "AUTH_MAGIC_LINK",
            name: "Passwordless Sign-In Code",
            scenario: "MagicLink",
            subject_template: "Your {{appTitle}} sign-in code: {{code}}",
            html_body: r#"<div style="font-family:Inter,Segoe UI,Arial,sans-serif;max-width:600px;margin:0 auto;padding:24px;color:#0f172a;background:#ffffff;border:1px solid #e2e8f0;border-radius:12px;"><h2 style="margin:0 0 12px;font-size:20px;color:#0f172a;">Passwordless Sign-In</h2><p style="margin:0 0 16px;line-height:1.6;">Enter this one-time sign-in code for <strong>{{email}}</strong>:</p><div style="margin:0 0 20px;padding:16px;background:#f8fafc;border:1px solid #cbd5e1;border-radius:8px;text-align:center;font-size:28px;font-weight:700;letter-spacing:6px;font-family:monospace;color:#0f172a;">{{code}}</div><p style="margin:0;font-size:13px;color:#475569;">Valid for {{expiresMinutes}} minutes. Support: {{supportEmail}}</p></div>"#,
            text_body: "{{appTitle}} Sign-In Code\n\nUse this one-time code to sign in as {{email}}: {{code}}\nValid for {{expiresMinutes}} minutes.\nSupport: {{supportEmail}}",
            available_placeholders: "email,code,expiresMinutes,appTitle,supportEmail",
        },
        BuiltinEmailTemplate {
            code: "AUTH_PASSWORD_CHANGED",
            name: "Security Alert: Password Changed",
            scenario: "SecurityAlert",
            subject_template: "Security notice: Your {{appTitle}} password was changed",
            html_body: r#"<div style="font-family:Inter,Segoe UI,Arial,sans-serif;max-width:600px;margin:0 auto;padding:24px;color:#0f172a;background:#ffffff;border:1px solid #e2e8f0;border-radius:12px;"><h2 style="margin:0 0 12px;font-size:20px;color:#0f172a;">Password Updated</h2><p style="margin:0 0 16px;line-height:1.6;">Hello {{fullName}},</p><p style="margin:0 0 16px;line-height:1.6;">The password for your <strong>{{appTitle}}</strong> account (<code>{{username}}</code>) was recently changed from IP address <code>{{ipAddress}}</code>.</p><p style="margin:0;font-size:13px;color:#475569;">If you did not perform this change, contact your administrator immediately at {{supportEmail}}.</p></div>"#,
            text_body: "Security notice: Your {{appTitle}} password was changed\n\nHello {{fullName}},\n\nThe password for account {{username}} was changed (IP: {{ipAddress}}).\nIf you did not perform this change, contact {{supportEmail}} immediately.",
            available_placeholders: "fullName,username,appTitle,supportEmail,ipAddress",
        },
    ]
}

pub fn builtin_email_template(code: &str) -> Option<&'static BuiltinEmailTemplate> {
    let clean = code.trim();
    builtin_email_templates()
        .iter()
        .find(|t| t.code.eq_ignore_ascii_case(clean))
}

/// Reject CRLF and NUL characters to prevent SMTP header injection (CWE-93).
pub fn sanitize_header_value(val: &str) -> Result<String, RuntimeError> {
    if val.contains('\r') || val.contains('\n') || val.contains('\0') {
        return Err(RuntimeError::Execution(
            "Email header or subject cannot contain CR, LF, or NUL bytes.".to_string(),
        ));
    }
    Ok(val.trim().to_string())
}

/// Validate a single RFC 5322 email address or `Display Name <user@domain>` mailbox.
pub fn validate_email_address(raw: &str) -> Result<Mailbox, RuntimeError> {
    let clean = sanitize_header_value(raw)?;
    if clean.is_empty() {
        return Err(RuntimeError::Execution(
            "Email address must not be empty.".to_string(),
        ));
    }
    let mailbox = clean.parse::<Mailbox>().map_err(|e| {
        RuntimeError::Execution(format!("Invalid email address '{clean}': {e}"))
    })?;
    let email_str = mailbox.email.to_string();
    let Some((_, domain)) = email_str.split_once('@') else {
        return Err(RuntimeError::Execution(format!(
            "Invalid email address '{clean}': missing domain."
        )));
    };
    if !domain.contains('.') {
        return Err(RuntimeError::Execution(format!(
            "Invalid email address '{clean}': domain must contain a dot."
        )));
    }
    Ok(mailbox)
}

/// Parse a comma- or semicolon-separated list or JSON array of email addresses.
pub fn parse_address_list(raw: &JsonValue) -> Result<Vec<String>, RuntimeError> {
    let mut out = Vec::new();
    match raw {
        JsonValue::Null => {}
        JsonValue::String(s) => {
            for part in s.split([',', ';']) {
                let p = part.trim();
                if !p.is_empty() {
                    let mb = validate_email_address(p)?;
                    out.push(mb.to_string());
                }
            }
        }
        JsonValue::Array(arr) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    for part in s.split([',', ';']) {
                        let p = part.trim();
                        if !p.is_empty() {
                            let mb = validate_email_address(p)?;
                            out.push(mb.to_string());
                        }
                    }
                }
            }
        }
        _ => {
            return Err(RuntimeError::Execution(
                "Email recipient list must be a string or array of strings.".to_string(),
            ));
        }
    }
    Ok(out)
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn json_value_to_string(v: &JsonValue) -> String {
    match v {
        JsonValue::Null => String::new(),
        JsonValue::String(s) => s.clone(),
        JsonValue::Bool(b) => b.to_string(),
        JsonValue::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// Render `{{placeholder}}` variables in a template string.
/// When `escape_html_values` is true, variable values are HTML-escaped to prevent HTML injection.
pub fn render_template_str(
    tpl: &str,
    vars: &JsonMap<String, JsonValue>,
    escape_html_values: bool,
) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut rest = tpl;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("}}") {
            let key = after_open[..end].trim();
            let raw_val = vars
                .get(key)
                .or_else(|| {
                    vars.iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(key))
                        .map(|(_, v)| v)
                })
                .map(json_value_to_string)
                .unwrap_or_default();
            if escape_html_values {
                out.push_str(&escape_html(&raw_val));
            } else {
                out.push_str(&raw_val);
            }
            rest = &after_open[end + 2..];
        } else {
            out.push_str("{{");
            rest = after_open;
        }
    }
    out.push_str(rest);
    out
}

pub fn normalize_priority(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "critical" => "Critical",
        "high" => "High",
        "low" => "Low",
        _ => "Normal",
    }
}

fn priority_rank(priority: &str) -> i32 {
    match priority.trim().to_ascii_lowercase().as_str() {
        "critical" => 0,
        "high" => 1,
        "normal" => 2,
        _ => 3,
    }
}

fn normalize_scenario(raw: &str) -> String {
    let clean = raw.trim();
    if clean.is_empty() {
        "Default".to_string()
    } else {
        clean.to_string()
    }
}

fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn build_claim_url(base_url: Option<&str>, claim_path: &str) -> String {
    let path = claim_path.trim();
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    if let Some(base) = base_url.map(str::trim).filter(|s| !s.is_empty()) {
        let trimmed_base = base.trim_end_matches('/');
        if path.starts_with('/') {
            format!("{trimmed_base}{path}")
        } else {
            format!("{trimmed_base}/{path}")
        }
    } else {
        path.to_string()
    }
}

fn validate_request_and_attachments(
    req: &mut OutboundEmailRequest,
    max_attachment_bytes: usize,
) -> Result<(), RuntimeError> {
    if req.to.is_empty() {
        return Err(RuntimeError::Execution(
            "Email requires at least one recipient in 'to'.".to_string(),
        ));
    }
    let mut validated_to = Vec::with_capacity(req.to.len());
    for addr in &req.to {
        validated_to.push(validate_email_address(addr)?.to_string());
    }
    req.to = validated_to;

    let mut validated_cc = Vec::with_capacity(req.cc.len());
    for addr in &req.cc {
        validated_cc.push(validate_email_address(addr)?.to_string());
    }
    req.cc = validated_cc;

    let mut validated_bcc = Vec::with_capacity(req.bcc.len());
    for addr in &req.bcc {
        validated_bcc.push(validate_email_address(addr)?.to_string());
    }
    req.bcc = validated_bcc;

    if let Some(ref rt) = req.reply_to {
        let rt_clean = rt.trim();
        if rt_clean.is_empty() {
            req.reply_to = None;
        } else {
            req.reply_to = Some(validate_email_address(rt_clean)?.to_string());
        }
    }

    if let Some(ref fn_val) = req.from_name {
        let clean = sanitize_header_value(fn_val)?;
        req.from_name = if clean.is_empty() { None } else { Some(clean) };
    }

    req.subject = sanitize_header_value(&req.subject)?;
    if req.subject.is_empty() {
        return Err(RuntimeError::Execution(
            "Email subject must not be empty.".to_string(),
        ));
    }

    let has_text = req
        .text_body
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let has_html = req
        .html_body
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if !has_text && !has_html {
        return Err(RuntimeError::Execution(
            "Email must include a non-empty text or HTML body.".to_string(),
        ));
    }
    if !has_text {
        if let Some(ref html) = req.html_body {
            req.text_body = Some(strip_html_tags(html));
        }
    }

    let mut clean_headers = BTreeMap::new();
    for (k, v) in &req.headers {
        let ck = sanitize_header_value(k)?;
        let cv = sanitize_header_value(v)?;
        if ck.is_empty() {
            continue;
        }
        if matches!(
            ck.to_ascii_lowercase().as_str(),
            "from" | "to" | "cc" | "bcc" | "subject" | "reply-to" | "content-type" | "mime-version"
        ) {
            return Err(RuntimeError::Execution(format!(
                "Custom header '{ck}' is reserved and cannot be overridden."
            )));
        }
        clean_headers.insert(ck, cv);
    }
    req.headers = clean_headers;

    let mut total_bytes = 0usize;
    for att in &mut req.attachments {
        att.filename = sanitize_header_value(&att.filename)?;
        if att.filename.is_empty() {
            return Err(RuntimeError::Execution(
                "Email attachment filename must not be empty.".to_string(),
            ));
        }
        att.content_type = sanitize_header_value(&att.content_type)?;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(att.content_base64.trim())
            .map_err(|e| {
                RuntimeError::Execution(format!(
                    "Invalid base64 payload in attachment '{}': {e}",
                    att.filename
                ))
            })?;
        total_bytes = total_bytes.saturating_add(decoded.len());
        if total_bytes > max_attachment_bytes {
            return Err(RuntimeError::Execution(format!(
                "Total attachment size ({total_bytes} bytes) exceeds limit ({max_attachment_bytes} bytes)."
            )));
        }
    }

    req.scenario = normalize_scenario(&req.scenario);
    req.priority = normalize_priority(&req.priority).to_string();
    Ok(())
}

async fn email_outbox_table_exists(conn: &mut sqlx::PgConnection) -> bool {
    sqlx::query_scalar::<_, bool>(r#"SELECT to_regclass('public."email_outbox"') IS NOT NULL"#)
        .fetch_one(conn)
        .await
        .unwrap_or(false)
}

pub async fn email_outbox_exists_on_pool(pool: &PgPool) -> bool {
    sqlx::query_scalar::<_, bool>(r#"SELECT to_regclass('public."email_outbox"') IS NOT NULL"#)
        .fetch_one(pool)
        .await
        .unwrap_or(false)
}

struct SetupDefaults {
    is_enabled: bool,
    default_account_id: Option<String>,
    public_base_url: Option<String>,
    default_from_name: Option<String>,
    default_reply_to: Option<String>,
    max_retries: i32,
    retry_base_delay_seconds: i32,
    max_attachment_bytes: usize,
    subject_prefix: Option<String>,
    footer_disclaimer: Option<String>,
    rate_limit_per_minute: i32,
}

impl Default for SetupDefaults {
    fn default() -> Self {
        Self {
            is_enabled: true,
            default_account_id: None,
            public_base_url: None,
            default_from_name: None,
            default_reply_to: None,
            max_retries: 5,
            retry_base_delay_seconds: 15,
            max_attachment_bytes: MAX_DEFAULT_ATTACHMENT_BYTES,
            subject_prefix: None,
            footer_disclaimer: None,
            rate_limit_per_minute: 120,
        }
    }
}

impl SetupDefaults {
    /// Honest unavailable state when email_setup table/row is missing — never invent enabled.
    fn disabled() -> Self {
        Self {
            is_enabled: false,
            ..Self::default()
        }
    }
}

async fn load_setup_in_conn(
    conn: &mut sqlx::PgConnection,
    tenant_id: Uuid,
) -> Result<SetupDefaults, RuntimeError> {
    let has_setup: bool =
        sqlx::query_scalar(r#"SELECT to_regclass('public."email_setup"') IS NOT NULL"#)
            .fetch_one(&mut *conn)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Failed to check email_setup table: {e}"))
            })?;
    if !has_setup {
        return Ok(SetupDefaults::disabled());
    }

    let row_opt = sqlx::query(
        r#"
        SELECT "is_enabled", "default_account_id", "public_base_url", "default_from_name",
               "default_reply_to", "max_retries", "retry_base_delay_seconds",
               "max_attachment_bytes", "subject_prefix", "footer_disclaimer",
               "rate_limit_per_minute"
        FROM "email_setup"
        WHERE "primary_key_code" = 'PRIMARY' AND ("_tenant_id" = $1 OR $1 = '00000000-0000-0000-0000-000000000000'::uuid)
        ORDER BY "_created_at" ASC
        LIMIT 1
        "#,
    )
    .bind(tenant_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|e| {
        RuntimeError::Execution(format!("Failed to load email_setup PRIMARY: {e}"))
    })?;

    let Some(row) = row_opt else {
        return Ok(SetupDefaults::disabled());
    };

    Ok(SetupDefaults {
        is_enabled: row.try_get::<Option<bool>, _>("is_enabled").ok().flatten().unwrap_or(true),
        default_account_id: row
            .try_get::<Option<String>, _>("default_account_id")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        public_base_url: row
            .try_get::<Option<String>, _>("public_base_url")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        default_from_name: row
            .try_get::<Option<String>, _>("default_from_name")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        default_reply_to: row
            .try_get::<Option<String>, _>("default_reply_to")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        max_retries: row
            .try_get::<Option<i32>, _>("max_retries")
            .ok()
            .flatten()
            .unwrap_or(5)
            .clamp(1, 20),
        retry_base_delay_seconds: row
            .try_get::<Option<i32>, _>("retry_base_delay_seconds")
            .ok()
            .flatten()
            .unwrap_or(15)
            .clamp(1, 600),
        max_attachment_bytes: row
            .try_get::<Option<i32>, _>("max_attachment_bytes")
            .ok()
            .flatten()
            .map(|n| (n.max(1024)) as usize)
            .unwrap_or(MAX_DEFAULT_ATTACHMENT_BYTES),
        subject_prefix: row
            .try_get::<Option<String>, _>("subject_prefix")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        footer_disclaimer: row
            .try_get::<Option<String>, _>("footer_disclaimer")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        rate_limit_per_minute: row
            .try_get::<Option<i32>, _>("rate_limit_per_minute")
            .ok()
            .flatten()
            .unwrap_or(120)
            .clamp(1, 10_000),
    })
}

async fn resolve_template_in_conn(
    conn: &mut sqlx::PgConnection,
    tenant_id: Uuid,
    template_code: &str,
) -> Option<(String, String, Option<String>)> {
    let has_tpl: bool =
        sqlx::query_scalar(r#"SELECT to_regclass('public."email_template"') IS NOT NULL"#)
            .fetch_one(&mut *conn)
            .await
            .unwrap_or(false);

    if has_tpl {
        let row_opt = sqlx::query(
            r#"
            SELECT "subject_template", "html_body", "text_body"
            FROM "email_template"
            WHERE LOWER("code") = LOWER($1)
              AND "is_active" = true
              AND ("_tenant_id" = $2 OR $2 = '00000000-0000-0000-0000-000000000000'::uuid)
            ORDER BY CASE WHEN "_tenant_id" = $2 THEN 0 ELSE 1 END
            LIMIT 1
            "#,
        )
        .bind(template_code.trim())
        .bind(tenant_id)
        .fetch_optional(&mut *conn)
        .await
        .ok()
        .flatten();

        if let Some(row) = row_opt {
            let subj: String = row.try_get("subject_template").unwrap_or_default();
            let html: String = row.try_get("html_body").unwrap_or_default();
            let text: Option<String> = row.try_get::<Option<String>, _>("text_body").ok().flatten();
            if !subj.trim().is_empty() && (!html.trim().is_empty() || text.as_deref().is_some_and(|t| !t.trim().is_empty())) {
                return Some((subj, html, text));
            }
        }
    }

    builtin_email_template(template_code).map(|t| {
        (
            t.subject_template.to_string(),
            t.html_body.to_string(),
            Some(t.text_body.to_string()),
        )
    })
}

async fn resolve_scenario_assignment(
    pool: &PgPool,
    tenant_id: Uuid,
    scenario: &str,
) -> Result<(Option<String>, Option<String>), RuntimeError> {
    let has_table: bool = sqlx::query_scalar(
        r#"SELECT to_regclass('public."email_scenario_assignment"') IS NOT NULL"#,
    )
    .fetch_one(pool)
    .await
    .map_err(|e| {
        RuntimeError::Execution(format!("Failed to check email_scenario_assignment table: {e}"))
    })?;
    if !has_table {
        return Ok((None, None));
    }

    let row_opt = sqlx::query(
        r#"
        SELECT "account_id", "template_code"
        FROM "email_scenario_assignment"
        WHERE LOWER("scenario") = LOWER($1)
          AND "is_active" = true
          AND ("_tenant_id" = $2 OR $2 = '00000000-0000-0000-0000-000000000000'::uuid)
        ORDER BY CASE WHEN "_tenant_id" = $2 THEN 0 ELSE 1 END
        LIMIT 1
        "#,
    )
    .bind(scenario)
    .bind(tenant_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| {
        RuntimeError::Execution(format!("Failed to load email_scenario_assignment: {e}"))
    })?;

    if let Some(row) = row_opt {
        let acc = row
            .try_get::<Option<String>, _>("account_id")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let tpl = row
            .try_get::<Option<String>, _>("template_code")
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Ok((acc, tpl))
    } else {
        Ok((None, None))
    }
}

pub async fn resolve_account_for_delivery(
    pool: &PgPool,
    tenant_id: Uuid,
    explicit_account_id: Option<&str>,
    scenario: &str,
    fallback: &EmailSection,
) -> Result<ResolvedEmailAccount, RuntimeError> {
    let has_account_table: bool =
        sqlx::query_scalar(r#"SELECT to_regclass('public."email_account"') IS NOT NULL"#)
            .fetch_one(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Failed to check email_account table: {e}"))
            })?;

    let (scenario_acc, _) = resolve_scenario_assignment(pool, tenant_id, scenario).await?;

    let setup_default_acc: Option<String> = {
        let has_setup: bool =
            sqlx::query_scalar(r#"SELECT to_regclass('public."email_setup"') IS NOT NULL"#)
                .fetch_one(pool)
                .await
                .map_err(|e| {
                    RuntimeError::Execution(format!("Failed to check email_setup table: {e}"))
                })?;
        if has_setup {
            sqlx::query_scalar::<_, Option<String>>(
                r#"
                SELECT "default_account_id"
                FROM "email_setup"
                WHERE "primary_key_code" = 'PRIMARY'
                  AND ("_tenant_id" = $1 OR $1 = '00000000-0000-0000-0000-000000000000'::uuid)
                LIMIT 1
                "#,
            )
            .bind(tenant_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Failed to load email_setup default_account_id: {e}"))
            })?
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        } else {
            None
        }
    };

    if has_account_table {
        let candidate_id = explicit_account_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or(scenario_acc)
            .or(setup_default_acc);

        let row_opt = if let Some(ref cid) = candidate_id {
            sqlx::query(
                r#"
                SELECT "account_id", "connector_type", "sender_name", "sender_email", "reply_to_email",
                       "smtp_host", "smtp_port", "tls_mode", "smtp_username", "smtp_password",
                       "api_endpoint", "api_key", "timeout_seconds", "allow_invalid_certs"
                FROM "email_account"
                WHERE LOWER("account_id") = LOWER($1)
                  AND "is_active" = true
                  AND ("_tenant_id" = $2 OR $2 = '00000000-0000-0000-0000-000000000000'::uuid)
                LIMIT 1
                "#,
            )
            .bind(cid)
            .bind(tenant_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Failed to load EmailAccount '{cid}': {e}"))
            })?
        } else {
            sqlx::query(
                r#"
                SELECT "account_id", "connector_type", "sender_name", "sender_email", "reply_to_email",
                       "smtp_host", "smtp_port", "tls_mode", "smtp_username", "smtp_password",
                       "api_endpoint", "api_key", "timeout_seconds", "allow_invalid_certs"
                FROM "email_account"
                WHERE "is_active" = true
                  AND ("_tenant_id" = $1 OR $1 = '00000000-0000-0000-0000-000000000000'::uuid)
                ORDER BY "is_default" DESC, "_created_at" ASC
                LIMIT 1
                "#,
            )
            .bind(tenant_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| {
                RuntimeError::Execution(format!("Failed to load default EmailAccount: {e}"))
            })?
        };

        if let Some(row) = row_opt {
            let connector_str: String = row.try_get("connector_type").unwrap_or_else(|_| "SMTP".to_string());
            let tls_str: String = row.try_get("tls_mode").unwrap_or_else(|_| "StartTls".to_string());
            let connector = EmailConnector::parse(&connector_str).map_err(|e| {
                RuntimeError::Execution(format!("EmailAccount '{connector_str}' is invalid: {e}"))
            })?;
            return Ok(ResolvedEmailAccount {
                account_id: row.try_get("account_id").unwrap_or_else(|_| "PRIMARY".to_string()),
                connector,
                sender_name: row
                    .try_get::<Option<String>, _>("sender_name")
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| fallback.from_name.clone()),
                sender_email: row
                    .try_get::<Option<String>, _>("sender_email")
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| fallback.from_email.clone()),
                reply_to_email: row
                    .try_get::<Option<String>, _>("reply_to_email")
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty()),
                smtp_host: row
                    .try_get::<Option<String>, _>("smtp_host")
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty()),
                smtp_port: row
                    .try_get::<Option<i32>, _>("smtp_port")
                    .ok()
                    .flatten()
                    .map(|p| p.clamp(1, 65535) as u16)
                    .unwrap_or(587),
                tls_mode: EmailTlsMode::parse(&tls_str),
                smtp_username: row
                    .try_get::<Option<String>, _>("smtp_username")
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty()),
                smtp_password: row
                    .try_get::<Option<String>, _>("smtp_password")
                    .ok()
                    .flatten()
                    .filter(|s| !s.is_empty()),
                api_endpoint: row
                    .try_get::<Option<String>, _>("api_endpoint")
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty()),
                api_key: row
                    .try_get::<Option<String>, _>("api_key")
                    .ok()
                    .flatten()
                    .filter(|s| !s.is_empty()),
                timeout_seconds: row
                    .try_get::<Option<i32>, _>("timeout_seconds")
                    .ok()
                    .flatten()
                    .map(|t| t.clamp(3, 120) as u64)
                    .unwrap_or(fallback.timeout_seconds.clamp(3, 120)),
                allow_invalid_certs: row
                    .try_get::<Option<bool>, _>("allow_invalid_certs")
                    .ok()
                    .flatten()
                    .unwrap_or(false),
                allow_private_relay: fallback.allow_private_relay,
            });
        }
    }

    if !fallback.enabled {
        return Err(RuntimeError::Execution(
            "Outbound email is disabled in node configuration and no active EmailAccount is configured.".to_string(),
        ));
    }

    let connector = EmailConnector::parse(&fallback.connector).map_err(|e| {
        RuntimeError::Execution(format!("Node email connector is invalid: {e}"))
    })?;
    Ok(ResolvedEmailAccount {
        account_id: "NODE_DEFAULT".to_string(),
        connector,
        sender_name: fallback.from_name.clone(),
        sender_email: fallback.from_email.clone(),
        reply_to_email: fallback.reply_to.clone(),
        smtp_host: fallback.smtp_host.clone(),
        smtp_port: fallback.smtp_port,
        tls_mode: EmailTlsMode::parse(&fallback.smtp_tls_mode),
        smtp_username: fallback.smtp_username.clone(),
        smtp_password: fallback.smtp_password.clone(),
        api_endpoint: fallback.api_endpoint.clone(),
        api_key: fallback.api_key.clone(),
        timeout_seconds: fallback.timeout_seconds.clamp(3, 120),
        allow_invalid_certs: false,
        allow_private_relay: fallback.allow_private_relay,
    })
}

/// Enqueue a raw outbound email into `"email_outbox"` inside the active `DbSession` transaction.
pub async fn enqueue_in_session(
    db: &DbSession,
    ctx: &SessionContext,
    mut req: OutboundEmailRequest,
    fallback_cfg: &EmailSection,
) -> Result<Uuid, RuntimeError> {
    let mut conn = db.conn().await?;
    let setup = load_setup_in_conn(&mut conn, ctx.tenant_id).await?;
    if !setup.is_enabled {
        return Err(RuntimeError::Execution(
            "Email delivery is disabled in Email Setup.".to_string(),
        ));
    }

    if let Some(ref prefix) = setup.subject_prefix {
        if !req.subject.starts_with(prefix) {
            req.subject = format!("{prefix} {}", req.subject);
        }
    }
    if req.from_name.is_none() {
        req.from_name = setup.default_from_name.clone();
    }
    if req.reply_to.is_none() {
        req.reply_to = setup.default_reply_to.clone();
    }
    if req.account_id.is_none() {
        req.account_id = setup.default_account_id.clone();
    }
    if let Some(ref footer) = setup.footer_disclaimer {
        if let Some(ref mut txt) = req.text_body {
            if !txt.contains(footer) {
                txt.push_str("\n\n--\n");
                txt.push_str(footer);
            }
        }
        if let Some(ref mut html) = req.html_body {
            if !html.contains(footer) {
                html.push_str(&format!(
                    "<p style=\"margin-top:16px;font-size:11px;color:#64748b;\">{}</p>",
                    escape_html(footer)
                ));
            }
        }
    }

    validate_request_and_attachments(&mut req, setup.max_attachment_bytes)?;

    if !email_outbox_table_exists(&mut conn).await {
        return Err(RuntimeError::Execution(
            "email_outbox table is missing; outbound mail cannot be queued.".to_string(),
        ));
    }

    // Per-tenant sliding window from EmailSetup.rateLimitPerMinute.
    if setup.rate_limit_per_minute > 0 {
        let recent: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(*)::bigint FROM "email_outbox"
            WHERE "_tenant_id" = $1
              AND "_created_at" >= NOW() - INTERVAL '1 minute'
            "#,
        )
        .bind(ctx.tenant_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(|e| {
            RuntimeError::Execution(format!(
                "Email rate-limit check failed; refusing enqueue: {e}"
            ))
        })?;
        if recent >= i64::from(setup.rate_limit_per_minute) {
            return Err(RuntimeError::Execution(format!(
                "Email rate limit exceeded: {} messages/minute allowed for this tenant.",
                setup.rate_limit_per_minute
            )));
        }
    }

    if let Some(ref idem) = req.idempotency_key {
        let clean_idem = idem.trim();
        if !clean_idem.is_empty() {
            let existing: Option<Uuid> = sqlx::query_scalar(
                r#"
                SELECT "message_id"
                FROM "email_outbox"
                WHERE "_tenant_id" = $1 AND "idempotency_key" = $2
                LIMIT 1
                "#,
            )
            .bind(ctx.tenant_id)
            .bind(clean_idem)
            .fetch_optional(&mut *conn)
            .await
            .map_err(RuntimeError::DatabaseError)?;
            if let Some(id) = existing {
                return Ok(id);
            }
        }
    }

    let message_id = Uuid::now_v7();
    let from_name = req
        .from_name
        .clone()
        .unwrap_or_else(|| fallback_cfg.from_name.clone());
    let from_email = fallback_cfg.from_email.clone();
    let attachments_json = if req.attachments.is_empty() {
        "[]".to_string()
    } else {
        serde_json::to_string(&req.attachments)
            .map_err(|e| RuntimeError::Internal(format!("Failed to serialize attachments: {e}")))?
    };
    let headers_json = if req.headers.is_empty() {
        "{}".to_string()
    } else {
        serde_json::to_string(&req.headers)
            .map_err(|e| RuntimeError::Internal(format!("Failed to serialize headers: {e}")))?
    };

    let queued_by = req.queued_by.clone().unwrap_or_else(|| {
        if ctx.user_id.is_nil() {
            "SYSTEM".to_string()
        } else {
            ctx.user_id.to_string()
        }
    });

    let insert_sql = r#"
        INSERT INTO "email_outbox" (
            "_id", "_tenant_id", "message_id", "account_id", "scenario", "template_code",
            "priority", "status", "from_name", "from_email", "reply_to",
            "recipient_to", "recipient_cc", "recipient_bcc", "subject",
            "text_body", "html_body", "attachments_json", "headers_json",
            "idempotency_key", "correlation_id", "retry_count", "max_retries",
            "next_retry_at", "queued_by", "_created_at", "_updated_at"
        ) VALUES (
            $1, $2, $1, $3, $4, $5,
            $6, 'Queued', $7, $8, $9,
            $10, $11, $12, $13,
            $14, $15, $16, $17,
            $18, $19, 0, $20,
            NOW(), $21, NOW(), NOW()
        )
    "#;
    let res = sqlx::query(insert_sql)
        .bind(message_id)
        .bind(ctx.tenant_id)
        .bind(req.account_id.as_deref())
        .bind(&req.scenario)
        .bind(req.template_code.as_deref())
        .bind(&req.priority)
        .bind(&from_name)
        .bind(&from_email)
        .bind(req.reply_to.as_deref())
        .bind(req.to.join(", "))
        .bind(req.cc.join(", "))
        .bind(req.bcc.join(", "))
        .bind(&req.subject)
        .bind(req.text_body.as_deref())
        .bind(req.html_body.as_deref())
        .bind(&attachments_json)
        .bind(&headers_json)
        .bind(req.idempotency_key.as_deref().filter(|s| !s.trim().is_empty()))
        .bind(req.correlation_id.as_deref().filter(|s| !s.trim().is_empty()))
        .bind(setup.max_retries)
        .bind(&queued_by)
        .execute(&mut *conn)
        .await;
    db.track(res)?;

    let notify_res = sqlx::query("SELECT pg_notify('bos_event_outbox_channel', $1)")
        .bind(message_id.to_string())
        .execute(&mut *conn)
        .await;
    db.track(notify_res)?;

    if !crate::auth_outbox::is_production_profile() {
        crate::auth_outbox::record_email_dev_mailbox(
            message_id,
            ctx.tenant_id,
            &req.scenario,
            &req.to.join(", "),
            &req.subject,
            req.text_body.as_deref().unwrap_or(""),
            req.correlation_id.as_deref(),
        );
    }

    Ok(message_id)
}

/// Render a named `EmailTemplate` (DB or built-in auth fallback) and enqueue into `"email_outbox"`.
#[allow(clippy::too_many_arguments)]
pub async fn enqueue_templated_in_session(
    db: &DbSession,
    ctx: &SessionContext,
    template_code: &str,
    to: Vec<String>,
    cc: Vec<String>,
    bcc: Vec<String>,
    mut vars: JsonMap<String, JsonValue>,
    scenario: Option<String>,
    account_id: Option<String>,
    priority: Option<String>,
    attachments: Vec<EmailAttachment>,
    headers: BTreeMap<String, String>,
    idempotency_key: Option<String>,
    correlation_id: Option<String>,
    origin_hint: Option<&str>,
    fallback_cfg: &EmailSection,
) -> Result<Uuid, RuntimeError> {
    let (subj_tpl, html_tpl, text_tpl, effective_scenario) = {
        let mut conn = db.conn().await?;
        let setup = load_setup_in_conn(&mut conn, ctx.tenant_id).await?;

        if let Some(claim_path) = vars.get("claimPath").and_then(|v| v.as_str()).map(str::to_string) {
            let needs_url = vars
                .get("claimUrl")
                .and_then(|v| v.as_str())
                .is_none_or(|s| s.trim().is_empty() || s.starts_with('/'));
            if needs_url {
                let base = setup
                    .public_base_url
                    .as_deref()
                    .or(fallback_cfg.public_base_url.as_deref())
                    .or(origin_hint);
                let resolved = build_claim_url(base, &claim_path);
                vars.insert("claimUrl".to_string(), JsonValue::String(resolved));
            }
        }

        let Some((s, h, t)) = resolve_template_in_conn(&mut conn, ctx.tenant_id, template_code).await
        else {
            return Err(RuntimeError::NotFound(
                "EmailTemplate".to_string(),
                format!("Email template '{template_code}' not found or inactive."),
            ));
        };

        let scen = scenario
            .filter(|v| !v.trim().is_empty())
            .or_else(|| builtin_email_template(template_code).map(|bt| bt.scenario.to_string()))
            .unwrap_or_else(|| "Default".to_string());

        (s, h, t, scen)
    };

    if !vars.contains_key("appTitle") {
        vars.insert(
            "appTitle".to_string(),
            JsonValue::String("BOS Enterprise".to_string()),
        );
    }
    if !vars.contains_key("supportEmail") {
        vars.insert(
            "supportEmail".to_string(),
            JsonValue::String(fallback_cfg.from_email.clone()),
        );
    }

    let rendered_subject = render_template_str(&subj_tpl, &vars, false);
    let rendered_html = if html_tpl.trim().is_empty() {
        None
    } else {
        Some(render_template_str(&html_tpl, &vars, true))
    };
    let rendered_text = text_tpl
        .filter(|t| !t.trim().is_empty())
        .map(|t| render_template_str(&t, &vars, false));

    let req = OutboundEmailRequest {
        to,
        cc,
        bcc,
        reply_to: None,
        from_name: None,
        subject: rendered_subject,
        text_body: rendered_text,
        html_body: rendered_html,
        scenario: effective_scenario,
        account_id,
        template_code: Some(template_code.trim().to_string()),
        priority: priority.unwrap_or_else(|| "Normal".to_string()),
        attachments,
        headers,
        idempotency_key,
        correlation_id,
        queued_by: None,
    };

    enqueue_in_session(db, ctx, req, fallback_cfg).await
}

fn is_restricted_smtp_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    if lower == "localhost"
        || lower.ends_with(".localhost")
        || lower == "metadata.google.internal"
    {
        return true;
    }
    if let Ok(ip) = lower.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || v4.is_multicast()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.is_unspecified() || v6.is_multicast()
            }
        };
    }
    false
}

fn build_lettre_message(
    account: &ResolvedEmailAccount,
    req: &OutboundEmailRequest,
) -> Result<Message, RuntimeError> {
    let sender_mb = validate_email_address(&account.sender_email)?;
    let from_name = req
        .from_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&account.sender_name);
    let from_mb = Mailbox::new(Some(sanitize_header_value(from_name)?), sender_mb.email);

    let mut builder = Message::builder()
        .from(from_mb)
        .subject(sanitize_header_value(&req.subject)?);

    if let Some(ref rt) = req.reply_to.as_ref().or(account.reply_to_email.as_ref()) {
        if !rt.trim().is_empty() {
            builder = builder.reply_to(validate_email_address(rt)?);
        }
    }

    for addr in &req.to {
        builder = builder.to(validate_email_address(addr)?);
    }
    for addr in &req.cc {
        builder = builder.cc(validate_email_address(addr)?);
    }
    for addr in &req.bcc {
        builder = builder.bcc(validate_email_address(addr)?);
    }

    let plain = req.text_body.clone().unwrap_or_default();
    let html = req.html_body.clone();

    let body_part = match html {
        Some(h) if !h.trim().is_empty() => MultiPart::alternative_plain_html(plain, h),
        _ => {
            if req.attachments.is_empty() {
                return builder
                    .header(ContentType::TEXT_PLAIN)
                    .body(plain)
                    .map_err(|e| RuntimeError::Internal(format!("Failed to build email message: {e}")));
            }
            MultiPart::alternative().singlepart(SinglePart::plain(plain))
        }
    };

    if req.attachments.is_empty() {
        builder
            .multipart(body_part)
            .map_err(|e| RuntimeError::Internal(format!("Failed to build MIME email: {e}")))
    } else {
        let mut mixed = MultiPart::mixed().multipart(body_part);
        for att in &req.attachments {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(att.content_base64.trim())
                .map_err(|e| {
                    RuntimeError::Execution(format!(
                        "Invalid attachment base64 '{}': {e}",
                        att.filename
                    ))
                })?;
            let ct = ContentType::parse(&att.content_type).unwrap_or_else(|_| {
                ContentType::parse("application/octet-stream")
                    .unwrap_or(ContentType::TEXT_PLAIN)
            });
            mixed = mixed.singlepart(Attachment::new(att.filename.clone()).body(bytes, ct));
        }
        builder
            .multipart(mixed)
            .map_err(|e| RuntimeError::Internal(format!("Failed to build MIME email: {e}")))
    }
}

/// Deliver a validated email using the resolved transport. Must NOT be called while holding a DB tx.
pub async fn deliver_message(
    account: &ResolvedEmailAccount,
    req: &OutboundEmailRequest,
    tenant_id: Uuid,
    message_id: Uuid,
) -> Result<EmailDeliveryReceipt, RuntimeError> {
    let started = Instant::now();
    let is_prod = crate::auth_outbox::is_production_profile();

    match account.connector {
        EmailConnector::DevMailbox => {
            if is_prod || !crate::auth_outbox::dev_mailbox_enabled() {
                return Err(RuntimeError::Execution(
                    "DevMailbox email connector is unavailable: it is forbidden in production and only compiled into builds with the `dev-mailbox` feature. Configure an SMTP or HTTP email provider account.".to_string(),
                ));
            }
            crate::auth_outbox::record_email_dev_mailbox(
                message_id,
                tenant_id,
                &req.scenario,
                &req.to.join(", "),
                &req.subject,
                req.text_body.as_deref().unwrap_or(""),
                req.correlation_id.as_deref(),
            );
            Ok(EmailDeliveryReceipt {
                provider_message_id: format!("dev_{message_id}"),
                transport: "DevMailbox".to_string(),
                latency_ms: started.elapsed().as_millis() as u64,
            })
        }
        EmailConnector::Smtp => {
            let host = account
                .smtp_host
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    RuntimeError::Execution(format!(
                        "Email account '{}' is set to SMTP but has no smtp_host configured.",
                        account.account_id
                    ))
                })?;

            if is_prod && !account.allow_private_relay && is_restricted_smtp_host(host) {
                return Err(RuntimeError::SecurityError(format!(
                    "Production profile blocks loopback/link-local SMTP relay host '{host}' unless allow_private_relay is enabled."
                )));
            }
            if is_prod && !account.allow_private_relay && account.tls_mode == EmailTlsMode::None {
                return Err(RuntimeError::SecurityError(
                    "Plaintext SMTP (TLS None) is forbidden in production unless allow_private_relay is enabled.".to_string(),
                ));
            }

            let msg = build_lettre_message(account, req)?;
            let timeout = Duration::from_secs(account.timeout_seconds.clamp(3, 120));

            let mut tls_builder = TlsParameters::builder(host.to_string());
            if account.allow_invalid_certs && !is_prod {
                tls_builder = tls_builder.dangerous_accept_invalid_certs(true);
            }
            let tls_params = tls_builder.build_rustls().map_err(|e| {
                RuntimeError::Internal(format!("SMTP TLS parameter error for '{host}': {e}"))
            })?;

            let mut builder = match account.tls_mode {
                EmailTlsMode::ImplicitTls => {
                    AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
                        .port(account.smtp_port)
                        .tls(Tls::Wrapper(tls_params))
                }
                EmailTlsMode::StartTls => {
                    AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
                        .port(account.smtp_port)
                        .tls(Tls::Required(tls_params))
                }
                EmailTlsMode::None => {
                    AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
                        .port(account.smtp_port)
                        .tls(Tls::None)
                }
            };

            builder = builder.timeout(Some(timeout));
            if let (Some(u), Some(p)) = (account.smtp_username.as_deref(), account.smtp_password.as_deref()) {
                if !u.trim().is_empty() {
                    builder = builder.credentials(Credentials::new(u.to_string(), p.to_string()));
                }
            }

            let mailer = builder.build();
            let resp = mailer.send(msg).await.map_err(|e| {
                RuntimeError::Internal(format!("SMTP delivery failed via '{host}': {e}"))
            })?;
            let provider_id = resp
                .message()
                .next()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("smtp_{message_id}"));

            Ok(EmailDeliveryReceipt {
                provider_message_id: provider_id,
                transport: format!("SMTP:{}:{}", host, account.smtp_port),
                latency_ms: started.elapsed().as_millis() as u64,
            })
        }
        EmailConnector::Resend
        | EmailConnector::SendGrid
        | EmailConnector::Brevo
        | EmailConnector::Postmark => {
            deliver_via_http_api(account, req, message_id, started).await
        }
    }
}

async fn deliver_via_http_api(
    account: &ResolvedEmailAccount,
    req: &OutboundEmailRequest,
    message_id: Uuid,
    started: Instant,
) -> Result<EmailDeliveryReceipt, RuntimeError> {
    let api_key = account
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            RuntimeError::Execution(format!(
                "Email account '{}' ({}) requires an API key.",
                account.account_id,
                account.connector.as_str()
            ))
        })?;

    let default_url = match account.connector {
        EmailConnector::Resend => "https://api.resend.com/emails",
        EmailConnector::SendGrid => "https://api.sendgrid.com/v3/mail/send",
        EmailConnector::Brevo => "https://api.brevo.com/v3/smtp/email",
        EmailConnector::Postmark => "https://api.postmarkapp.com/email",
        _ => "",
    };
    let endpoint = account
        .api_endpoint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_url);

    if !account.allow_private_relay {
        crate::quickjs_engine::refuse_unreal_http(endpoint)
            .map_err(RuntimeError::SecurityError)?;
    }

    let from_name = req
        .from_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&account.sender_name);
    let reply_to = req.reply_to.as_deref().or(account.reply_to_email.as_deref());

    let client = EMAIL_HTTP_CLIENT
        .as_ref()
        .map_err(|e| RuntimeError::Internal(e.clone()))?;

    let (body, auth_header_name, auth_header_val) = match account.connector {
        EmailConnector::Resend => {
            let mut obj = serde_json::json!({
                "from": format!("{from_name} <{}>", account.sender_email),
                "to": req.to,
                "subject": req.subject,
            });
            if !req.cc.is_empty() {
                obj["cc"] = serde_json::json!(req.cc);
            }
            if !req.bcc.is_empty() {
                obj["bcc"] = serde_json::json!(req.bcc);
            }
            if let Some(rt) = reply_to {
                obj["reply_to"] = serde_json::json!(rt);
            }
            if let Some(ref text) = req.text_body {
                obj["text"] = serde_json::json!(text);
            }
            if let Some(ref html) = req.html_body {
                obj["html"] = serde_json::json!(html);
            }
            if !req.attachments.is_empty() {
                let atts: Vec<JsonValue> = req
                    .attachments
                    .iter()
                    .map(|a| {
                        serde_json::json!({
                            "filename": a.filename,
                            "content": a.content_base64,
                            "content_type": a.content_type
                        })
                    })
                    .collect();
                obj["attachments"] = JsonValue::Array(atts);
            }
            (obj, "Authorization", format!("Bearer {api_key}"))
        }
        EmailConnector::SendGrid => {
            let to_arr: Vec<JsonValue> = req
                .to
                .iter()
                .map(|e| serde_json::json!({ "email": e }))
                .collect();
            let mut pers = serde_json::json!({ "to": to_arr, "subject": req.subject });
            if !req.cc.is_empty() {
                pers["cc"] = serde_json::Value::Array(
                    req.cc.iter().map(|e| serde_json::json!({ "email": e })).collect(),
                );
            }
            if !req.bcc.is_empty() {
                pers["bcc"] = serde_json::Value::Array(
                    req.bcc.iter().map(|e| serde_json::json!({ "email": e })).collect(),
                );
            }
            let mut content = Vec::new();
            if let Some(ref text) = req.text_body {
                content.push(serde_json::json!({ "type": "text/plain", "value": text }));
            }
            if let Some(ref html) = req.html_body {
                content.push(serde_json::json!({ "type": "text/html", "value": html }));
            }
            let mut obj = serde_json::json!({
                "personalizations": [pers],
                "from": { "email": account.sender_email, "name": from_name },
                "content": content,
            });
            if let Some(rt) = reply_to {
                obj["reply_to"] = serde_json::json!({ "email": rt });
            }
            if !req.attachments.is_empty() {
                obj["attachments"] = JsonValue::Array(
                    req.attachments
                        .iter()
                        .map(|a| {
                            serde_json::json!({
                                "content": a.content_base64,
                                "type": a.content_type,
                                "filename": a.filename
                            })
                        })
                        .collect(),
                );
            }
            (obj, "Authorization", format!("Bearer {api_key}"))
        }
        EmailConnector::Brevo => {
            let mut obj = serde_json::json!({
                "sender": { "name": from_name, "email": account.sender_email },
                "to": req.to.iter().map(|e| serde_json::json!({ "email": e })).collect::<Vec<_>>(),
                "subject": req.subject,
            });
            if !req.cc.is_empty() {
                obj["cc"] = JsonValue::Array(
                    req.cc.iter().map(|e| serde_json::json!({ "email": e })).collect(),
                );
            }
            if !req.bcc.is_empty() {
                obj["bcc"] = JsonValue::Array(
                    req.bcc.iter().map(|e| serde_json::json!({ "email": e })).collect(),
                );
            }
            if let Some(rt) = reply_to {
                obj["replyTo"] = serde_json::json!({ "email": rt });
            }
            if let Some(ref text) = req.text_body {
                obj["textContent"] = serde_json::json!(text);
            }
            if let Some(ref html) = req.html_body {
                obj["htmlContent"] = serde_json::json!(html);
            }
            (obj, "api-key", api_key.to_string())
        }
        EmailConnector::Postmark => {
            let mut obj = serde_json::json!({
                "From": format!("{from_name} <{}>", account.sender_email),
                "To": req.to.join(", "),
                "Subject": req.subject,
            });
            if !req.cc.is_empty() {
                obj["Cc"] = serde_json::json!(req.cc.join(", "));
            }
            if !req.bcc.is_empty() {
                obj["Bcc"] = serde_json::json!(req.bcc.join(", "));
            }
            if let Some(rt) = reply_to {
                obj["ReplyTo"] = serde_json::json!(rt);
            }
            if let Some(ref text) = req.text_body {
                obj["TextBody"] = serde_json::json!(text);
            }
            if let Some(ref html) = req.html_body {
                obj["HtmlBody"] = serde_json::json!(html);
            }
            (obj, "X-Postmark-Server-Token", api_key.to_string())
        }
        _ => {
            return Err(RuntimeError::Internal(
                "Unsupported HTTP email connector.".to_string(),
            ));
        }
    };

    let resp = client
        .post(endpoint)
        .timeout(Duration::from_secs(account.timeout_seconds.clamp(3, 120)))
        .header("Content-Type", "application/json")
        .header(auth_header_name, auth_header_val)
        .json(&body)
        .send()
        .await
        .map_err(|e| {
            RuntimeError::Internal(format!(
                "{} HTTP email request failed: {e}",
                account.connector.as_str()
            ))
        })?;

    let status = resp.status();
    let header_msg_id = resp
        .headers()
        .get("x-message-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let resp_text = resp.text().await.unwrap_or_default();

    if !status.is_success() {
        let preview: String = resp_text.chars().take(300).collect();
        return Err(RuntimeError::Internal(format!(
            "{} returned HTTP {}: {}",
            account.connector.as_str(),
            status.as_u16(),
            preview
        )));
    }

    let json_id = serde_json::from_str::<JsonValue>(&resp_text)
        .ok()
        .and_then(|v| {
            v.get("id")
                .or_else(|| v.get("messageId"))
                .or_else(|| v.get("MessageID"))
                .and_then(|s| s.as_str())
                .map(str::to_string)
        });

    Ok(EmailDeliveryReceipt {
        provider_message_id: json_id
            .or(header_msg_id)
            .unwrap_or_else(|| format!("{}_{message_id}", account.connector.as_str().to_lowercase())),
        transport: account.connector.as_str().to_string(),
        latency_ms: started.elapsed().as_millis() as u64,
    })
}

fn sanitize_delivery_error(err: &str, account: &ResolvedEmailAccount) -> String {
    let mut cleaned = err.to_string();
    if let Some(ref pwd) = account.smtp_password {
        if !pwd.is_empty() {
            cleaned = cleaned.replace(pwd, "[REDACTED]");
        }
    }
    if let Some(ref key) = account.api_key {
        if !key.is_empty() {
            cleaned = cleaned.replace(key, "[REDACTED]");
        }
    }
    cleaned.chars().take(500).collect()
}

/// Process a batch of queued `"email_outbox"` rows using lock-free two-phase claiming:
/// 1. Claim due rows (`Queued` -> `Sending`) in a short `FOR UPDATE SKIP LOCKED` query.
/// 2. Release all DB locks and transmit over SMTP/HTTPS/DevMailbox.
/// 3. Update final `Sent` or exponential-backoff `Queued`/`Failed` status.
pub async fn process_outbox_batch(
    pool: &PgPool,
    batch_size: i64,
    tenant_filter: Option<Uuid>,
    fallback_cfg: &EmailSection,
) -> Result<ProcessEmailOutboxSummary, RuntimeError> {
    if !email_outbox_exists_on_pool(pool).await {
        return Ok(ProcessEmailOutboxSummary::default());
    }

    // Recover orphaned rows stuck in 'Sending' for >5 minutes due to node crash.
    sqlx::query(
        r#"
        UPDATE "email_outbox"
        SET "status" = 'Queued', "_updated_at" = NOW()
        WHERE "status" = 'Sending'
          AND "_updated_at" < NOW() - INTERVAL '5 minutes'
          AND ($1::uuid IS NULL OR "_tenant_id" = $1)
        "#,
    )
    .bind(tenant_filter)
    .execute(pool)
    .await
    .map_err(RuntimeError::DatabaseError)?;

    let rows = sqlx::query(
        r#"
        WITH due AS (
            SELECT "message_id"
            FROM "email_outbox"
            WHERE "status" = 'Queued'
              AND "retry_count" < "max_retries"
              AND ("next_retry_at" IS NULL OR "next_retry_at" <= NOW())
              AND ($2::uuid IS NULL OR "_tenant_id" = $2)
            ORDER BY
                CASE "priority"
                    WHEN 'Critical' THEN 0
                    WHEN 'High' THEN 1
                    WHEN 'Normal' THEN 2
                    ELSE 3
                END ASC,
                "_created_at" ASC
            LIMIT $1
            FOR UPDATE SKIP LOCKED
        )
        UPDATE "email_outbox" o
        SET "status" = 'Sending', "_updated_at" = NOW()
        FROM due
        WHERE o."message_id" = due."message_id"
        RETURNING o."message_id", o."_tenant_id", o."account_id", o."scenario", o."template_code",
                  o."priority", o."from_name", o."reply_to", o."recipient_to", o."recipient_cc",
                  o."recipient_bcc", o."subject", o."text_body", o."html_body",
                  o."attachments_json", o."headers_json", o."idempotency_key", o."correlation_id",
                  o."retry_count", o."max_retries"
        "#,
    )
    .bind(batch_size.clamp(1, 100))
    .bind(tenant_filter)
    .fetch_all(pool)
    .await
    .map_err(RuntimeError::DatabaseError)?;

    let mut succeeded = 0usize;
    let mut failed = 0usize;

    for row in &rows {
        let message_id: Uuid = row.try_get("message_id")?;
        let tenant_id: Uuid = row.try_get("_tenant_id")?;
        let account_id: Option<String> = row.try_get::<Option<String>, _>("account_id").ok().flatten();
        let scenario: String = row.try_get("scenario").unwrap_or_else(|_| "Default".to_string());
        let template_code: Option<String> = row.try_get::<Option<String>, _>("template_code").ok().flatten();
        let priority: String = row.try_get("priority").unwrap_or_else(|_| "Normal".to_string());
        let from_name: Option<String> = row.try_get::<Option<String>, _>("from_name").ok().flatten();
        let reply_to: Option<String> = row.try_get::<Option<String>, _>("reply_to").ok().flatten();
        let to_raw: String = row.try_get("recipient_to").unwrap_or_default();
        let cc_raw: String = row.try_get::<Option<String>, _>("recipient_cc").ok().flatten().unwrap_or_default();
        let bcc_raw: String = row.try_get::<Option<String>, _>("recipient_bcc").ok().flatten().unwrap_or_default();
        let subject: String = row.try_get("subject").unwrap_or_default();
        let text_body: Option<String> = row.try_get::<Option<String>, _>("text_body").ok().flatten();
        let html_body: Option<String> = row.try_get::<Option<String>, _>("html_body").ok().flatten();
        let att_raw: String = row
            .try_get::<Option<String>, _>("attachments_json")
            .ok()
            .flatten()
            .unwrap_or_else(|| "[]".to_string());
        let hdr_raw: String = row
            .try_get::<Option<String>, _>("headers_json")
            .ok()
            .flatten()
            .unwrap_or_else(|| "{}".to_string());
        let idempotency_key: Option<String> = row.try_get::<Option<String>, _>("idempotency_key").ok().flatten();
        let correlation_id: Option<String> = row.try_get::<Option<String>, _>("correlation_id").ok().flatten();
        let retry_count: i32 = row.try_get("retry_count").unwrap_or(0);
        let max_retries: i32 = row.try_get("max_retries").unwrap_or(5);

        let split_csv = |s: &str| -> Vec<String> {
            s.split([',', ';'])
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .collect()
        };

        let attachments: Vec<EmailAttachment> = serde_json::from_str(&att_raw).unwrap_or_default();
        let headers: BTreeMap<String, String> = serde_json::from_str(&hdr_raw).unwrap_or_default();

        let req = OutboundEmailRequest {
            to: split_csv(&to_raw),
            cc: split_csv(&cc_raw),
            bcc: split_csv(&bcc_raw),
            reply_to,
            from_name,
            subject,
            text_body,
            html_body,
            scenario: scenario.clone(),
            account_id: account_id.clone(),
            template_code,
            priority,
            attachments,
            headers,
            idempotency_key,
            correlation_id,
            queued_by: None,
        };

        let account = resolve_account_for_delivery(
            pool,
            tenant_id,
            account_id.as_deref(),
            &scenario,
            fallback_cfg,
        )
        .await;

        let delivery_res = match &account {
            Ok(acc) => deliver_message(acc, &req, tenant_id, message_id).await,
            Err(e) => Err(RuntimeError::Execution(e.to_string())),
        };

        match delivery_res {
            Ok(receipt) => {
                let (acc_id, sender_email, sender_name) = match &account {
                    Ok(acc) => (
                        acc.account_id.as_str(),
                        acc.sender_email.as_str(),
                        acc.sender_name.as_str(),
                    ),
                    Err(_) => ("NODE_DEFAULT", fallback_cfg.from_email.as_str(), fallback_cfg.from_name.as_str()),
                };
                sqlx::query(
                    r#"
                    UPDATE "email_outbox"
                    SET "status" = 'Sent',
                        "account_id" = COALESCE("account_id", $2),
                        "provider_message_id" = $3,
                        "transport_used" = $4,
                        "from_email" = $5,
                        "from_name" = COALESCE(NULLIF("from_name", ''), $6),
                        "last_error" = NULL,
                        "sent_at" = NOW(),
                        "_updated_at" = NOW()
                    WHERE "message_id" = $1
                    "#,
                )
                .bind(message_id)
                .bind(acc_id)
                .bind(&receipt.provider_message_id)
                .bind(&receipt.transport)
                .bind(sender_email)
                .bind(sender_name)
                .execute(pool)
                .await
                .map_err(RuntimeError::DatabaseError)?;
                succeeded += 1;
            }
            Err(err) => {
                let raw_err = err.to_string();
                let sanitized_err = match &account {
                    Ok(acc) => sanitize_delivery_error(&raw_err, acc),
                    Err(_) => raw_err.chars().take(500).collect(),
                };
                tracing::warn!(
                    target: "bos::email",
                    message_id = %message_id,
                    error = %sanitized_err,
                    "Outbound email delivery failed"
                );
                let base_delay_secs = {
                    let mut setup_delay = 15_i64;
                    if let Ok(mut c) = pool.acquire().await {
                        if let Ok(setup) = load_setup_in_conn(&mut c, tenant_id).await {
                            setup_delay = i64::from(setup.retry_base_delay_seconds.max(1));
                        }
                    }
                    setup_delay
                };
                let new_retry = retry_count + 1;
                let new_status = if new_retry >= max_retries {
                    "Failed"
                } else {
                    "Queued"
                };
                let exp = (new_retry.min(10)) as u32;
                let backoff_secs =
                    (base_delay_secs.saturating_mul(2_i64.pow(exp))).min(MAX_RETRY_BACKOFF_SECS);
                sqlx::query(
                    r#"
                    UPDATE "email_outbox"
                    SET "status" = $2,
                        "retry_count" = $3,
                        "last_error" = $4,
                        "next_retry_at" = NOW() + ($5 * INTERVAL '1 second'),
                        "_updated_at" = NOW()
                    WHERE "message_id" = $1
                    "#,
                )
                .bind(message_id)
                .bind(new_status)
                .bind(new_retry)
                .bind(&sanitized_err)
                .bind(backoff_secs)
                .execute(pool)
                .await
                .map_err(RuntimeError::DatabaseError)?;
                failed += 1;
            }
        }
    }

    let remaining: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)::bigint
        FROM "email_outbox"
        WHERE "status" = 'Queued'
          AND ($1::uuid IS NULL OR "_tenant_id" = $1)
        "#,
    )
    .bind(tenant_filter)
    .fetch_one(pool)
    .await
    .unwrap_or(0);

    let _ = priority_rank("Normal");

    Ok(ProcessEmailOutboxSummary {
        processed: succeeded + failed,
        succeeded,
        failed,
        remaining: remaining.max(0) as usize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    #[test]
    fn test_validate_email_and_crlf_rejection() {
        assert!(validate_email_address("alice@example.com").is_ok());
        assert!(validate_email_address("Alice Smith <alice@example.com>").is_ok());
        assert!(validate_email_address("admin@bos.local").is_ok());

        assert!(validate_email_address("").is_err());
        assert!(validate_email_address("not-an-email").is_err());
        assert!(validate_email_address("user@localhost").is_err());
        assert!(validate_email_address("alice@example.com\r\nBcc: evil@attacker.com").is_err());
        assert!(sanitize_header_value("Hello\nBcc: attacker@evil.com").is_err());
    }

    #[test]
    fn test_render_template_html_escaping() {
        let mut vars = JsonMap::new();
        vars.insert(
            "fullName".to_string(),
            JsonValue::String("<script>alert(1)</script>".to_string()),
        );
        vars.insert(
            "claimUrl".to_string(),
            JsonValue::String("https://erp.example.com/?claim_token=abc&x=1".to_string()),
        );
        let html = render_template_str(
            "<p>Hello {{fullName}}</p><a href=\"{{claimUrl}}\">Go</a>",
            &vars,
            true,
        );
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("claim_token=abc&amp;x=1"));
        assert!(!html.contains("<script>"));

        let text = render_template_str("Hello {{fullName}} -> {{claimUrl}}", &vars, false);
        assert!(text.contains("claim_token=abc&x=1"));
    }

    #[tokio::test]
    async fn test_real_smtp_wire_delivery_over_loopback_tcp() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind tcp");
        let port = listener.local_addr().expect("local addr").port();

        let server_task = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.expect("accept");
            let (reader, mut writer) = socket.into_split();
            let mut lines = BufReader::new(reader).lines();

            writer
                .write_all(b"220 127.0.0.1 ESMTP BOS-Test\r\n")
                .await
                .expect("banner");

            let mut received_mail_from = String::new();
            let mut received_rcpt_to = Vec::new();
            let mut received_data = String::new();
            let mut in_data = false;

            while let Ok(Some(line)) = lines.next_line().await {
                if in_data {
                    if line == "." {
                        in_data = false;
                        writer.write_all(b"250 2.0.0 Ok: queued as bos-smtp-test-1\r\n").await.expect("250");
                    } else {
                        received_data.push_str(&line);
                        received_data.push('\n');
                    }
                    continue;
                }
                let upper = line.to_ascii_uppercase();
                if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                    writer
                        .write_all(b"250-127.0.0.1\r\n250 AUTH PLAIN LOGIN\r\n")
                        .await
                        .expect("ehlo");
                } else if upper.starts_with("AUTH PLAIN") {
                    writer.write_all(b"235 2.7.0 Authentication successful\r\n").await.expect("auth");
                } else if upper.starts_with("MAIL FROM:") {
                    received_mail_from = line;
                    writer.write_all(b"250 2.1.0 Ok\r\n").await.expect("mail");
                } else if upper.starts_with("RCPT TO:") {
                    received_rcpt_to.push(line);
                    writer.write_all(b"250 2.1.5 Ok\r\n").await.expect("rcpt");
                } else if upper == "DATA" {
                    in_data = true;
                    writer.write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n").await.expect("data");
                } else if upper == "QUIT" {
                    writer.write_all(b"221 2.0.0 Bye\r\n").await.expect("quit");
                    break;
                } else {
                    writer.write_all(b"250 Ok\r\n").await.expect("ok");
                }
            }

            (received_mail_from, received_rcpt_to, received_data)
        });

        let account = ResolvedEmailAccount {
            account_id: "TEST_SMTP".to_string(),
            connector: EmailConnector::Smtp,
            sender_name: "BOS Mailer".to_string(),
            sender_email: "noreply@bos.example.com".to_string(),
            reply_to_email: Some("support@bos.example.com".to_string()),
            smtp_host: Some("127.0.0.1".to_string()),
            smtp_port: port,
            tls_mode: EmailTlsMode::None,
            smtp_username: Some("mailer".to_string()),
            smtp_password: Some("secret-token".to_string()),
            api_endpoint: None,
            api_key: None,
            timeout_seconds: 10,
            allow_invalid_certs: false,
            allow_private_relay: true,
        };

        let req = OutboundEmailRequest {
            to: vec!["user@example.org".to_string()],
            cc: vec![],
            bcc: vec![],
            reply_to: None,
            from_name: None,
            subject: "BOS Password Reset".to_string(),
            text_body: Some("Reset here: https://erp.example.com/?claim_token=tok123".to_string()),
            html_body: Some("<p>Reset here: https://erp.example.com/?claim_token=tok123</p>".to_string()),
            scenario: "PasswordReset".to_string(),
            account_id: Some("TEST_SMTP".to_string()),
            template_code: Some("AUTH_PASSWORD_RESET".to_string()),
            priority: "High".to_string(),
            attachments: vec![],
            headers: BTreeMap::new(),
            idempotency_key: None,
            correlation_id: None,
            queued_by: Some("test".to_string()),
        };

        let receipt = deliver_message(&account, &req, Uuid::nil(), Uuid::now_v7())
            .await
            .expect("SMTP delivery must succeed");
        assert!(receipt.transport.contains("SMTP:127.0.0.1:"));

        let (mail_from, rcpt_to, data) = server_task.await.expect("server task");
        assert!(mail_from.contains("noreply@bos.example.com"));
        assert_eq!(rcpt_to.len(), 1);
        assert!(rcpt_to[0].contains("user@example.org"));
        assert!(data.contains("Subject: BOS Password Reset"));
        assert!(data.contains("claim_token=tok123"));
        assert!(data.contains("text/plain"));
        assert!(data.contains("text/html"));
    }
}
