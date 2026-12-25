use argon2::{
    Algorithm, Argon2, Params, PasswordHash, PasswordHasher, PasswordVerifier, Version,
    password_hash::SaltString,
};
use p256::elliptic_curve::rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum PasswordHashError {
    #[error("password hashing failed: {0}")]
    Hash(String),
}

/// Securely hash plain-text password using standard Blowfish bcrypt (cost: 10, memory: 4 KB)
pub const BCRYPT_BALANCED_COST: u32 = 10;

pub fn try_hash_password_bcrypt(plain: &str) -> Result<String, PasswordHashError> {
    bcrypt::hash(plain, BCRYPT_BALANCED_COST).map_err(|e| PasswordHashError::Hash(e.to_string()))
}

/// Infallible wrapper kept for existing callers; prefer `try_hash_password_bcrypt`.
pub fn hash_password_bcrypt(plain: &str) -> String {
    try_hash_password_bcrypt(plain).unwrap_or_else(|e| panic!("{e}"))
}

fn os_random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

/// Deterministic 64-character lowercase SHA-256 hex digest of an arbitrary string (e.g. session tokens).
pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    format!("{:x}", digest)
}

/// Deterministic 64-character lowercase SHA-256 hex digest of a JSON value for
/// cross-process and cross-platform metadata checksum stability (`_bos_meta_objects.checksum`).
pub fn json_sha256_checksum(value: &serde_json::Value) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let digest = Sha256::digest(&bytes);
    format!("{:x}", digest)
}

pub fn hash_password_sha256(plain: &str) -> String {
    let salt: String = os_random_bytes::<8>().iter().map(|b| format!("{b:02x}")).collect();
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(plain.as_bytes());
    let hex_hash = format!("{:x}", hasher.finalize());
    format!("$sha256${}${}", salt, hex_hash)
}

/// Primary password hashing function: OWASP/NIST-recommended Argon2id (m=19456 KiB, t=2, p=1).
pub fn hash_password(plain: &str) -> String {
    hash_password_argon2(plain)
}

/// Fallible primary hash (Argon2id).
pub fn try_hash_password(plain: &str) -> Result<String, PasswordHashError> {
    try_hash_password_argon2(plain)
}

/// Hash plain-text password using Argon2id (m=19456 KiB, t=2, p=1, 16-byte OsRng salt).
pub fn try_hash_password_argon2(plain: &str) -> Result<String, PasswordHashError> {
    let salt = SaltString::encode_b64(&os_random_bytes::<16>())
        .map_err(|e| PasswordHashError::Hash(format!("salt encoding: {e}")))?;
    let params = Params::new(19_456, 2, 1, None)
        .map_err(|e| PasswordHashError::Hash(format!("argon2 params: {e}")))?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(plain.as_bytes(), &salt)
        .map(|ph| ph.to_string())
        .map_err(|e| PasswordHashError::Hash(e.to_string()))
}

/// Infallible wrapper kept for existing callers; prefer `try_hash_password_argon2`.
pub fn hash_password_argon2(plain: &str) -> String {
    try_hash_password_argon2(plain).unwrap_or_else(|e| panic!("{e}"))
}

/// Returns true when a stored password hash uses a legacy algorithm (e.g. bcrypt or salted SHA-256)
/// and should be transparently upgraded to Argon2id upon next successful verification.
pub fn password_needs_rehash(stored_hash: &str) -> bool {
    !stored_hash.starts_with("$argon2id$")
}

/// Verify plain-text password against stored hash (supporting Argon2id, Blowfish $2a$/$2b$/$2y$, and $sha256$).
pub fn verify_password(plain: &str, stored_hash: &str) -> bool {
    // 1. Argon2id / Argon2 PHC hash verification
    if stored_hash.starts_with("$argon2") {
        let Ok(parsed) = PasswordHash::new(stored_hash) else {
            return false;
        };
        return Argon2::default()
            .verify_password(plain.as_bytes(), &parsed)
            .is_ok();
    }

    // 2. Standard Blowfish bcrypt hash verification ($2a$, $2b$, $2y$)
    if stored_hash.starts_with("$2a$") || stored_hash.starts_with("$2b$") || stored_hash.starts_with("$2y$") {
        return bcrypt::verify(plain, stored_hash).unwrap_or(false);
    }

    // 3. Salted SHA-256 verification ($sha256$salt$hash)
    let parts: Vec<&str> = stored_hash.split('$').collect();
    match parts.as_slice() {
        ["", "sha256", salt, expected_hex] => {
            let mut hasher = Sha256::new();
            hasher.update(salt.as_bytes());
            hasher.update(plain.as_bytes());
            let hex_hash = format!("{:x}", hasher.finalize());
            if hex_hash.len() != expected_hex.len() {
                return false;
            }
            let mut diff = 0u8;
            for (a, b) in hex_hash.bytes().zip(expected_hex.bytes()) {
                diff |= a ^ b;
            }
            diff == 0
        }
        _ => false,
    }
}

/// Transparently calculate password hash if client sends plain password ("password", "plainPassword", "plain_password")

pub fn preprocess_password_fields(data: &mut serde_json::Value) {
    if let Some(obj) = data.as_object_mut() {
        let plain_pwd = obj
            .get("password")
            .or_else(|| obj.get("plainPassword"))
            .or_else(|| obj.get("plain_password"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        if let Some(pwd) = plain_pwd {
            if !pwd.trim().is_empty() {
                let Ok(computed_hash) = try_hash_password(&pwd) else {
                    obj.remove("password");
                    obj.remove("plainPassword");
                    obj.remove("plain_password");
                    return;
                };

                // Set both snake_case and camelCase so triggers and SQL statements resolve seamlessly

                obj.insert(
                    "password_hash".to_string(),
                    serde_json::json!(computed_hash),
                );

                obj.insert("passwordHash".to_string(), serde_json::json!(computed_hash));
            }

            obj.remove("password");

            obj.remove("plainPassword");

            obj.remove("plain_password");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argon2id_hash_verify_and_rehash_policy() {
        let hash = hash_password_argon2("Correct-Horse-Battery-99!");
        assert!(hash.starts_with("$argon2id$"), "expected Argon2id PHC string, got {hash}");
        assert!(verify_password("Correct-Horse-Battery-99!", &hash));
        assert!(!verify_password("Wrong-Password-1!", &hash));
        assert!(!password_needs_rehash(&hash));

        // Legacy bcrypt & SHA-256 hashes must trigger transparent rehash
        assert!(password_needs_rehash("$2b$12$abcdefghijklmnopqrstuuABCDEFGHIJKLMNOPQRSTUVWXYZ01234"));
        assert!(password_needs_rehash("sha256:0123456789abcdef"));

        // SHA-256 session/recovery token helper produces deterministic 64-char lowercase hex
        let digest = sha256_hex("bos_sess_sample_token");
        assert_eq!(digest.len(), 64);
        assert_eq!(digest, sha256_hex("bos_sess_sample_token"));
        assert_ne!(digest, sha256_hex("bos_sess_other_token"));
    }
}

