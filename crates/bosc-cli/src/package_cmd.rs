use anyhow::{Context, Result};
use bosc_analyzer::SemanticAnalyzer;
use bosc_codegen_db::PostgresGenerator;
use bosc_syntax::{Lexer, Parser};
use std::fs;
use std::path::PathBuf;

pub(crate) fn push_bundle_object(
    objects: &mut Vec<serde_json::Value>,
    value: &impl serde::Serialize,
    object_type: &str,
    package_id: &str,
    version: &str,
) -> Result<()> {
    let mut obj = serde_json::to_value(value)?;
    if let Some(map) = obj.as_object_mut() {
        map.insert("object_type".to_string(), serde_json::json!(object_type));
        map.insert("package_name".to_string(), serde_json::json!(package_id));
        map.insert("version".to_string(), serde_json::json!(version));
    }
    objects.push(obj);
    Ok(())
}


pub(crate) struct PackageCheckOutcome {
    pub pkg_id: String,
    pub source_label: String,
    pub model: bosc_ir::ModelIR,
    pub pre_diagnostics: Vec<bosc_ir::CompilerDiagnosticIR>,
}

fn normalize_diag_path(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn find_dependency_dir(base_pkg_dir: &std::path::Path, dep_id: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(parent) = base_pkg_dir.parent().filter(|p| !p.as_os_str().is_empty()) {
        candidates.push(parent.join(dep_id));
    } else if let Ok(canon) = fs::canonicalize(base_pkg_dir) {
        if let Some(parent) = canon.parent() {
            candidates.push(parent.join(dep_id));
        }
    }
    candidates.push(std::path::Path::new("packages").join(dep_id));
    candidates.into_iter().find(|p| p.is_dir())
}

fn parse_unit_files_recovering(
    files: &[PathBuf],
    pre_diagnostics: Option<&mut Vec<bosc_ir::CompilerDiagnosticIR>>,
) -> Result<Vec<(String, bosc_syntax::Program)>> {
    let mut out = Vec::with_capacity(files.len());
    let mut diags = pre_diagnostics;
    for path in files {
        let content = fs::read_to_string(path)
            .with_context(|| format!("Failed to read '{}'", path.display()))?;
        let file_label = normalize_diag_path(path);
        let (tokens, lex_errs) = Lexer::new(&content).tokenize_for_parser_lossy();
        if let Some(ref mut list) = diags {
            for e in &lex_errs {
                list.push(bosc_ir::CompilerDiagnosticIR {
                    severity: bosc_ir::DiagnosticSeverity::Error,
                    code: bosc_ir::diag_codes::LEX_ERROR.to_string(),
                    message: e.to_string(),
                    file: Some(file_label.clone()),
                    line: e.line(),
                    column: e.column(),
                    end_line: e.line(),
                    end_column: e.column() + 1,
                    hint: e.hint(),
                    ..Default::default()
                });
            }
        }
        let mut parser = Parser::with_source(tokens, content);
        let (program, parse_errs) = parser.parse_program_recovering();
        if let Some(ref mut list) = diags {
            for e in &parse_errs {
                if matches!(
                    e,
                    bosc_syntax::ParserError::UnexpectedToken {
                        found: bosc_syntax::TokenKind::Error(_),
                        ..
                    }
                ) {
                    continue;
                }
                list.push(bosc_ir::CompilerDiagnosticIR {
                    severity: bosc_ir::DiagnosticSeverity::Error,
                    code: bosc_ir::diag_codes::PARSE_ERROR.to_string(),
                    message: e.to_string(),
                    file: Some(file_label.clone()),
                    line: e.line(),
                    column: e.column(),
                    end_line: e.line(),
                    end_column: e.column() + 1,
                    hint: e.hint(),
                    ..Default::default()
                });
            }
        }
        out.push((file_label, program));
    }
    Ok(out)
}

fn load_dependency_models_recursive(
    pkg_dir: &std::path::Path,
    dependencies: &[String],
    visited: &mut std::collections::HashSet<String>,
    dep_models: &mut Vec<bosc_ir::ModelIR>,
    pre_diagnostics: &mut Vec<bosc_ir::CompilerDiagnosticIR>,
) -> bool {
    let mut all_found = true;
    let manifest_label = if pkg_dir.join("bos.json").exists() {
        normalize_diag_path(&pkg_dir.join("bos.json"))
    } else if pkg_dir.join("package.json").exists() {
        normalize_diag_path(&pkg_dir.join("package.json"))
    } else {
        normalize_diag_path(pkg_dir)
    };

    for dep_id in dependencies {
        let key = dep_id.to_ascii_lowercase();
        if !visited.insert(key) {
            continue;
        }
        let Some(dep_dir) = find_dependency_dir(pkg_dir, dep_id) else {
            all_found = false;
            pre_diagnostics.push(bosc_ir::CompilerDiagnosticIR {
                severity: bosc_ir::DiagnosticSeverity::Warning,
                code: bosc_ir::diag_codes::MISSING_DEPENDENCY_PACKAGE.to_string(),
                message: format!(
                    "Declared dependency package '{}' was not found locally; skipping closed-catalog checks for external references.",
                    dep_id
                ),
                file: Some(manifest_label.clone()),
                line: 1,
                column: 1,
                end_line: 1,
                end_column: 1,
                hint: Some(
                    "Place sibling dependency packages under the same parent folder or under 'packages/'.".to_string(),
                ),
                ..Default::default()
            });
            continue;
        };

        let sub_deps = package_dependencies(&dep_dir);
        let sub_ok = load_dependency_models_recursive(
            &dep_dir,
            &sub_deps,
            visited,
            dep_models,
            pre_diagnostics,
        );
        if !sub_ok {
            all_found = false;
        }

        let dep_files = crate::script_tools::collect_bos_files(std::slice::from_ref(&dep_dir));
        if dep_files.is_empty() {
            continue;
        }
        if let Ok(parsed_units) = parse_unit_files_recovering(&dep_files, None) {
            let unit_refs: Vec<(Option<&str>, &bosc_syntax::Program)> = parsed_units
                .iter()
                .map(|(file, prog)| (Some(file.as_str()), prog))
                .collect();
            let (resolved_dep_id, _, _, _) =
                resolve_package_metadata(&dep_dir, None, None, None, None);
            let dep_model = SemanticAnalyzer::new(&resolved_dep_id).lower_units_with_catalog(
                &unit_refs,
                dep_models,
                false,
            );
            dep_models.push(dep_model);
        }
    }
    all_found
}

/// Check or lint a BOS package directory or `.bos` file with per-file spans and transitive
/// `bos.json` dependency resolution.
pub(crate) fn check_package_with_deps(input: &std::path::Path) -> Result<PackageCheckOutcome> {
    check_package_with_deps_as(input, None)
}

pub(crate) fn check_package_with_deps_as(
    input: &std::path::Path,
    pkg_id_override: Option<String>,
) -> Result<PackageCheckOutcome> {
    let checked_files = if input.is_dir() {
        let files = crate::script_tools::collect_bos_files(std::slice::from_ref(&input.to_path_buf()));
        if files.is_empty() {
            anyhow::bail!("No .bos source files found in package directory '{}'", input.display());
        }
        files
    } else {
        if !input.exists() {
            anyhow::bail!("Source path '{}' does not exist", input.display());
        }
        vec![input.to_path_buf()]
    };

    let pkg_dir = if input.is_dir() {
        input.to_path_buf()
    } else {
        input.parent().unwrap_or(input).to_path_buf()
    };
    let (pkg_id, _, _, _) = resolve_package_metadata(input, pkg_id_override, None, None, None);
    let dependencies = package_dependencies(input);

    let mut pre_diagnostics = Vec::new();
    let parsed_units = parse_unit_files_recovering(&checked_files, Some(&mut pre_diagnostics))?;

    let mut visited = std::collections::HashSet::new();
    visited.insert(pkg_id.to_ascii_lowercase());
    let mut dep_models = Vec::new();
    let all_deps_found = load_dependency_models_recursive(
        &pkg_dir,
        &dependencies,
        &mut visited,
        &mut dep_models,
        &mut pre_diagnostics,
    );

    let unit_refs: Vec<(Option<&str>, &bosc_syntax::Program)> = parsed_units
        .iter()
        .map(|(file, prog)| (Some(file.as_str()), prog))
        .collect();
    let model = SemanticAnalyzer::new(&pkg_id).lower_units_with_catalog(
        &unit_refs,
        &dep_models,
        all_deps_found,
    );

    crate::packcop::apply_packcop_lite(&pkg_id, &checked_files, &model, &mut pre_diagnostics);

    Ok(PackageCheckOutcome {
        pkg_id,
        source_label: normalize_diag_path(input),
        model,
        pre_diagnostics,
    })
}

/// Shared package compilation pipeline:
/// - Recursively discovers `.bos` files (or compiles a single `.bos` file) with per-file parse isolation,
/// - Resolves transitive `bos.json` dependencies into `dep_models`,
/// - Hard-fails if any `Error` diagnostic is emitted,
/// - Builds DDL, `@wasm` artifacts (reusing cached `MethodIR.wasm_bytes`), and the signed `PackageBundleIR`.
pub(crate) fn compile_package_from_path(
    input: &std::path::Path,
    pkg_id: Option<String>,
    name: Option<String>,
    version: Option<String>,
    publisher: Option<String>,
) -> Result<(bosc_ir::PackageBundleIR, String, bosc_ir::ModelIR)> {
    let (resolved_id, resolved_name, resolved_ver, resolved_pub) =
        resolve_package_metadata(input, pkg_id.clone(), name, version, publisher);
    let dependencies = package_dependencies(input);
    let optional_features = package_optional_features(input);

    let outcome = check_package_with_deps_as(input, Some(resolved_id.clone()))?;
    let errors: Vec<&bosc_ir::CompilerDiagnosticIR> = outcome
        .pre_diagnostics
        .iter()
        .chain(outcome.model.diagnostics.iter())
        .filter(|d| d.severity == bosc_ir::DiagnosticSeverity::Error)
        .collect();

    if !errors.is_empty() {
        for err in errors.iter().take(20) {
            let loc = err.file.as_deref().unwrap_or(&outcome.source_label);
            eprintln!("error[{}] {}:{}:{}: {}", err.code, loc, err.line, err.column, err.message);
        }
        anyhow::bail!(
            "Compilation failed for '{}' with {} error(s): {}",
            resolved_id,
            errors.len(),
            errors[0].message
        );
    }

    build_bundle_from_model(
        outcome.model,
        &resolved_id,
        &resolved_name,
        &resolved_ver,
        &resolved_pub,
        &dependencies,
        &optional_features,
    )
}

fn build_bundle_from_model(
    model_ir: bosc_ir::ModelIR,
    package_id: &str,
    name: &str,
    version: &str,
    publisher: &str,
    dependencies: &[String],
    optional_features: &[String],
) -> Result<(bosc_ir::PackageBundleIR, String, bosc_ir::ModelIR)> {

    let codegen = PostgresGenerator::new();
    let ddl = codegen.generate_ddl(&model_ir);

    let manifest = bosc_ir::PackageManifestIR {
        package_id: package_id.to_string(),
        name: name.to_string(),
        version: version.to_string(),
        publisher: publisher.to_string(),
        dependencies: dependencies.to_vec(),
        optional_features: optional_features.to_vec(),
    };

    let mut objects = Vec::new();
    for table in &model_ir.tables {
        let mut obj = serde_json::to_value(table)?;
        if let Some(map) = obj.as_object_mut() {
            map.insert("object_type".to_string(), serde_json::json!("table"));
            map.insert("package_name".to_string(), serde_json::json!(package_id));
            map.insert("version".to_string(), serde_json::json!(version));
        }
        objects.push(obj);
    }

    for cu in &model_ir.codeunits {
        let mut obj = serde_json::to_value(cu)?;
        if let Some(map) = obj.as_object_mut() {
            map.insert("object_type".to_string(), serde_json::json!("codeunit"));
            map.insert("package_name".to_string(), serde_json::json!(package_id));
            map.insert("version".to_string(), serde_json::json!(version));
        }
        objects.push(obj);
    }

    for sm in &model_ir.state_machines {
        let mut obj = serde_json::to_value(sm)?;
        if let Some(map) = obj.as_object_mut() {
            map.insert("object_type".to_string(), serde_json::json!("statemachine"));
            map.insert("package_name".to_string(), serde_json::json!(package_id));
            map.insert("version".to_string(), serde_json::json!(version));
        }
        objects.push(obj);
    }

    for tl in &model_ir.table_logics {
        let mut obj = serde_json::to_value(tl)?;
        if let Some(map) = obj.as_object_mut() {
            map.insert("object_type".to_string(), serde_json::json!("tablelogic"));
            map.insert("package_name".to_string(), serde_json::json!(package_id));
            map.insert("version".to_string(), serde_json::json!(version));
        }
        objects.push(obj);
    }

    for tle in &model_ir.table_logic_extensions {
        let mut obj = serde_json::to_value(tle)?;
        if let Some(map) = obj.as_object_mut() {
            map.insert("object_type".to_string(), serde_json::json!("tablelogicextension"));
            map.insert("package_name".to_string(), serde_json::json!(package_id));
            map.insert("version".to_string(), serde_json::json!(version));
        }
        objects.push(obj);
    }

    for e in &model_ir.enums {
        push_bundle_object(&mut objects, e, "enum", package_id, version)?;
    }
    for ext in &model_ir.table_extensions {
        push_bundle_object(&mut objects, ext, "tableextension", package_id, version)?;
    }
    for ext in &model_ir.state_machine_extensions {
        push_bundle_object(&mut objects, ext, "statemachineextension", package_id, version)?;
    }
    for ext in &model_ir.enum_extensions {
        push_bundle_object(&mut objects, ext, "enumextension", package_id, version)?;
    }
    for item in &model_ir.interfaces {
        push_bundle_object(&mut objects, item, "interface", package_id, version)?;
    }
    for item in &model_ir.permission_sets {
        push_bundle_object(&mut objects, item, "permissionset", package_id, version)?;
    }
    for item in &model_ir.views {
        push_bundle_object(&mut objects, item, "view", package_id, version)?;
    }
    for item in &model_ir.queries {
        push_bundle_object(&mut objects, item, "query", package_id, version)?;
    }
    for item in &model_ir.pages {
        push_bundle_object(&mut objects, item, "page", package_id, version)?;
    }
    for item in &model_ir.page_extensions {
        push_bundle_object(&mut objects, item, "pageextension", package_id, version)?;
    }
    for item in &model_ir.reports {
        push_bundle_object(&mut objects, item, "report", package_id, version)?;
    }
    for item in &model_ir.report_extensions {
        push_bundle_object(&mut objects, item, "reportextension", package_id, version)?;
    }
    for item in &model_ir.custom_metadata {
        push_bundle_object(&mut objects, item, "custommetadata", package_id, version)?;
    }
    for item in &model_ir.menus {
        push_bundle_object(&mut objects, item, "navmenu", package_id, version)?;
    }
    for item in &model_ir.jobs {
        push_bundle_object(&mut objects, item, "job", package_id, version)?;
    }
    for item in &model_ir.wasm_plugins {
        push_bundle_object(&mut objects, item, "wasmplugin", package_id, version)?;
    }

    // Compile strictly opt-in @wasm codeunits into WebAssembly artifacts before checksum + signing.
    let mut wasm_artifacts = std::collections::BTreeMap::new();
    for cu in &model_ir.codeunits {
        let has_wasm = cu.is_wasm
            || cu.methods.iter().any(|m| bosc_analyzer::wasm_transpiler::can_transpile_to_wasm(m));
        if has_wasm {
            let wasm_bytes = bosc_analyzer::wasm_transpiler::transpile_codeunit_to_wasm(cu)
                .map_err(|err| anyhow::anyhow!(err))
                .with_context(|| format!("Failed to compile @wasm codeunit '{}'", cu.name))?;
            wasm_artifacts.insert(cu.name.to_lowercase(), wasm_bytes);
        }
    }

    let mut bundle = bosc_runtime::PackageManager::build_bundle_with_wasm(manifest, objects, wasm_artifacts)
        .map_err(|e| anyhow::anyhow!("{}", e))?;

    if bundle.signature.is_none() {
        let signing_key = if let Ok(key_hex) = std::env::var("BOS_PACKAGE_SIGNING_KEY") {
            if let Some(key_bytes) = bosc_ir::hex_to_bytes(key_hex.trim()) {
                if key_bytes.len() == 32 {
                    let mut arr = [0u8; 32];
                    arr.copy_from_slice(&key_bytes);
                    Some(ed25519_dalek::SigningKey::from_bytes(&arr))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let key = signing_key.unwrap_or_else(|| {
            use sha2::{Sha256, Digest};
            let mut h = Sha256::new();
            h.update(b"BOS_DEV_SIGNING_KEY:");
            h.update(bundle.manifest.publisher.as_bytes());
            h.update(b":");
            h.update(bundle.manifest.package_id.as_bytes());
            let seed: [u8; 32] = h.finalize().into();
            ed25519_dalek::SigningKey::from_bytes(&seed)
        });
        bundle.sign(&key);
    }

    Ok((bundle, ddl, model_ir))
}

pub(crate) fn resolve_package_metadata(
    input: &std::path::Path,
    pkg_id: Option<String>,
    name: Option<String>,
    version: Option<String>,
    publisher: Option<String>,
) -> (String, String, String, String) {
    let mut resolved_id = pkg_id;
    let mut resolved_name = name;
    let mut resolved_version = version;
    let mut resolved_pub = publisher;

    let candidate_dirs = if input.is_dir() {
        vec![input.to_path_buf()]
    } else {
        vec![input.parent().unwrap_or(input).to_path_buf()]
    };

    for parent in candidate_dirs {
        let manifest_path = parent.join("bos.json");
        let pkg_json_path = parent.join("package.json");
        let candidate = if manifest_path.exists() {
            Some(manifest_path)
        } else if pkg_json_path.exists() {
            Some(pkg_json_path)
        } else {
            None
        };

        if let Some(path) = candidate {
            if let Ok(content) = fs::read_to_string(&path) {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                    if resolved_id.is_none() {
                        resolved_id = json.get("package_id").or_else(|| json.get("id")).and_then(|v| v.as_str()).map(|s| s.to_string());
                    }
                    if resolved_name.is_none() {
                        resolved_name = json.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
                    }
                    if resolved_version.is_none() {
                        resolved_version = json.get("version").and_then(|v| v.as_str()).map(|s| s.to_string());
                    }
                    if resolved_pub.is_none() {
                        resolved_pub = json.get("publisher").or_else(|| json.get("author")).and_then(|v| v.as_str()).map(|s| s.to_string());
                    }
                }
            }
        }
    }

    let file_stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("bos.app");
    let clean_stem = file_stem.to_lowercase().replace(' ', "-");
    let final_id = resolved_id.unwrap_or_else(|| format!("bos.{}", clean_stem));
    let final_name = resolved_name.unwrap_or_else(|| format!("{} Package", file_stem));
    let final_ver = resolved_version.unwrap_or_else(|| "1.0.0".to_string());
    let final_pub = resolved_pub.unwrap_or_else(|| "BOS Developer".to_string());

    (final_id, final_name, final_ver, final_pub)
}

pub(crate) fn package_dependencies(input: &std::path::Path) -> Vec<String> {
    read_manifest_string_array(input, "dependencies")
}

pub(crate) fn package_optional_features(input: &std::path::Path) -> Vec<String> {
    read_manifest_string_array(input, "optional_features")
}

fn read_manifest_string_array(input: &std::path::Path, field: &str) -> Vec<String> {
    let parent = if input.is_dir() {
        input.to_path_buf()
    } else {
        input.parent().unwrap_or(input).to_path_buf()
    };
    let path = if parent.join("bos.json").exists() {
        parent.join("bos.json")
    } else if parent.join("package.json").exists() {
        parent.join("package.json")
    } else {
        return Vec::new();
    };
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) else {
        return Vec::new();
    };
    json.get(field)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("bosc_pkg_test_{label}_{nanos}"));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn compile_package_from_path_isolates_files_resolves_deps_and_bails_on_error() {
        let root = make_temp_dir("pipeline");
        let base_dir = root.join("base.pkg");
        let app_dir = root.join("app.pkg");
        fs::create_dir_all(base_dir.join("sub")).unwrap();
        fs::create_dir_all(&app_dir).unwrap();

        fs::write(
            base_dir.join("bos.json"),
            r#"{"package_id":"base.pkg","name":"Base","version":"1.0.0","publisher":"BOS","dependencies":[]}"#,
        )
        .unwrap();
        fs::write(
            base_dir.join("sub").join("01_base.bos"),
            "table BaseCustomer {\n    id: Id;\n    name: String(80);\n    primaryKey(id);\n}\n",
        )
        .unwrap();

        fs::write(
            app_dir.join("bos.json"),
            r#"{"package_id":"app.pkg","name":"App","version":"1.0.0","publisher":"BOS","dependencies":["base.pkg"]}"#,
        )
        .unwrap();
        fs::write(
            app_dir.join("01_order.bos"),
            "// valid\ntable Order {\n    id: Id;\n    custId: Id { relation = BaseCustomer.id; };\n    primaryKey(id);\n}\n",
        )
        .unwrap();
        fs::write(
            app_dir.join("02_math.bos"),
            "codeunit FastOps {\n    @wasm\n    mul(a: f64, b: f64): f64 {\n        return a * b;\n    }\n}\n",
        )
        .unwrap();

        let (bundle, ddl, model) = compile_package_from_path(&app_dir, None, None, None, None)
            .expect("package compilation should succeed with transitive deps");
        assert_eq!(bundle.manifest.package_id, "app.pkg");
        assert!(ddl.contains("order"));
        assert_eq!(model.tables.len(), 1);
        assert!(bundle.wasm_artifacts.contains_key("fastops"));

        // Inject an error into 02_math.bos and verify compilation hard-bails with per-file diagnostics
        fs::write(
            app_dir.join("02_math.bos"),
            "codeunit FastOps {\n    bad() {\n        eval(\"1+1\");\n    }\n}\n",
        )
        .unwrap();
        let err = compile_package_from_path(&app_dir, None, None, None, None)
            .expect_err("compile_package_from_path must bail on semantic/security errors");
        assert!(err.to_string().contains("Compilation failed"), "{err}");

        let _ = fs::remove_dir_all(&root);
    }
}

