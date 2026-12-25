//! PackCop lite — package-level gates for developability Milestone 7.
use anyhow::{bail, Context, Result};
use bosc_ir::{CompilerDiagnosticIR, DiagnosticSeverity, ModelIR, PackageBundleIR, TableTypeIR};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub const PACK_MISSING_SETUP: &str = "PACK001";
pub const PACK_CORE_PATH_EDIT: &str = "PACK002";
pub const PACK_MONEY_FLOAT: &str = "PACK003";

/// Append PackCop lite diagnostics for an installable package check.
pub fn apply_packcop_lite(
    pkg_id: &str,
    checked_files: &[std::path::PathBuf],
    model: &ModelIR,
    pre_diagnostics: &mut Vec<CompilerDiagnosticIR>,
) {
    let is_core = pkg_id.eq_ignore_ascii_case("bos.core");
    let only_extensions = model.tables.is_empty()
        && (!model.table_extensions.is_empty()
            || !model.page_extensions.is_empty()
            || !model.enum_extensions.is_empty()
            || !model.table_logic_extensions.is_empty()
            || !model.report_extensions.is_empty()
            || !model.state_machine_extensions.is_empty());

    if !is_core && !only_extensions {
        let has_setup = model
            .tables
            .iter()
            .any(|t| t.table_type == TableTypeIR::Setup);
        if !has_setup {
            // Warning by default so fixture packs (test.*, bos.proof) keep compiling;
            // `bosc check --deny-warnings` / CI PackCop gates escalate to failure.
            pre_diagnostics.push(CompilerDiagnosticIR {
                severity: DiagnosticSeverity::Warning,
                code: PACK_MISSING_SETUP.to_string(),
                message: format!(
                    "PackCop: package '{}' has no Setup table (tableType = Setup). Every installable module needs a Setup singleton.",
                    pkg_id
                ),
                file: None,
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 1,
                hint: Some(
                    "Add `table <Module>Setup { tableType = Setup; … primaryKey(primaryKeyCode); }` and a SetupCard, or use `bosc package new`. Fail CI with `bosc check --deny-warnings`."
                        .to_string(),
                ),
            });
        }
    }

    if !is_core {
        for path in checked_files {
            if path_is_under_bos_core(path) {
                pre_diagnostics.push(CompilerDiagnosticIR {
                    severity: DiagnosticSeverity::Error,
                    code: PACK_CORE_PATH_EDIT.to_string(),
                    message: format!(
                        "PackCop: package '{}' must not author files under packages/bos.core (found {}).",
                        pkg_id,
                        path.display()
                    ),
                    file: Some(path.to_string_lossy().replace('\\', "/")),
                    line: 1,
                    column: 1,
                    end_line: 1,
                    end_column: 1,
                    hint: Some(
                        "Put customizations in your own package directory and use tableextension/pageextension instead of editing bos.core."
                            .to_string(),
                    ),
                });
            }
        }
    }

    for path in checked_files {
        if let Ok(src) = std::fs::read_to_string(path) {
            scan_money_float_risks(path, &src, pre_diagnostics);
        }
    }
}

fn path_is_under_bos_core(path: &Path) -> bool {
    let norm = path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    norm.contains("/bos.core/") || norm.ends_with("/bos.core")
}

/// `bosc package check` — PackCop + optional marketplace metadata + upgrade baseline.
pub fn run_package_check(
    path: &Path,
    marketplace: bool,
    baseline: Option<&Path>,
    allow_drop: &[String],
    deny_warnings: bool,
) -> Result<()> {
    let allow: HashSet<String> = allow_drop.iter().map(|s| s.to_string()).collect();
    let mut errors = 0usize;
    let mut warnings = 0usize;

    if path.is_dir() || path.extension().and_then(|s| s.to_str()) == Some("bos") {
        let outcome = crate::package_cmd::check_package_with_deps(path)?;
        for d in outcome
            .pre_diagnostics
            .iter()
            .chain(outcome.model.diagnostics.iter())
        {
            let sev = d.severity.as_str();
            if sev == "error" {
                errors += 1;
                eprintln!("error[{}] {}", d.code, d.message);
            } else if sev == "warning" {
                warnings += 1;
                eprintln!("warning[{}] {}", d.code, d.message);
            }
            if let Some(h) = &d.hint {
                eprintln!("   hint: {h}");
            }
        }
        if marketplace {
            marketplace_manifest_check(path, &outcome.pkg_id, &mut errors, &mut warnings)?;
        }
        if let Some(base) = baseline {
            upgrade_baseline_check(path, base, &outcome.model, &allow, &mut errors)?;
        }
        // onUpgrade stub presence for vertical packs with tables
        if !outcome.model.tables.is_empty() {
            let has_upgrade = outcome.model.codeunits.iter().any(|c| {
                c.name.to_ascii_lowercase().contains("upgrade")
                    || c.methods.iter().any(|m| m.name == "onUpgrade")
            });
            if !has_upgrade {
                warnings += 1;
                eprintln!(
                    "warning[PACK004] PackCop: no onUpgrade procedure found — add codeunit *Upgrade {{ procedure onUpgrade(...) }} for 1.0→1.1."
                );
                eprintln!("   hint: `bosc package new --template vertical` emits an upgrade stub.");
            }
        }
    } else if path.extension().and_then(|s| s.to_str()) == Some("bospkg") {
        let file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
        let bundle: PackageBundleIR = serde_json::from_reader(std::io::BufReader::new(file))?;
        if marketplace {
            marketplace_bundle_check(&bundle, &mut errors, &mut warnings);
        }
        if let Some(base) = baseline {
            let prior = fs::File::open(base).with_context(|| format!("open baseline {}", base.display()))?;
            let prior_bundle: PackageBundleIR =
                serde_json::from_reader(std::io::BufReader::new(prior))?;
            compare_bundle_tables(&prior_bundle, &bundle, &allow, &mut errors);
        }
    } else {
        bail!("package check expects a package directory, .bos file, or .bospkg");
    }

    println!(
        "Package check: {} error(s), {} warning(s). marketplace={} baseline={}",
        errors,
        warnings,
        marketplace,
        baseline.is_some()
    );
    if errors > 0 || (deny_warnings && warnings > 0) {
        bail!(
            "Package check failed with {} error(s) and {} warning(s).",
            errors,
            warnings
        );
    }
    Ok(())
}

fn marketplace_manifest_check(
    path: &Path,
    pkg_id: &str,
    errors: &mut usize,
    warnings: &mut usize,
) -> Result<()> {
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent().unwrap_or(path).to_path_buf()
    };
    let manifest_path = dir.join("bos.json");
    if !manifest_path.exists() {
        *errors += 1;
        eprintln!("error[MKT001] Marketplace check: missing bos.json for '{pkg_id}'");
        return Ok(());
    }
    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(&manifest_path)?)?;
    for field in ["package_id", "name", "version", "publisher"] {
        if json.get(field).and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            *errors += 1;
            eprintln!("error[MKT001] Marketplace check: bos.json missing required field '{field}'");
        }
    }
    if json.get("dependencies").and_then(|v| v.as_array()).is_none() {
        *warnings += 1;
        eprintln!("warning[MKT002] Marketplace check: bos.json should declare dependencies (array, may be empty).");
    }
    let sibling_pkg = dir.join(format!("{}.bospkg", pkg_id));
    let sibling_alt = dir.join(format!("{}.bospkg", pkg_id.replace('.', "_")));
    let signed_sibling = [&sibling_pkg, &sibling_alt].iter().any(|p| {
        if !p.exists() {
            return false;
        }
        fs::File::open(p)
            .ok()
            .and_then(|f| serde_json::from_reader::<_, PackageBundleIR>(std::io::BufReader::new(f)).ok())
            .map(|b| b.signature.is_some() && b.public_key.is_some())
            .unwrap_or(false)
    });
    if json.get("signature").is_none()
        && json.get("attestation").is_none()
        && !signed_sibling
    {
        *warnings += 1;
        eprintln!("warning[MKT003] Marketplace check: no signature/attestation — run `bosc package sign <file.bospkg> --key-hex …` then re-check.");
    } else if signed_sibling {
        eprintln!("info[MKT003] Marketplace check: signed .bospkg sibling found (attestation OK).");
    }
    Ok(())
}

fn marketplace_bundle_check(bundle: &PackageBundleIR, errors: &mut usize, warnings: &mut usize) {
    let m = &bundle.manifest;
    if m.package_id.is_empty() || m.version.is_empty() || m.publisher.is_empty() {
        *errors += 1;
        eprintln!("error[MKT001] Marketplace check: bundle manifest missing id/version/publisher");
    }
    if bundle.signature.is_none() {
        *warnings += 1;
        eprintln!("warning[MKT003] Marketplace check: bundle has no detached signature");
    }
}

fn upgrade_baseline_check(
    path: &Path,
    baseline: &Path,
    model: &ModelIR,
    allow_drop: &HashSet<String>,
    errors: &mut usize,
) -> Result<()> {
    let file = fs::File::open(baseline).with_context(|| format!("open baseline {}", baseline.display()))?;
    let prior: PackageBundleIR = serde_json::from_reader(std::io::BufReader::new(file))?;
    let current_tables: HashSet<String> = model.tables.iter().map(|t| t.name.clone()).collect();
    let prior_tables = prior_table_names(&prior);
    for dropped in prior_tables.difference(&current_tables) {
        if allow_drop.contains(dropped) {
            eprintln!(
                "info[PACK005] Upgrade PackCop: table '{}' drop allowed via --allow-drop",
                dropped
            );
            continue;
        }
        *errors += 1;
        eprintln!(
            "error[PACK005] Upgrade PackCop: table '{}' present in baseline {} but missing from {} — breaking drop blocked.",
            dropped,
            baseline.display(),
            path.display()
        );
        eprintln!("   hint: Keep the table, or pass --allow-drop {} after an onUpgrade migration.", dropped);
    }
    // PACK006 — AS0001/AS0068 analogue: published tableextension delete or retarget.
    let prior_exts = prior_table_extensions(&prior);
    let current_exts: std::collections::HashMap<String, String> = model
        .table_extensions
        .iter()
        .map(|e| (e.name.clone(), e.target_table.clone()))
        .collect();
    for (name, prior_target) in &prior_exts {
        match current_exts.get(name) {
            None => {
                *errors += 1;
                eprintln!(
                    "error[PACK006] Upgrade PackCop: tableextension '{}' deleted vs baseline {} — breaking remove blocked (AS0001 analogue).",
                    name,
                    baseline.display()
                );
                eprintln!(
                    "   hint: Keep the extension object, or ship a new versioned extension that does not delete published targets."
                );
            }
            Some(cur) if cur != prior_target => {
                *errors += 1;
                eprintln!(
                    "error[PACK006] Upgrade PackCop: tableextension '{}' retargeted {} → {} vs baseline — blocked (AS0068 analogue).",
                    name, prior_target, cur
                );
                eprintln!(
                    "   hint: Do not change `extends` on a published tableextension; add a new extension instead."
                );
            }
            Some(_) => {}
        }
    }
    // PACK007 — AS0019/AS0025 analogue: published @businessEvent must not lose annotation or change params.
    compare_business_events(
        &prior_business_events(&prior),
        &current_business_events(model),
        Some(baseline),
        None,
        errors,
    );
    Ok(())
}

fn compare_bundle_tables(
    prior: &PackageBundleIR,
    next: &PackageBundleIR,
    allow_drop: &HashSet<String>,
    errors: &mut usize,
) {
    let prior_tables = prior_table_names(prior);
    let next_tables = prior_table_names(next);
    for dropped in prior_tables.difference(&next_tables) {
        if allow_drop.contains(dropped) {
            eprintln!(
                "info[PACK005] Upgrade PackCop: table '{}' drop allowed via --allow-drop",
                dropped
            );
            continue;
        }
        *errors += 1;
        eprintln!(
            "error[PACK005] Upgrade PackCop: table '{}' dropped between {} → {}.",
            dropped, prior.manifest.version, next.manifest.version
        );
    }
    let prior_exts = prior_table_extensions(prior);
    let next_exts = prior_table_extensions(next);
    for (name, prior_target) in &prior_exts {
        match next_exts.get(name) {
            None => {
                *errors += 1;
                eprintln!(
                    "error[PACK006] Upgrade PackCop: tableextension '{}' deleted between {} → {}.",
                    name, prior.manifest.version, next.manifest.version
                );
            }
            Some(cur) if cur != prior_target => {
                *errors += 1;
                eprintln!(
                    "error[PACK006] Upgrade PackCop: tableextension '{}' retargeted {} → {} between versions.",
                    name, prior_target, cur
                );
            }
            Some(_) => {}
        }
    }
    compare_business_events(
        &prior_business_events(prior),
        &prior_business_events(next),
        None,
        Some((&prior.manifest.version, &next.manifest.version)),
        errors,
    );
}

/// Sign a `.bospkg` with ed25519; embeds signature + public_key on the bundle.
pub fn sign_bospkg(
    path: &Path,
    key_hex: Option<&str>,
    key_file: Option<&Path>,
    output: Option<&Path>,
) -> Result<()> {
    let key_material = if let Some(hex) = key_hex {
        hex.trim().to_string()
    } else if let Some(file) = key_file {
        let raw = fs::read(file).with_context(|| format!("read key {}", file.display()))?;
        if raw.len() == 32 {
            bosc_ir::bytes_to_hex(&raw)
        } else {
            String::from_utf8_lossy(&raw).trim().to_string()
        }
    } else if let Ok(env_hex) = std::env::var("BOS_PACKAGE_SIGNING_KEY") {
        env_hex.trim().to_string()
    } else {
        bail!("Provide --key-hex, --key-file, or BOS_PACKAGE_SIGNING_KEY");
    };
    let key_bytes = bosc_ir::hex_to_bytes(&key_material)
        .context("signing key must be hex-encoded 32 bytes")?;
    if key_bytes.len() != 32 {
        bail!("ed25519 seed must be 32 bytes, got {}", key_bytes.len());
    }
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&key_bytes);
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&seed);

    let file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut bundle: PackageBundleIR =
        serde_json::from_reader(std::io::BufReader::new(file))?;
    if bundle.checksum.is_empty() {
        // Ensure checksum exists before sign (PackageBundleIR::sign uses signing_payload).
        let tmp = serde_json::to_vec(&bundle.manifest)?;
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(&tmp);
        bundle.checksum = bosc_ir::bytes_to_hex(&hasher.finalize());
    }
    bundle.sign(&signing_key);
    let out = output.unwrap_or(path);
    let out_file = fs::File::create(out).with_context(|| format!("create {}", out.display()))?;
    serde_json::to_writer_pretty(std::io::BufWriter::new(out_file), &bundle)?;
    println!(
        "✓ Signed {} → {} (signature present, public_key embedded)",
        path.display(),
        out.display()
    );
    // Marketplace attestation slot for authors who keep a side-car bos.json
    Ok(())
}

fn prior_table_names(bundle: &PackageBundleIR) -> HashSet<String> {
    let mut set = HashSet::new();
    for obj in &bundle.objects {
        if let Some(ot) = obj.get("object_type").and_then(|v| v.as_str()) {
            if ot.eq_ignore_ascii_case("table") {
                if let Some(name) = obj.get("name").and_then(|v| v.as_str()) {
                    set.insert(name.to_string());
                }
            }
        }
    }
    set
}

/// Map of tableextension name → `extends` / target_table from a published bundle.
fn prior_table_extensions(bundle: &PackageBundleIR) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for obj in &bundle.objects {
        let ot = obj
            .get("object_type")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !ot.eq_ignore_ascii_case("tableextension") {
            continue;
        }
        let def = obj.get("definition").unwrap_or(obj);
        let name = def
            .get("name")
            .or_else(|| obj.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let target = def
            .get("target_table")
            .or_else(|| def.get("extends"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !name.is_empty() && !target.is_empty() {
            map.insert(name.to_string(), target.to_string());
        }
    }
    map
}

fn is_business_event_annotation(ann: &str) -> bool {
    let t = ann.trim().trim_start_matches('@');
    t.eq_ignore_ascii_case("businessEvent")
        || t.to_ascii_lowercase().starts_with("businessevent")
}

fn param_sig(params: &[(String, String)]) -> String {
    params
        .iter()
        .map(|(n, t)| format!("{}:{}", n.to_ascii_lowercase(), t.to_ascii_lowercase()))
        .collect::<Vec<_>>()
        .join(",")
}

/// Key = "Codeunit.method" → param signature string for published @businessEvent methods.
fn current_business_events(model: &ModelIR) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for cu in &model.codeunits {
        for m in &cu.methods {
            if !m.annotations.iter().any(|a| is_business_event_annotation(a)) {
                continue;
            }
            let key = format!("{}.{}", cu.name, m.name);
            map.insert(key, param_sig(&m.params));
        }
    }
    map
}

fn prior_business_events(bundle: &PackageBundleIR) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for obj in &bundle.objects {
        let ot = obj
            .get("object_type")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !ot.eq_ignore_ascii_case("codeunit") {
            continue;
        }
        let def = obj.get("definition").unwrap_or(obj);
        let Ok(cu) = serde_json::from_value::<bosc_ir::CodeunitIR>(def.clone()) else {
            continue;
        };
        for m in &cu.methods {
            if !m.annotations.iter().any(|a| is_business_event_annotation(a)) {
                continue;
            }
            let key = format!("{}.{}", cu.name, m.name);
            map.insert(key, param_sig(&m.params));
        }
    }
    map
}

fn compare_business_events(
    prior: &std::collections::HashMap<String, String>,
    current: &std::collections::HashMap<String, String>,
    baseline_path: Option<&Path>,
    versions: Option<(&str, &str)>,
    errors: &mut usize,
) {
    for (key, prior_sig) in prior {
        match current.get(key) {
            None => {
                *errors += 1;
                match (baseline_path, versions) {
                    (Some(base), _) => eprintln!(
                        "error[PACK007] Upgrade PackCop: @businessEvent '{key}' removed vs baseline {} — blocked (AS0019 analogue).",
                        base.display()
                    ),
                    (_, Some((from, to))) => eprintln!(
                        "error[PACK007] Upgrade PackCop: @businessEvent '{key}' removed between {from} → {to}."
                    ),
                    _ => eprintln!(
                        "error[PACK007] Upgrade PackCop: @businessEvent '{key}' removed from published surface."
                    ),
                }
                eprintln!(
                    "   hint: Keep the event method and @businessEvent annotation; add a new event instead of deleting."
                );
            }
            Some(cur) if cur != prior_sig => {
                *errors += 1;
                eprintln!(
                    "error[PACK007] Upgrade PackCop: @businessEvent '{key}' parameter signature changed '{prior_sig}' → '{cur}' — blocked (AS0025 analogue)."
                );
                eprintln!(
                    "   hint: Do not rename/reorder/remove published event parameters; introduce a new event version."
                );
            }
            Some(_) => {}
        }
    }
}

fn scan_money_float_risks(
    path: &Path,
    source: &str,
    diags: &mut Vec<CompilerDiagnosticIR>,
) {
    let file = path.to_string_lossy().replace('\\', "/");
    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        let moneyish = lower.contains("amount")
            || lower.contains("price")
            || lower.contains("cost")
            || lower.contains("total")
            || lower.contains("qty")
            || lower.contains("quantity");
        if moneyish && (trimmed.contains(": number") || trimmed.contains(": Number")) {
            diags.push(CompilerDiagnosticIR {
                severity: DiagnosticSeverity::Warning,
                code: PACK_MONEY_FLOAT.to_string(),
                message: "PackCop: money/quantity field appears typed as `number` (IEEE float). Use `Decimal` + `ctx.decimal`."
                    .to_string(),
                file: Some(file.clone()),
                line: idx + 1,
                column: 1,
                end_line: idx + 1,
                end_column: 1,
                hint: Some(
                    "Change the field to `Decimal` and compute with `ctx.decimal(...)` — never IEEE-754 for money."
                        .to_string(),
                ),
            });
        }
    }
}
