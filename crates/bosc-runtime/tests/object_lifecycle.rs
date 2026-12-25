//! Object delete and uninstall against a live PostgreSQL catalog.
//! Skips when no database is configured.

use bosc_runtime::meta_manager::MetaManager;
use bosc_runtime::RuntimeError;
use sqlx::postgres::PgPoolOptions;

fn database_url() -> Option<String> {
    if let Ok(url) = std::env::var("BOS_TEST_DATABASE_URL") {
        if !url.is_empty() {
            return Some(url);
        }
    }
    for path in ["bos-node.toml", "../../bos-node.toml", "../../../bos-node.toml"] {
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let line = line.trim();
                if let Some(rest) = line.strip_prefix("url") {
                    let rest = rest.trim().trim_start_matches('=').trim().trim_matches('"');
                    if rest.starts_with("postgres") {
                        return Some(rest.to_string());
                    }
                }
            }
        }
    }
    None
}

async fn pool() -> Option<sqlx::PgPool> {
    let url = database_url()?;
    PgPoolOptions::new().max_connections(2).connect(&url).await.ok()
}

async fn insert_object(pool: &sqlx::PgPool, ty: &str, name: &str, package: &str, definition: serde_json::Value) {
    sqlx::query(
        r#"INSERT INTO "_bos_meta_objects" (object_type, object_name, package_name, definition)
           VALUES ($1, $2, $3, $4)
           ON CONFLICT (object_type, object_name, package_name)
           DO UPDATE SET definition = EXCLUDED.definition"#,
    )
    .bind(ty)
    .bind(name)
    .bind(package)
    .bind(definition)
    .execute(pool)
    .await
    .expect("insert catalog row");
}

async fn remove_probe(pool: &sqlx::PgPool, name: &str) {
    sqlx::query(r#"DELETE FROM "_bos_meta_objects" WHERE object_name = $1"#)
        .bind(name)
        .execute(pool)
        .await
        .ok();
}

#[tokio::test]
async fn bos_core_and_dependents_refuse_delete() {
    let Some(pool) = pool().await else {
        eprintln!("no PostgreSQL URL; skipping object lifecycle delete test");
        return;
    };
    let ready: bool = sqlx::query_scalar("SELECT to_regclass('_bos_meta_objects') IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap_or(false);
    if !ready {
        eprintln!("catalog is not provisioned; skipping object lifecycle delete test");
        return;
    }

    let core_name = "ZzLifecycleCoreProbe";
    insert_object(&pool, "table", core_name, "bos.core", serde_json::json!({})).await;
    let refused = MetaManager::delete_meta_object(&pool, core_name, true, false, None).await;
    match refused {
        Err(RuntimeError::SecurityError(msg)) => assert!(msg.contains("bos.core"), "{msg}"),
        other => panic!("expected bos.core refusal, got {other:?}"),
    }
    let still: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM "_bos_meta_objects" WHERE object_name = $1 AND package_name = 'bos.core'"#,
    )
    .bind(core_name)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(still, 1);
    remove_probe(&pool, core_name).await;

    let parent = "ZzLifecycleParent";
    let child = "ZzLifecycleChildPage";
    insert_object(
        &pool,
        "table",
        parent,
        "bos.lifecycle.test",
        serde_json::json!({ "sql_table_name": "zz_lifecycle_parent" }),
    )
    .await;
    insert_object(
        &pool,
        "page",
        child,
        "bos.lifecycle.test",
        serde_json::json!({ "target_table": parent }),
    )
    .await;
    let blocked = MetaManager::delete_meta_object(&pool, parent, true, false, None)
        .await
        .expect("delete returns the dependent list");
    assert!(!blocked.deleted);
    assert!(
        blocked.dependents.iter().any(|d| d.contains(child)),
        "{:?}",
        blocked.dependents
    );
    let parent_left: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM "_bos_meta_objects" WHERE object_name = $1"#,
    )
    .bind(parent)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(parent_left, 1);
    remove_probe(&pool, parent).await;
    remove_probe(&pool, child).await;

    let shared = "ZzLifecycleSharedName";
    insert_object(&pool, "enum", shared, "bos.lifecycle.a", serde_json::json!({})).await;
    insert_object(&pool, "enum", shared, "bos.lifecycle.b", serde_json::json!({})).await;
    let ambiguous = MetaManager::delete_meta_object(&pool, shared, true, false, None)
        .await
        .expect("ambiguous delete returns the package list");
    assert!(!ambiguous.deleted);
    assert!(ambiguous.matches.iter().any(|p| p == "bos.lifecycle.a"));
    assert!(ambiguous.matches.iter().any(|p| p == "bos.lifecycle.b"));
    let kept: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM "_bos_meta_objects" WHERE object_name = $1"#,
    )
    .bind(shared)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, 2);
    let chosen = MetaManager::delete_meta_object(&pool, shared, true, false, Some("bos.lifecycle.a"))
        .await
        .expect("package-scoped delete");
    assert!(chosen.deleted);
    let left: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM "_bos_meta_objects" WHERE object_name = $1 AND package_name = 'bos.lifecycle.b'"#,
    )
    .bind(shared)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 1);
    remove_probe(&pool, shared).await;
}

fn text_column(name: &str) -> bosc_ir::ColumnIR {
    bosc_ir::ColumnIR {
        name: name.to_string(),
        sql_name: name.to_string(),
        sql_type: "TEXT".to_string(),
        data_type: Some("String".to_string()),
        is_nullable: true,
        is_unique: false,
        default_val: None,
        caption: name.to_string(),
        foreign_key: None,
        conditional_relation: Vec::new(),
        check_constraint: None,
        formula: None,
        renamed_from: None,
        data_classification: None,
    }
}

fn dry_table(columns: Vec<bosc_ir::ColumnIR>) -> bosc_ir::TableIR {
    bosc_ir::TableIR {
        name: "ZzProofDry".to_string(),
        sql_table_name: "zz_proof_dry".to_string(),
        caption: "Zz Proof Dry".to_string(),
        table_type: bosc_ir::TableTypeIR::Normal,
        data_per_company: false,
        columns,
        primary_key: vec!["code".to_string()],
        indexes: vec![],
        flow_fields: vec![],
        field_groups: vec![],
        triggers: vec![],
        check_constraints: vec![],
        on_delete: None,
        renamed_from: None,
        data_classification: None,
    }
}

fn dry_request(table: bosc_ir::TableIR, ddl: &str) -> bosc_runtime::SchemaSyncRequest {
    bosc_runtime::SchemaSyncRequest {
        package_name: "bos.proof.dry".to_string(),
        source: "test".to_string(),
        tables: vec![table],
        extensions: vec![],
        ddl: ddl.to_string(),
        applied_by: None,
    }
}

#[tokio::test]
async fn dry_run_plans_sql_without_executing_it() {
    let Some(pool) = pool().await else {
        eprintln!("no PostgreSQL URL; skipping dry-run test");
        return;
    };
    // The migration journal gets its full shape from kernel provisioning.
    let ready: bool = sqlx::query_scalar("SELECT to_regclass('_bos_meta_objects') IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap_or(false);
    if !ready {
        eprintln!("catalog is not provisioned; skipping dry run test");
        return;
    }
    let _ = sqlx::query("DROP TABLE IF EXISTS public.zz_proof_dry CASCADE")
        .execute(&pool)
        .await;
    let ddl = "CREATE TABLE IF NOT EXISTS \"zz_proof_dry\" (\"code\" TEXT);";
    let preview = bosc_runtime::SchemaSync::sync(
        &pool,
        &dry_request(dry_table(vec![text_column("code")]), ddl),
        &bosc_runtime::SchemaSyncOptions { allow_destructive: false, dry_run: true },
    )
    .await
    .expect("dry run");
    assert!(preview.steps.iter().any(|step| step.action == "create_table"));
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('public.zz_proof_dry') IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!exists, "a dry run must not create the table");

    bosc_runtime::SchemaSync::sync(
        &pool,
        &dry_request(dry_table(vec![text_column("code")]), ddl),
        &bosc_runtime::SchemaSyncOptions { allow_destructive: false, dry_run: false },
    )
    .await
    .expect("create table");
    sqlx::query("INSERT INTO public.zz_proof_dry (code) VALUES ('KEEP')")
        .execute(&pool)
        .await
        .expect("insert row");

    let add = bosc_runtime::SchemaSync::sync(
        &pool,
        &dry_request(dry_table(vec![text_column("code"), text_column("extra")]), ddl),
        &bosc_runtime::SchemaSyncOptions { allow_destructive: false, dry_run: true },
    )
    .await
    .expect("add preview");
    assert!(add.steps.iter().any(|step| step.action == "add_column"));
    let extra_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns WHERE table_name = 'zz_proof_dry' AND column_name = 'extra'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(extra_before, 0);

    bosc_runtime::SchemaSync::sync(
        &pool,
        &dry_request(dry_table(vec![text_column("code"), text_column("extra")]), ddl),
        &bosc_runtime::SchemaSyncOptions { allow_destructive: false, dry_run: false },
    )
    .await
    .expect("add column");

    let drop = bosc_runtime::SchemaSync::sync(
        &pool,
        &dry_request(dry_table(vec![text_column("code")]), ddl),
        &bosc_runtime::SchemaSyncOptions { allow_destructive: false, dry_run: true },
    )
    .await
    .expect("drop preview");
    assert!(drop.blocked.iter().any(|step| step.action == "drop_column"));
    let extra_still: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns WHERE table_name = 'zz_proof_dry' AND column_name = 'extra'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(extra_still, 1);

    bosc_runtime::SchemaSync::sync(
        &pool,
        &dry_request(dry_table(vec![text_column("code")]), ddl),
        &bosc_runtime::SchemaSyncOptions { allow_destructive: true, dry_run: false },
    )
    .await
    .expect("drop column");
    let kept: String = sqlx::query_scalar("SELECT code FROM public.zz_proof_dry")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, "KEEP");
    let extra_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns WHERE table_name = 'zz_proof_dry' AND column_name = 'extra'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(extra_after, 0);
    let _ = sqlx::query("DROP TABLE IF EXISTS public.zz_proof_dry CASCADE")
        .execute(&pool)
        .await;
}

#[tokio::test]
async fn uninstall_names_a_package_that_depends_on_it() {
    let Some(pool) = pool().await else {
        eprintln!("no PostgreSQL URL; skipping package dependency test");
        return;
    };
    let ready: bool = sqlx::query_scalar("SELECT to_regclass('_bos_meta_packages') IS NOT NULL")
        .fetch_one(&pool)
        .await
        .unwrap_or(false);
    if !ready {
        eprintln!("package catalog is not provisioned; skipping");
        return;
    }
    let _ = sqlx::query(
        r#"ALTER TABLE IF EXISTS "_bos_meta_packages" ADD COLUMN IF NOT EXISTS "dependencies" JSONB NOT NULL DEFAULT '[]'::jsonb"#,
    )
    .execute(&pool)
    .await;
    let _ = sqlx::query(r#"DELETE FROM "_bos_meta_objects" WHERE package_name IN ('zz.proof.base', 'zz.proof.child')"#)
        .execute(&pool)
        .await;
    let _ = sqlx::query(r#"DELETE FROM "_bos_meta_packages" WHERE package_id IN ('zz.proof.base', 'zz.proof.child')"#)
        .execute(&pool)
        .await;
    sqlx::query(
        r#"INSERT INTO "_bos_meta_packages" (package_id, name, version, publisher, status, checksum, dependencies)
           VALUES ('zz.proof.base', 'Base', '1.0.0', 'BOS', 'active', '', '[]'::jsonb),
                  ('zz.proof.child', 'Child', '1.0.0', 'BOS', 'active', '', '["zz.proof.base"]'::jsonb)"#,
    )
    .execute(&pool)
    .await
    .expect("insert packages");
    insert_object(&pool, "enum", "ZzProofBaseEnum", "zz.proof.base", serde_json::json!({"name": "ZzProofBaseEnum", "members": []})).await;

    let refused = MetaManager::uninstall_package(&pool, "zz.proof.base", true, false)
        .await
        .expect("uninstall refusal");
    assert!(!refused.deleted);
    assert!(
        refused.dependents.iter().any(|item| item.contains("zz.proof.child")),
        "{:?}",
        refused.dependents
    );

    sqlx::query(r#"DELETE FROM "_bos_meta_packages" WHERE package_id = 'zz.proof.child'"#)
        .execute(&pool)
        .await
        .unwrap();
    let removed = MetaManager::uninstall_package(&pool, "zz.proof.base", true, false)
        .await
        .expect("uninstall after the dependent package is gone");
    assert!(removed.deleted, "{:?}", removed.dependents);
    let _ = sqlx::query(r#"DELETE FROM "_bos_meta_packages" WHERE package_id IN ('zz.proof.base', 'zz.proof.child')"#)
        .execute(&pool)
        .await;
}
