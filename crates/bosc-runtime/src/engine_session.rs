use crate::{BosEngine, SessionContext};
use std::time::Duration;

impl BosEngine {
    pub fn register_emergency_session(&self, token: &str, roles: Vec<String>, ttl: Duration) {
        self.emergency_sessions
            .insert(token.to_string(), (ttl, roles));
    }

    /// Validate an emergency session token. Returns the assigned roles if still valid.
    pub fn validate_emergency_session(&self, token: &str) -> Option<Vec<String>> {
        self.emergency_sessions
            .get(token)
            .map(|(_ttl, roles)| roles)
    }

    /// Clear all active emergency sessions (e.g. when exiting maintenance mode).
    pub fn clear_emergency_sessions(&self) {
        self.emergency_sessions.invalidate_all();
    }

    /// Look up an active L1 cached session. Sub-microsecond W-TinyLFU hit with automatic TTL expiry.
    pub fn get_cached_session(&self, token: &str) -> Option<SessionContext> {
        self.session_cache.get(token).map(|(_ttl, ctx)| ctx)
    }

    /// Cache an active authenticated session context with a TTL (e.g. 300s).
    pub fn cache_session(&self, token: String, ctx: SessionContext, ttl_seconds: u64) {
        let ttl = Duration::from_secs(ttl_seconds);
        self.session_cache.insert(token, (ttl, ctx));
    }

    /// Invalidate a single cached session (e.g. on logout or revoke).
    pub fn invalidate_session_cache(&self, token: &str) {
        self.session_cache.invalidate(token);
        self.must_change_pwd_tokens.remove(token);
    }

    pub fn set_must_change_password_flag(&self, token: &str, required: bool) {
        if required {
            self.must_change_pwd_tokens.insert(token.to_string());
        } else {
            self.must_change_pwd_tokens.remove(token);
        }
    }

    pub fn is_password_change_required(&self, token: &str) -> bool {
        self.must_change_pwd_tokens.contains(token)
    }

    /// Drop this process's copy and tell other nodes to drop theirs.
    pub async fn publish_session_revocation(&self, token: &str) {
        self.invalidate_session_cache(token);
        let pool = self.get_owner_pool().await;
        if let Err(e) = sqlx::query("SELECT pg_notify('bos_session_channel', $1)")
            .bind(token)
            .execute(&pool)
            .await
        {
            tracing::warn!("session revocation notify failed: {e}");
        }
    }

    /// Clear entire in-memory session cache.
    pub fn clear_session_cache(&self) {
        self.session_cache.invalidate_all();
        self.must_change_pwd_tokens.clear();
    }

    /// Store a passkey challenge with a 60-second TTL (persisted in Postgres when connected, cached in Moka L1 RAM).
    pub async fn store_passkey_challenge(&self, challenge: String, username: String) {
        self.passkey_challenges
            .insert(challenge.clone(), username.clone());

        let pool = self.pool_fast();
        if let Err(e) = sqlx::query(
            r#"INSERT INTO "_bos_passkey_challenges" ("challenge", "username", "expires_at")
               VALUES ($1, $2, NOW() + INTERVAL '60 seconds')
               ON CONFLICT ("challenge") DO UPDATE SET "username" = EXCLUDED."username", "expires_at" = EXCLUDED."expires_at""#,
        )
        .bind(&challenge)
        .bind(&username)
        .execute(&pool)
        .await
        {
            tracing::debug!("Could not persist passkey challenge to DB: {e}");
        }
    }

    /// Consume a passkey challenge (returns username if valid, removes after single use; atomic multi-node).
    pub async fn consume_passkey_challenge(&self, challenge: &str) -> Option<String> {
        let pool = self.pool_fast();
        if let Ok(Some(row)) = sqlx::query_scalar::<_, Option<String>>(
            r#"DELETE FROM "_bos_passkey_challenges"
               WHERE "challenge" = $1 AND "expires_at" > NOW()
               RETURNING "username""#,
        )
        .bind(challenge)
        .fetch_optional(&pool)
        .await
        {
            self.passkey_challenges.invalidate(challenge);
            return Some(row.unwrap_or_default());
        }

        self.passkey_challenges.remove(challenge)
    }
}
