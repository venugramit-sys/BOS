//! `bosc watch` — poll package sources, check, non-destructive install.
use anyhow::{bail, Result};
use crate::package_cmd::{check_package_with_deps, compile_package_from_path};
use bosc_runtime::BosEngine;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub async fn run_watch(
    path: PathBuf,
    db: String,
    interval_ms: u64,
    once: bool,
) -> Result<()> {
    if db.trim().is_empty() {
        bail!("--db is required for bosc watch (non-destructive package install target)");
    }
    let pkg_dir = if path.is_dir() {
        path
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    println!(
        "Watching '{}' every {}ms → check → install (non-destructive) → {}",
        pkg_dir.display(),
        interval_ms,
        crate::redact::mask_db_url(&db)
    );
    println!("Press Ctrl+C to stop. Destructive schema sync is never passed.");

    let mut last_stamp: HashMap<PathBuf, SystemTime> = HashMap::new();
    let mut first = true;
    loop {
        let stamp = fingerprint_sources(&pkg_dir)?;
        let changed = first || stamp != last_stamp;
        if changed {
            first = false;
            last_stamp = stamp;
            match run_cycle(&pkg_dir, &db).await {
                Ok(()) => println!("✓ watch cycle ok"),
                Err(e) => eprintln!("✗ watch cycle failed: {e:#}"),
            }
            if once {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(interval_ms.max(200))).await;
    }
    Ok(())
}

fn fingerprint_sources(pkg_dir: &Path) -> Result<HashMap<PathBuf, SystemTime>> {
    let mut map = HashMap::new();
    let bos_json = pkg_dir.join("bos.json");
    if bos_json.exists() {
        if let Ok(meta) = fs::metadata(&bos_json) {
            if let Ok(m) = meta.modified() {
                map.insert(bos_json, m);
            }
        }
    }
    for path in crate::script_tools::collect_bos_files(&[pkg_dir.to_path_buf()]) {
        if let Ok(meta) = fs::metadata(&path) {
            if let Ok(m) = meta.modified() {
                map.insert(path, m);
            }
        }
    }
    if map.is_empty() {
        bail!("No .bos / bos.json files to watch under {}", pkg_dir.display());
    }
    Ok(map)
}

async fn run_cycle(pkg_dir: &Path, db: &str) -> Result<()> {
    let outcome = check_package_with_deps(pkg_dir)?;
    let errors: Vec<_> = outcome
        .pre_diagnostics
        .iter()
        .chain(outcome.model.diagnostics.iter())
        .filter(|d| d.severity.as_str() == "error")
        .collect();
    if !errors.is_empty() {
        for e in errors.iter().take(10) {
            eprintln!(
                "error[{}] {}:{}: {}",
                e.code,
                e.file.as_deref().unwrap_or("?"),
                e.line,
                e.message
            );
            if let Some(h) = &e.hint {
                eprintln!("   hint: {h}");
            }
        }
        bail!("{} error(s) — install skipped", errors.len());
    }

    let (bundle, _, _) = compile_package_from_path(pkg_dir, None, None, None, None)?;
    let engine = BosEngine::connect(db).await?;
    let sys_status = engine.get_system_status().await?;
    if !sys_status.is_provisioned {
        engine.provision_system(None).await?;
    }
    let res = engine.install_package(bundle, false).await?;
    println!(
        "Installed '{}' v{} ({} objects, allow_destructive=false)",
        res.package_id, res.version, res.objects_installed
    );
    Ok(())
}
