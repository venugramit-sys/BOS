//! `bosc events list` — discover `@businessEvent` publishers without reading every .bos file.
use anyhow::{bail, Context, Result};
use crate::package_cmd::check_package_with_deps;
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
struct EventRow {
    package: String,
    codeunit: String,
    method: String,
    params: Vec<(String, String)>,
    source: String,
}

/// List `@businessEvent` methods under a package directory (or workspace packages/).
pub fn list_events(path: &Path, package_filter: Option<&str>, json_out: bool) -> Result<()> {
    let roots = collect_package_roots(path)?;
    let mut rows: Vec<EventRow> = Vec::new();
    for root in roots {
        let outcome = match check_package_with_deps(&root) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("warning: skip {}: {e}", root.display());
                continue;
            }
        };
        if let Some(filt) = package_filter {
            if !outcome.pkg_id.eq_ignore_ascii_case(filt) {
                continue;
            }
        }
        for cu in &outcome.model.codeunits {
            for m in &cu.methods {
                let is_biz = m.annotations.iter().any(|a| {
                    let t = a.trim().trim_start_matches('@');
                    t.eq_ignore_ascii_case("businessEvent")
                        || t.to_ascii_lowercase().starts_with("businessevent")
                });
                if !is_biz {
                    continue;
                }
                rows.push(EventRow {
                    package: outcome.pkg_id.clone(),
                    codeunit: cu.name.clone(),
                    method: m.name.clone(),
                    params: m.params.clone(),
                    source: m
                        .source_file
                        .clone()
                        .unwrap_or_else(|| root.display().to_string()),
                });
            }
        }
    }

    if json_out {
        let arr: Vec<_> = rows
            .iter()
            .map(|r| {
                json!({
                    "package": r.package,
                    "publisher": r.codeunit,
                    "event": r.method,
                    "params": r.params.iter().map(|(n, t)| json!({"name": n, "type": t})).collect::<Vec<_>>(),
                    "source": r.source,
                    "kind": "businessEvent",
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&arr)?);
    } else {
        println!(
            "Business events ({}): package | publisher.codeunit | event | params",
            rows.len()
        );
        for r in &rows {
            let params = r
                .params
                .iter()
                .map(|(n, t)| format!("{n}: {t}"))
                .collect::<Vec<_>>()
                .join(", ");
            println!(
                "  {} | {}.{} | ({})",
                r.package, r.codeunit, r.method, params
            );
        }
        if rows.is_empty() {
            println!("  (none found — ensure path contains packages with @businessEvent methods)");
        }
    }
    Ok(())
}

fn collect_package_roots(path: &Path) -> Result<Vec<PathBuf>> {
    if !path.exists() {
        bail!("path not found: {}", path.display());
    }
    if path.is_file() {
        return Ok(vec![path
            .parent()
            .unwrap_or(path)
            .to_path_buf()]);
    }
    let bos_json = path.join("bos.json");
    if bos_json.exists() {
        return Ok(vec![path.to_path_buf()]);
    }
    // Workspace: scan immediate child dirs with bos.json
    let mut roots = Vec::new();
    for entry in fs_read_dir(path)? {
        let p = entry?;
        if p.file_type()?.is_dir() && p.path().join("bos.json").exists() {
            roots.push(p.path());
        }
    }
    if roots.is_empty() {
        // Also try packages/ under path
        let packages = path.join("packages");
        if packages.is_dir() {
            for entry in fs_read_dir(&packages)? {
                let p = entry?;
                if p.file_type()?.is_dir() && p.path().join("bos.json").exists() {
                    let name = p.file_name().to_string_lossy().to_string();
                    if name.starts_with('_') {
                        continue;
                    }
                    roots.push(p.path());
                }
            }
        }
    }
    if roots.is_empty() {
        bail!(
            "no package directories with bos.json under {}",
            path.display()
        );
    }
    Ok(roots)
}

fn fs_read_dir(path: &Path) -> Result<std::fs::ReadDir> {
    std::fs::read_dir(path).with_context(|| format!("read dir {}", path.display()))
}
