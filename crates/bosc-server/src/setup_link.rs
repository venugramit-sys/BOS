//! First-run setup link handling: the one-time URL is written to an owner-only file and
//! only that file's path is logged, so the token never reaches stdout or log shipping.

use std::fs;
use std::io::Write;
use std::path::Path;

pub fn setup_url(public_origin: Option<&str>, host: &str, port: u16, token: &str) -> String {
    let origin = match public_origin {
        Some(origin) if !origin.is_empty() => origin.to_string(),
        _ => {
            let display_host = match host.trim() {
                "" | "0.0.0.0" | "::" | "127.0.0.1" => "localhost",
                other => other,
            };
            format!("http://{display_host}:{port}")
        }
    };
    format!("{origin}/?setup_token={token}")
}

/// Replaces `path` with a new file readable and writable only by the current user
/// (mode 0600 on Unix; on Windows the file inherits the parent directory ACL).
pub fn write_secret_file(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    remove_if_exists(path)?;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

pub fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_url_prefers_public_origin_and_hides_wildcard_bind() {
        assert_eq!(
            setup_url(Some("https://erp.example.in"), "0.0.0.0", 3000, "tok"),
            "https://erp.example.in/?setup_token=tok"
        );
        assert_eq!(setup_url(None, "0.0.0.0", 3000, "tok"), "http://localhost:3000/?setup_token=tok");
    }

    #[test]
    fn secret_file_is_replaced_and_owner_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("setup-url.txt");
        write_secret_file(&path, "first\n").expect("first write");
        write_secret_file(&path, "second\n").expect("overwrite");
        assert_eq!(fs::read_to_string(&path).expect("read"), "second\n");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "setup link file must be 0600, got {mode:o}");
        }

        remove_if_exists(&path).expect("remove");
        remove_if_exists(&path).expect("idempotent remove");
        assert!(!path.exists());
    }
}
