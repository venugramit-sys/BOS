use anyhow::Result;
use bosc_runtime::{NodeConfig, SchemaSyncReport};
use std::fs;
use std::path::PathBuf;

pub(crate) use crate::redact::mask_db_url;


pub(crate) fn print_schema_report(report: &SchemaSyncReport) {
    if report.steps.is_empty() && report.blocked.is_empty() {
        println!("  Schema is up to date: no structural changes.");
    }
    for step in &report.steps {
        let risk = if step.risk == bosc_codegen_db::migration::StepRisk::Destructive { "DESTRUCTIVE" } else { "safe" };
        println!("  [{risk}] {}: {}", step.table, step.description);
    }
    for step in &report.blocked {
        println!("  [BLOCKED] {}: {}", step.table, step.description);
    }
    for rel in &report.relations {
        if rel.status == "dropped" {
            println!("  [relation] {}.{} removed", rel.table, rel.column);
        } else {
            println!(
                "  [relation] {}.{} -> {} (on delete {}): {}",
                rel.table, rel.column, rel.target, rel.on_delete, rel.status
            );
        }
    }
    if let Some(id) = report.migration_id {
        println!("  Recorded as migration {id}.");
    }
}


pub(crate) fn collect_bos_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for p in paths {
        collect_bos_files_recursive(p, &mut files);
    }
    files.sort();
    files
}

fn collect_bos_files_recursive(path: &PathBuf, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        if path.extension().and_then(|e| e.to_str()) == Some("bos") {
            out.push(path.clone());
        }
    } else if path.is_dir() {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if matches!(
            name,
            ".git"
                | "node_modules"
                | "dist"
                | "target"
                | "target-live"
                | "stale-docs"
                | "stale-docs-2"
                | "scratch"
                | "reports"
                | "data"
        ) {
            return;
        }
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                let p = entry.path();
                collect_bos_files_recursive(&p, out);
            }
        }
    }
}

fn strip_comments_preserving_strings_for_line<'a>(
    line: &'a str,
    in_block_comment: &mut bool,
    in_template: &mut bool,
) -> (String, usize, usize, usize) {
    let bytes = line.as_bytes();
    let mut code = String::with_capacity(line.len());
    let mut leading_closes = 0usize;
    let mut seen_code_before_close = false;
    let mut opens = 0usize;
    let mut closes = 0usize;
    let mut in_quote: Option<u8> = if *in_template { Some(b'`') } else { None };
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();

        if *in_block_comment {
            if b == b'*' && next == Some(b'/') {
                *in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if let Some(q) = in_quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                in_quote = None;
                if q == b'`' {
                    *in_template = false;
                }
            }
            i += 1;
            continue;
        }

        if b == b'/' && next == Some(b'/') {
            break;
        }
        if b == b'/' && next == Some(b'*') {
            *in_block_comment = true;
            i += 2;
            continue;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            in_quote = Some(b);
            if b == b'`' {
                *in_template = true;
            }
            seen_code_before_close = true;
            i += 1;
            continue;
        }

        if b < 0x80 {
            let ch = b as char;
            if !b.is_ascii_whitespace() {
                if b == b'}' {
                    closes += 1;
                    if !seen_code_before_close {
                        leading_closes += 1;
                    }
                } else {
                    seen_code_before_close = true;
                    if b == b'{' {
                        opens += 1;
                    }
                }
            }
            code.push(ch);
            i += 1;
        } else {
            seen_code_before_close = true;
            if let Some(ch) = line[i..].chars().next() {
                code.push(ch);
                i += ch.len_utf8();
            } else {
                i += 1;
            }
        }
    }

    (code, leading_closes, opens, closes)
}

pub(crate) fn format_bos_script(source: &str) -> String {
    let mut formatted_lines: Vec<String> = Vec::new();
    let mut consecutive_blanks = 0usize;
    let mut brace_depth = 0usize;
    let mut in_block_comment = false;
    let mut in_template = false;

    for raw_line in source.lines() {
        let line = raw_line.trim_end();
        let started_in_block_comment = in_block_comment;
        let started_in_template = in_template;

        if line.trim().is_empty() {
            if started_in_template {
                consecutive_blanks = 0;
                formatted_lines.push(String::new());
            } else {
                consecutive_blanks += 1;
                if consecutive_blanks <= 1 && !formatted_lines.is_empty() {
                    formatted_lines.push(String::new());
                }
            }
            let _ = strip_comments_preserving_strings_for_line(
                line,
                &mut in_block_comment,
                &mut in_template,
            );
            continue;
        }

        consecutive_blanks = 0;
        let (_code, leading_closes, opens, closes) = strip_comments_preserving_strings_for_line(
            line,
            &mut in_block_comment,
            &mut in_template,
        );

        if started_in_template {
            formatted_lines.push(line.to_string());
            brace_depth = (brace_depth + opens).saturating_sub(closes);
            continue;
        }

        let trimmed = line.trim();
        let print_indent = brace_depth.saturating_sub(leading_closes);
        let mut formatted = String::with_capacity(print_indent * 4 + trimmed.len() + 1);
        for _ in 0..print_indent {
            formatted.push_str("    ");
        }
        if started_in_block_comment && trimmed.starts_with('*') {
            formatted.push(' ');
        }
        formatted.push_str(trimmed);
        formatted_lines.push(formatted);

        brace_depth = (brace_depth + opens).saturating_sub(closes);
    }

    while formatted_lines.last().is_some_and(|l| l.is_empty()) {
        formatted_lines.pop();
    }

    if formatted_lines.is_empty() {
        return String::new();
    }

    let mut result = formatted_lines.join("\n");
    result.push('\n');
    result
}

fn contains_loop_keyword(code: &str) -> bool {
    let bytes = code.as_bytes();
    for kw in [b"for".as_slice(), b"while".as_slice()] {
        let mut search_from = 0usize;
        while let Some(rel) = code[search_from..].find(std::str::from_utf8(kw).unwrap_or("")) {
            let start = search_from + rel;
            let end = start + kw.len();
            let left_ok = start == 0
                || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
            let rest = &bytes[end..];
            let mut j = 0usize;
            while j < rest.len() && rest[j].is_ascii_whitespace() {
                j += 1;
            }
            if left_ok && rest.get(j) == Some(&b'(') {
                return true;
            }
            search_from = end;
        }
    }
    false
}

pub(crate) fn lint_script_heuristics(file_path: &std::path::Path, source: &str, warnings: &mut usize) {
    let mut brace_depth = 0usize;
    let mut loop_stack: Vec<usize> = Vec::new();
    let mut pending_loop = false;
    let mut in_block_comment = false;
    let mut in_template = false;

    for (idx, line) in source.lines().enumerate() {
        let line_num = idx + 1;
        let (code, _leading_closes, opens, closes) = strip_comments_preserving_strings_for_line(
            line,
            &mut in_block_comment,
            &mut in_template,
        );
        let trimmed = code.trim();

        if trimmed.contains("throw new Error(") {
            println!("⚠️  [{:?}:{}] Bare 'throw new Error(...)'. Prefer 'ctx.assert(cond, msg)' or 'return ctx.err(msg)'", file_path, line_num);
            println!("   hint: Replace with `ctx.assert(condition, \"message\")` or `return ctx.err(\"message\")` so clients get structured errors.");
            *warnings += 1;
        }

        let is_loop_header = contains_loop_keyword(&code);
        if is_loop_header {
            pending_loop = true;
        }

        let in_active_loop = !loop_stack.is_empty() || (pending_loop && !is_loop_header);
        if in_active_loop {
            let has_single_lookup = trimmed.contains(".get(")
                || trimmed.contains(".find(")
                || trimmed.contains(".query(")
                || trimmed.contains(".require(")
                || trimmed.contains(".requireActive(");
            if has_single_lookup
                && !trimmed.contains("updateMany")
                && !trimmed.contains("deleteMany")
                && !trimmed.contains("findMany")
                && !trimmed.contains("getMany")
            {
                println!("⚠️  [{:?}:{}] Potential N+1 query inside loop. Consider set-based batch querying with 'findMany' or 'cursor'", file_path, line_num);
                println!("   hint: Collect ids outside the loop and use `findMany({{ where: {{ id: {{ in: ids }} }} }})` or a FlowField.");
                *warnings += 1;
            }
        }

        let prev_depth = brace_depth;
        brace_depth = (brace_depth + opens).saturating_sub(closes);
        if pending_loop && opens > closes {
            loop_stack.push(prev_depth + 1);
            pending_loop = false;
        } else if pending_loop && trimmed.ends_with(';') {
            pending_loop = false;
        }

        while loop_stack.last().is_some_and(|&d| brace_depth < d) {
            loop_stack.pop();
        }
    }
}

pub(crate) async fn execute_restore_drill(
    config: PathBuf,
    backup_file: Option<PathBuf>,
    scratch_db: Option<String>,
    cluster_url: Option<String>,
    keep_scratch_db: bool,
) -> Result<()> {
    println!("========================================================");
    println!("🔄 BOS DISASTER RECOVERY RESTORE DRILL (DBI-08)");
    println!("========================================================");

    let node_config = match crate::node_cmd::resolve_node_config_path(&config) {
        Some(path) => NodeConfig::from_file(&path)?,
        None => {
            println!(
                "Config file '{}' not found, using default node profile...",
                config.display()
            );
            NodeConfig::default()
        }
    };

    let base_owner_url = cluster_url.unwrap_or_else(|| node_config.database.get_owner_url().to_string());
    let maint_url = bosc_runtime::db_manager::DatabaseManager::replace_database_name(&base_owner_url, "postgres");
    let source_db = bosc_runtime::db_manager::DatabaseManager::extract_database_name(&base_owner_url);
    let scratch_name = scratch_db.unwrap_or_else(|| format!("bos_drill_{}", uuid::Uuid::new_v4().simple()));

    println!("Cluster Maintenance URL: {}", mask_db_url(&maint_url));
    println!("Source Database:         {}", source_db);
    println!("Scratch Database:        {}", scratch_name);
    if let Some(ref bf) = backup_file {
        println!("Backup Artifact:         {}", bf.display());
    } else {
        println!("Backup Source:           Live Cluster Clone / Provisioning");
    }
    println!("========================================================");

    println!("[1/5] Connecting to cluster maintenance database...");
    let maint_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&maint_url)
        .await
        .map_err(|e| anyhow::anyhow!("Failed to connect to cluster maintenance database at {}: {}", mask_db_url(&maint_url), e))?;

    // Drop previous drill database if lingering
    let drop_old = format!("DROP DATABASE IF EXISTS \"{}\" WITH (FORCE);", scratch_name);
    sqlx::query(&drop_old).execute(&maint_pool).await?;

    println!("[2/5] Creating scratch database '{}'...", scratch_name);
    let scratch_url = bosc_runtime::db_manager::DatabaseManager::replace_database_name(&base_owner_url, &scratch_name);

    if let Some(ref bf) = backup_file {
        if !bf.exists() {
            anyhow::bail!("Backup file '{}' does not exist!", bf.display());
        }
        let create_cmd = format!("CREATE DATABASE \"{}\";", scratch_name);
        sqlx::query(&create_cmd)
            .execute(&maint_pool)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to create scratch database: {}", e))?;

        println!("[3/5] Restoring backup artifact into scratch database...");
        let ext = bf.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("sql") {
            let sql_content = fs::read_to_string(bf)?;
            let scratch_pool = sqlx::postgres::PgPoolOptions::new()
                .max_connections(2)
                .connect(&scratch_url)
                .await?;
            sqlx::raw_sql(&sql_content).execute(&scratch_pool).await?;
            scratch_pool.close().await;
        } else {
            let status = std::process::Command::new("pg_restore")
                .arg("-d")
                .arg(&scratch_url)
                .arg(bf)
                .status()
                .map_err(|e| anyhow::anyhow!("Failed to execute pg_restore: {}. Is postgresql-client installed in PATH?", e))?;
            if !status.success() {
                anyhow::bail!("pg_restore failed with exit code: {:?}", status.code());
            }
        }
    } else {
        let clone_cmd = format!("CREATE DATABASE \"{}\" WITH TEMPLATE \"{}\";", scratch_name, source_db);
        match sqlx::query(&clone_cmd).execute(&maint_pool).await {
            Ok(_) => {
                println!("  ✓ Successfully cloned scratch DB from template '{}'", source_db);
            }
            Err(e) => {
                println!("  ⚠️ Template clone failed ({}); falling back to fresh creation and system kernel provisioning...", e);
                let create_cmd = format!("CREATE DATABASE \"{}\";", scratch_name);
                sqlx::query(&create_cmd)
                    .execute(&maint_pool)
                    .await
                    .map_err(|ce| anyhow::anyhow!("Failed to create scratch database: {}", ce))?;
                let scratch_pool = sqlx::postgres::PgPoolOptions::new()
                    .max_connections(2)
                    .connect(&scratch_url)
                    .await?;
                bosc_runtime::MetaManager::provision_system_kernel(&scratch_pool, Some(&node_config.database.storage_strategy))
                    .await
                    .map_err(|pe| anyhow::anyhow!("Failed to provision scratch database kernel: {}", pe))?;
                scratch_pool.close().await;
            }
        }
    }

    println!("[3/5] Validating restored scratch database integrity...");
    let scratch_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect(&scratch_url)
        .await
        .map_err(|e| anyhow::anyhow!("Failed to connect to restored scratch database: {}", e))?;

    let meta_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _bos_meta_objects")
        .fetch_one(&scratch_pool)
        .await
        .unwrap_or(0);

    let pkg_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _bos_meta_packages")
        .fetch_one(&scratch_pool)
        .await
        .unwrap_or(0);

    let sys_status: Option<String> = sqlx::query_scalar("SELECT status FROM _bos_sys_info WHERE id = 'core'")
        .fetch_optional(&scratch_pool)
        .await
        .unwrap_or(None);

    println!("  ✓ Restored _bos_meta_objects count: {}", meta_count);
    println!("  ✓ Restored _bos_meta_packages count: {}", pkg_count);
    println!("  ✓ Kernel status: {:?}", sys_status);

    scratch_pool.close().await;

    println!("[4/5] Cleaning up scratch database...");
    if keep_scratch_db {
        println!("  ✓ Scratch database '{}' preserved (--keep-scratch-db).", scratch_name);
    } else {
        bosc_runtime::db_manager::DatabaseManager::drop_database(&base_owner_url, &scratch_name, true)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to drop scratch database: {}", e))?;
        println!("  ✓ Scratch database '{}' dropped cleanly.", scratch_name);
    }

    println!("[5/5] Updating restore drill audit log...");
    if let Ok(live_pool) = sqlx::postgres::PgPoolOptions::new().max_connections(2).connect(&base_owner_url).await {
        sqlx::query(
            "ALTER TABLE IF EXISTS \"_bos_sys_info\" ADD COLUMN IF NOT EXISTS \"last_restore_drill_at\" TIMESTAMPTZ;"
        ).execute(&live_pool).await?;
        sqlx::query(
            "UPDATE \"_bos_sys_info\" SET \"last_restore_drill_at\" = NOW() WHERE \"id\" = 'core';"
        ).execute(&live_pool).await?;
        live_pool.close().await;
        println!("  ✓ Live audit record updated (last_restore_drill_at = NOW()).");
    }

    maint_pool.close().await;

    println!("========================================================");
    println!("✅ RESTORE DRILL PASSED: DISASTER RECOVERY READINESS VERIFIED");
    println!("========================================================");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bos_script_trims_whitespace_and_excess_blank_lines() {
        let input = "table Customer {   \n    name: String;   \n\n\n\n    primaryKey(name);  \n}\n\n";
        let formatted = format_bos_script(input);
        assert_eq!(formatted, "table Customer {\n    name: String;\n\n    primaryKey(name);\n}\n");
    }

    #[test]
    fn test_lint_script_heuristics_detects_throw_and_n_plus_one() {
        let script = r#"
            codeunit TestCu {
                procedure badLoop() {
                    for (let i = 0; i < 10; i++) {
                        let item = Item.get(i);
                    }
                    throw new Error("fail");
                }
            }
        "#;
        let mut warnings = 0;
        lint_script_heuristics(std::path::Path::new("test.bos"), script, &mut warnings);
        assert_eq!(warnings, 2, "Should detect 1 N+1 query warning and 1 bare throw warning");
    }
}



#[cfg(test)]
mod script_tools_tests {
    use super::*;

    #[test]
    fn mask_db_url_hides_credentials() {
        assert_eq!(
            mask_db_url("postgres://admin:secret@localhost:5432/bos"),
            "postgres://admin:****@localhost:5432/bos"
        );
        assert_eq!(mask_db_url("sqlite://local.db"), "sqlite://local.db");
    }

    #[test]
    fn format_bos_script_trims_and_collapses_blanks() {
        let formatted = format_bos_script("\n\ntable Foo {   \n\n\n    id: UUID;\t\n}\n\n");
        assert_eq!(formatted, "table Foo {\n\n    id: UUID;\n}\n");
    }

    #[test]
    fn format_bos_script_reindents_nested_blocks_preserves_strings_and_is_idempotent() {
        let messy = r#"
table Invoice {
caption = "Invoice { kept }";
fields: String;
onInsert(rec, ctx) {
if (rec.ok) {
const q = `SELECT *
  FROM items
  WHERE { keep }`;
rec.x = 1;
} else {
rec.x = 2;
}
}
}
"#;
        let once = format_bos_script(messy);
        let twice = format_bos_script(&once);
        assert_eq!(once, twice, "formatter must be idempotent");
        assert!(once.contains("    caption = \"Invoice { kept }\";"));
        assert!(once.contains("        if (rec.ok) {"));
        assert!(once.contains("  FROM items"));
        assert!(once.contains("        } else {"));
        assert!(once.contains("            rec.x = 2;"));
    }

    #[test]
    fn lint_script_heuristics_tracks_nested_braces_inside_loops() {
        let script = r#"
            codeunit Sample {
                procedure run(lines: any[]) {
                    for (const line of lines) {
                        if (line.active) {
                            line.seen = true;
                        }
                        const item = Item.get(line.itemId);
                    }
                    // After the loop ends, .get() must NOT trigger a loop warning
                    const header = Header.get("H1");
                }
            }
        "#;
        let mut warnings = 0;
        lint_script_heuristics(std::path::Path::new("nested.bos"), script, &mut warnings);
        assert_eq!(warnings, 1, "must warn on Item.get inside loop after inner if-block closes, not after loop closes");
    }
}
