use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevMailboxMessage {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub event_name: String,
    pub recipient: String,
    pub subject: String,
    pub body_preview: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub created_at: String,
}

const MAX_DEV_MAILBOX_ITEMS: usize = 100;

static DEV_MAILBOX: LazyLock<Mutex<VecDeque<DevMailboxMessage>>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(MAX_DEV_MAILBOX_ITEMS)));

pub fn is_production_profile() -> bool {
    std::env::var("BOS_ENV")
        .map(|v| v.eq_ignore_ascii_case("production"))
        .unwrap_or(false)
        || std::env::var("NODE_ENV")
            .map(|v| v.eq_ignore_ascii_case("production"))
            .unwrap_or(false)
}

/// True only in builds compiled with the `dev-mailbox` feature and outside the production profile.
pub fn dev_mailbox_enabled() -> bool {
    cfg!(feature = "dev-mailbox") && !is_production_profile()
}

/// Record an `AuthManager` transactional outbox notification in memory for local dev inspection
/// (only when `dev_mailbox_enabled()`).
pub fn record_auth_outbox_message(
    id: Uuid,
    tenant_id: Uuid,
    publisher: &str,
    event_name: &str,
    payload: &serde_json::Value,
) {
    if !dev_mailbox_enabled() || !publisher.eq_ignore_ascii_case("AuthManager") {
        return;
    }

    let recipient = payload
        .get("email")
        .or_else(|| payload.get("username"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown@bos.local")
        .to_string();
    let code = payload
        .get("code")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let claim_path = payload
        .get("claimPath")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let (subject, body_preview) = match event_name {
        "MfaOtpRequested" => (
            "Your BOS verification code".to_string(),
            format!(
                "One-time MFA code for {}: {}",
                recipient,
                code.as_deref().unwrap_or("******")
            ),
        ),
        "PasswordResetRequested" => (
            "BOS Password Reset Request".to_string(),
            format!(
                "Single-use password reset link: {}",
                claim_path.as_deref().unwrap_or("/")
            ),
        ),
        "UserInvited" => (
            "Welcome to BOS Enterprise".to_string(),
            format!(
                "Claim and activate your account: {}",
                claim_path.as_deref().unwrap_or("/")
            ),
        ),
        "MagicLinkRequested" => (
            "Your BOS sign-in code".to_string(),
            format!(
                "Passwordless sign-in code for {}: {}",
                recipient,
                code.as_deref().unwrap_or("******")
            ),
        ),
        other => (
            format!("BOS Security Notification: {other}"),
            payload.to_string(),
        ),
    };

    let msg = DevMailboxMessage {
        id,
        tenant_id,
        event_name: event_name.to_string(),
        recipient,
        subject,
        body_preview,
        claim_path,
        code,
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    if let Ok(mut guard) = DEV_MAILBOX.lock() {
        if guard.len() >= MAX_DEV_MAILBOX_ITEMS {
            guard.pop_back();
        }
        guard.push_front(msg);
    }
}

/// Record a transactional email message in the in-memory dev mailbox (only when `dev_mailbox_enabled()`).
pub fn record_email_dev_mailbox(
    id: Uuid,
    tenant_id: Uuid,
    scenario: &str,
    recipient: &str,
    subject: &str,
    body_preview: &str,
    claim_path: Option<&str>,
) {
    if !dev_mailbox_enabled() {
        return;
    }

    let preview: String = body_preview.chars().take(400).collect();
    let msg = DevMailboxMessage {
        id,
        tenant_id,
        event_name: format!("Email:{scenario}"),
        recipient: recipient.to_string(),
        subject: subject.to_string(),
        body_preview: preview,
        claim_path: claim_path.map(str::to_string),
        code: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };

    if let Ok(mut guard) = DEV_MAILBOX.lock() {
        if guard.len() >= MAX_DEV_MAILBOX_ITEMS {
            guard.pop_back();
        }
        guard.push_front(msg);
    }
}

pub fn list_dev_mailbox() -> Vec<DevMailboxMessage> {
    if !dev_mailbox_enabled() {
        return Vec::new();
    }
    DEV_MAILBOX
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn clear_dev_mailbox() {
    if let Ok(mut g) = DEV_MAILBOX.lock() {
        g.clear();
    }
}
