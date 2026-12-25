use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupDenial {
    Sealed,
    NotIssued,
    Invalid,
}

impl SetupDenial {
    pub fn code(&self) -> &'static str {
        match self {
            SetupDenial::Sealed => "SETUP_SEALED",
            SetupDenial::NotIssued => "SETUP_TOKEN_NOT_ISSUED",
            SetupDenial::Invalid => "SETUP_TOKEN_REQUIRED",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            SetupDenial::Sealed => "This system is already set up.",
            SetupDenial::NotIssued => {
                "No one-time setup token has been issued. Restart the BOS node to print a setup link, or run `bosc setup-token` / `bosc setup`."
            }
            SetupDenial::Invalid => {
                "Valid one-time setup token required. Open the setup URL printed in your BOS server terminal, or run `bosc setup-token`."
            }
        }
    }
}

#[derive(Debug, Clone)]
struct ActiveSetupToken {
    token_hash: [u8; 32],
    expires_at: Instant,
    consumed: bool,
}

/// Manages the Day-0 one-time setup token.
///
/// Only the SHA-256 digest is kept in memory (and optionally in `_bos_sys_info`);
/// verification is constant-time and consumption is atomic so the token can only
/// be claimed once. When a pool is available, claim state survives restarts and
/// multi-process on-prem nodes.
#[derive(Debug, Default)]
pub struct SetupTokenGuard {
    state: Mutex<Option<ActiveSetupToken>>,
    sealed: Mutex<bool>,
}

impl SetupTokenGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Issue a fresh single-use setup token valid for `ttl`, returning the raw token once.
    pub fn issue(&self, ttl: Duration) -> String {
        use p256::elliptic_curve::rand_core::{OsRng, RngCore};

        let mut raw = [0u8; 32];
        OsRng.fill_bytes(&mut raw);
        let token = format!("bos_setup_{}", b64url_encode(&raw));
        let digest = sha256_bytes(token.as_bytes());

        {
            let mut sealed_guard = self.sealed.lock().unwrap_or_else(|e| e.into_inner());
            *sealed_guard = false;
        }
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(ActiveSetupToken {
                token_hash: digest,
                expires_at: Instant::now() + ttl,
                consumed: false,
            });
        }

        token
    }

    /// True until setup is sealed. An unsealed node always needs a valid token, including when no
    /// token was ever issued (`verify` then fails), so an embedder that forgets `issue` fails closed.
    pub fn requires_token(&self) -> bool {
        !*self.sealed.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// True once a token has been issued on this process (or hydrated from DB).
    pub fn token_issued(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Gate for first-run endpoints: sealed, never-issued, and invalid tokens are all refused.
    pub fn authorize(&self, candidate: &str) -> Result<(), SetupDenial> {
        if *self.sealed.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(SetupDenial::Sealed);
        }
        if !self.token_issued() {
            return Err(SetupDenial::NotIssued);
        }
        if self.verify(candidate) {
            Ok(())
        } else {
            Err(SetupDenial::Invalid)
        }
    }

    /// Verify a candidate token in constant time without consuming it.
    pub fn verify(&self, candidate: &str) -> bool {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            return false;
        }
        let sealed = *self.sealed.lock().unwrap_or_else(|e| e.into_inner());
        if sealed {
            return false;
        }
        let cand_hash = sha256_bytes(trimmed.as_bytes());
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(entry) if !entry.consumed && Instant::now() < entry.expires_at => {
                constant_time_eq(&entry.token_hash, &cand_hash)
            }
            _ => false,
        }
    }

    /// Atomically verify and consume the token on successful setup completion.
    pub fn consume(&self, candidate: &str) -> bool {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            return false;
        }
        let cand_hash = sha256_bytes(trimmed.as_bytes());
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.as_mut() {
            if !entry.consumed
                && Instant::now() < entry.expires_at
                && constant_time_eq(&entry.token_hash, &cand_hash)
            {
                entry.consumed = true;
                *self.sealed.lock().unwrap_or_else(|e| e.into_inner()) = true;
                return true;
            }
        }
        false
    }

    /// Permanently seal the guard (e.g. after CLI `bosc setup` completes).
    pub fn seal(&self) {
        *self.sealed.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.as_mut() {
            entry.consumed = true;
        }
    }

    /// Current token hash + absolute expiry Instant, if an unconsumed token is active.
    fn active_hash_and_expiry(&self) -> Option<([u8; 32], Instant)> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(entry) if !entry.consumed => Some((entry.token_hash, entry.expires_at)),
            _ => None,
        }
    }
}

/// Ensure claim columns exist on `_bos_sys_info` (idempotent; safe before kernel migration runs).
pub async fn ensure_setup_claim_columns(pool: &PgPool) -> Result<(), sqlx::Error> {
    let exists: bool = sqlx::query_scalar(
        "SELECT to_regclass('public.\"_bos_sys_info\"') IS NOT NULL",
    )
    .fetch_one(pool)
    .await
    .unwrap_or(false);
    if !exists {
        return Ok(());
    }
    sqlx::query(
        r#"ALTER TABLE IF EXISTS "_bos_sys_info" ADD COLUMN IF NOT EXISTS "setup_claimed_at" TIMESTAMPTZ"#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"ALTER TABLE IF EXISTS "_bos_sys_info" ADD COLUMN IF NOT EXISTS "setup_token_hash" CHAR(64)"#,
    )
    .execute(pool)
    .await?;
    sqlx::query(
        r#"ALTER TABLE IF EXISTS "_bos_sys_info" ADD COLUMN IF NOT EXISTS "setup_token_expires_at" TIMESTAMPTZ"#,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Persist the currently issued in-memory token hash into `_bos_sys_info`.
pub async fn persist_issued_token(
    pool: &PgPool,
    guard: &SetupTokenGuard,
    ttl: Duration,
) -> Result<(), sqlx::Error> {
    ensure_setup_claim_columns(pool).await?;
    let Some((hash, _expires_instant)) = guard.active_hash_and_expiry() else {
        return Ok(());
    };
    let hash_hex = hash_to_hex(&hash);
    let expires_at = chrono::Utc::now() + chrono::Duration::from_std(ttl).unwrap_or_else(|_| chrono::Duration::minutes(30));
    let updated = sqlx::query(
        r#"
        UPDATE "_bos_sys_info"
        SET "setup_token_hash" = $1,
            "setup_token_expires_at" = $2,
            "setup_claimed_at" = NULL
        WHERE "id" = 'core'
          AND "setup_claimed_at" IS NULL
        "#,
    )
    .bind(&hash_hex)
    .bind(expires_at)
    .execute(pool)
    .await?
    .rows_affected();
    if updated == 0 {
        // Row may be missing on a half-provisioned DB — insert is not safe here; soft-skip.
        tracing::debug!("setup token persist skipped: no unclaimed _bos_sys_info.core row");
    }
    Ok(())
}

/// Load durable claim / token state from DB into the in-memory guard.
pub async fn hydrate_from_db(pool: &PgPool, guard: &SetupTokenGuard) -> Result<(), sqlx::Error> {
    ensure_setup_claim_columns(pool).await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT to_regclass('public.\"_bos_sys_info\"') IS NOT NULL",
    )
    .fetch_one(pool)
    .await
    .unwrap_or(false);
    if !exists {
        return Ok(());
    }

    let row: Option<(Option<chrono::DateTime<chrono::Utc>>, Option<String>, Option<chrono::DateTime<chrono::Utc>>)> =
        sqlx::query_as(
            r#"
            SELECT "setup_claimed_at", "setup_token_hash", "setup_token_expires_at"
            FROM "_bos_sys_info"
            WHERE "id" = 'core'
            LIMIT 1
            "#,
        )
        .fetch_optional(pool)
        .await?;

    let Some((claimed_at, hash_hex, expires_at)) = row else {
        return Ok(());
    };

    if claimed_at.is_some() {
        guard.seal();
        return Ok(());
    }

    let Some(hash_hex) = hash_hex.filter(|s| !s.trim().is_empty()) else {
        return Ok(());
    };
    let Some(expires_at) = expires_at else {
        return Ok(());
    };
    if expires_at <= chrono::Utc::now() {
        return Ok(());
    }
    let Some(digest) = hex_to_hash(hash_hex.trim()) else {
        return Ok(());
    };
    let remaining = (expires_at - chrono::Utc::now())
        .to_std()
        .unwrap_or(Duration::from_secs(0));
    if remaining.is_zero() {
        return Ok(());
    }

    {
        let mut sealed_guard = guard.sealed.lock().unwrap_or_else(|e| e.into_inner());
        *sealed_guard = false;
    }
    {
        let mut state = guard.state.lock().unwrap_or_else(|e| e.into_inner());
        *state = Some(ActiveSetupToken {
            token_hash: digest,
            expires_at: Instant::now() + remaining,
            consumed: false,
        });
    }
    Ok(())
}

/// Mark setup claimed in DB and clear the durable token hash.
pub async fn persist_claim(pool: &PgPool) -> Result<(), sqlx::Error> {
    ensure_setup_claim_columns(pool).await?;
    sqlx::query(
        r#"
        UPDATE "_bos_sys_info"
        SET "setup_claimed_at" = NOW(),
            "setup_token_hash" = NULL,
            "setup_token_expires_at" = NULL
        WHERE "id" = 'core'
        "#,
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// True when `_bos_sys_info.setup_claimed_at` is set.
pub async fn is_claimed_in_db(pool: &PgPool) -> bool {
    let Ok(_) = ensure_setup_claim_columns(pool).await else {
        return false;
    };
    sqlx::query_scalar::<_, Option<chrono::DateTime<chrono::Utc>>>(
        r#"SELECT "setup_claimed_at" FROM "_bos_sys_info" WHERE "id" = 'core' LIMIT 1"#,
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .flatten()
    .is_some()
}

/// Build the first-run setup URL. Prefers `public_origin` (production/on-prem reverse proxy);
/// otherwise uses loopback so local/dev never advertise `0.0.0.0`.
pub fn setup_url(public_origin: Option<&str>, host: &str, port: u16, token: &str) -> String {
    if let Some(origin) = public_origin.map(str::trim).filter(|s| !s.is_empty()) {
        let base = origin.trim_end_matches('/');
        return format!("{base}/?setup_token={token}");
    }
    let display_host = match host.trim() {
        "" | "0.0.0.0" | "::" | "127.0.0.1" | "localhost" => "127.0.0.1",
        other => other,
    };
    format!("http://{display_host}:{port}/?setup_token={token}")
}

/// Print the one-time first-run setup URL banner to stdout.
pub fn print_setup_banner(
    public_origin: Option<&str>,
    host: &str,
    port: u16,
    token: &str,
    config_hint: &str,
) {
    let url = setup_url(public_origin, host, port, token);
    println!();
    println!("========================================================================");
    println!(" BOS FIRST-TIME SETUP REQUIRED (One-Time Owner Link · expires in 30m)");
    println!("------------------------------------------------------------------------");
    println!(" Open in browser (preferred — unlocks the wizard automatically):");
    println!("   {url}");
    println!();
    println!(" Or paste this token into the Setup Token field:");
    println!("   {token}");
    println!();
    println!(" Re-print / re-issue:");
    println!("   bosc setup-token --config {config_hint}");
    println!(" Headless CLI setup (no browser):");
    println!("   bosc setup --config {config_hint} --admin-password <strong-password>");
    println!("========================================================================");
    println!();
}

fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(input);
    let out = hasher.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

fn hash_to_hex(hash: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for b in hash {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn hex_to_hash(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        let byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        out[i] = byte;
    }
    Some(out)
}

fn constant_time_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn b64url_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((data.len() * 4 + 2) / 3);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{setup_url, SetupDenial, SetupTokenGuard};
    use std::time::Duration;

    #[test]
    fn unissued_guard_fails_closed() {
        let guard = SetupTokenGuard::new();
        assert!(guard.requires_token());
        assert!(!guard.verify("anything"));
        assert_eq!(guard.authorize(""), Err(SetupDenial::NotIssued));
        assert_eq!(
            guard.authorize("bos_setup_guess"),
            Err(SetupDenial::NotIssued)
        );
        guard.seal();
        assert_eq!(guard.authorize(""), Err(SetupDenial::Sealed));
    }

    #[test]
    fn setup_token_is_single_use_and_expires() {
        let guard = SetupTokenGuard::new();
        assert!(guard.requires_token());

        let tok = guard.issue(Duration::from_secs(60));
        assert_eq!(guard.authorize(&tok), Ok(()));
        assert_eq!(
            guard.authorize("bos_setup_wrong"),
            Err(SetupDenial::Invalid)
        );
        assert!(tok.starts_with("bos_setup_"));
        assert!(guard.requires_token());
        assert!(guard.verify(&tok));
        assert!(!guard.verify("bos_setup_wrong"));

        assert!(guard.consume(&tok));
        assert!(!guard.verify(&tok));
        assert!(!guard.consume(&tok));
        assert!(!guard.requires_token());

        let expired = guard.issue(Duration::from_millis(0));
        assert!(guard.requires_token());
        assert!(!guard.verify(&expired));
        assert!(!guard.consume(&expired));
    }

    #[test]
    fn setup_url_prefers_public_origin() {
        let url = setup_url(
            Some("https://erp.example.com/"),
            "0.0.0.0",
            3000,
            "bos_setup_abc",
        );
        assert_eq!(url, "https://erp.example.com/?setup_token=bos_setup_abc");
    }

    #[test]
    fn setup_url_falls_back_to_loopback() {
        let url = setup_url(None, "0.0.0.0", 3000, "bos_setup_abc");
        assert_eq!(url, "http://127.0.0.1:3000/?setup_token=bos_setup_abc");
    }
}
