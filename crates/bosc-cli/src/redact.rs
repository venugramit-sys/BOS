//! Credential redaction for anything the CLI prints.

const MASK: &str = "****";

fn mask_password_params(input: &str, separator: char) -> String {
    input
        .split(separator)
        .map(|pair| match pair.split_once('=') {
            Some((key, _)) if key.trim().eq_ignore_ascii_case("password") => {
                format!("{key}={MASK}")
            }
            _ => pair.to_string(),
        })
        .collect::<Vec<_>>()
        .join(&separator.to_string())
}

/// Masks the password in `scheme://user:pass@host/db?password=..` URLs and in
/// `host=.. password=..` key/value connection strings. The user name is kept.
pub(crate) fn mask_db_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        if url.contains('=') {
            return mask_password_params(url, ' ');
        }
        return url.to_string();
    };
    let scheme = &url[..scheme_end];
    let after_scheme = &url[scheme_end + 3..];
    let authority_end = after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    let rest = &after_scheme[authority_end..];

    let masked_authority = match authority.rfind('@') {
        Some(at) => {
            let user_info = &authority[..at];
            let host = &authority[at + 1..];
            match user_info.split_once(':') {
                Some((user, _)) => format!("{user}:{MASK}@{host}"),
                None => authority.to_string(),
            }
        }
        None => authority.to_string(),
    };

    let masked_rest = match rest.split_once('?') {
        Some((path, query)) => {
            let (query, fragment) = match query.split_once('#') {
                Some((q, f)) => (q, Some(f)),
                None => (query, None),
            };
            let mut out = format!("{path}?{}", mask_password_params(query, '&'));
            if let Some(f) = fragment {
                out.push('#');
                out.push_str(f);
            }
            out
        }
        None => rest.to_string(),
    };
    format!("{scheme}://{masked_authority}{masked_rest}")
}

/// Splits the password out of a URL so child processes (pg_restore, psql) receive it via
/// `PGPASSWORD` instead of argv, where it would be visible in the process list.
pub(crate) fn split_password(url: &str) -> (String, Option<String>) {
    let Some(scheme_end) = url.find("://") else {
        return (url.to_string(), None);
    };
    let after_scheme = &url[scheme_end + 3..];
    let authority_end = after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    let Some(at) = authority.rfind('@') else {
        return (url.to_string(), None);
    };
    let user_info = &authority[..at];
    let Some((user, password)) = user_info.split_once(':') else {
        return (url.to_string(), None);
    };
    let stripped = format!(
        "{}://{}@{}{}",
        &url[..scheme_end],
        user,
        &authority[at + 1..],
        &after_scheme[authority_end..]
    );
    (stripped, Some(percent_decode(password)))
}

fn hex_value(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_passwords_including_at_signs_and_query_params() {
        assert_eq!(
            mask_db_url("postgres://admin:secret@localhost:5432/bos"),
            "postgres://admin:****@localhost:5432/bos"
        );
        assert_eq!(
            mask_db_url("postgres://app:p@ss@w0rd@db:5432/bos?sslmode=require&password=x#frag"),
            "postgres://app:****@db:5432/bos?sslmode=require&password=****#frag"
        );
        assert_eq!(mask_db_url("postgres://app@db/bos"), "postgres://app@db/bos");
        assert_eq!(
            mask_db_url("host=db user=app password=hunter2 dbname=bos"),
            "host=db user=app password=**** dbname=bos"
        );
        assert_eq!(mask_db_url("sqlite://local.db"), "sqlite://local.db");
        assert!(!mask_db_url("postgres://u:topsecret@h/d").contains("topsecret"));
    }

    #[test]
    fn split_password_removes_secret_from_url() {
        let (url, pw) = split_password("postgres://owner:p%40ss@db:5432/bos_restore?sslmode=require");
        assert_eq!(url, "postgres://owner@db:5432/bos_restore?sslmode=require");
        assert_eq!(pw.as_deref(), Some("p@ss"));
        let (url, pw) = split_password("postgres://owner@db/bos");
        assert_eq!(url, "postgres://owner@db/bos");
        assert!(pw.is_none());
    }
}
