//! `bos.core` must install, and first-run setup must finish, over connections that cannot bypass row
//! security. A schema that was not applied must never be reported as applied.
//!
//! Needs `BOS_TEST_DATABASE_URL` (a role allowed to create databases and roles); skipped without it.

use bosc_runtime::{
    BosEngine, CompileScriptRequest, CompileScriptResponse, FirstRunProvisionRequest, PackageManager,
};
use sqlx::{ConnectOptions, PgPool, postgres::PgConnectOptions, postgres::PgPoolOptions};
use std::str::FromStr;
use uuid::Uuid;

/// A throwaway database owned by a throwaway login without superuser or BYPASSRLS.
struct PlainDb {
    admin: PgPool,
    name: String,
    url: PgConnectOptions,
    engine: BosEngine,
}

impl PlainDb {
    async fn create() -> Option<Self> {
        let Ok(admin_url) = std::env::var("BOS_TEST_DATABASE_URL") else {
            eprintln!("BOS_TEST_DATABASE_URL is not set; skipping plain role install test");
            return None;
        };
        let admin = PgPoolOptions::new()
            .max_connections(1)
            .connect(&admin_url)
            .await
            .expect("connect admin");
        let may_create_roles: bool = sqlx::query_scalar(
            "SELECT rolsuper OR rolcreaterole FROM pg_roles WHERE rolname = current_user",
        )
        .fetch_one(&admin)
        .await
        .expect("role check");
        if !may_create_roles {
            eprintln!("the test role may not create roles; skipping plain role install test");
            return None;
        }
        let name = format!("bos_it_{}", Uuid::new_v4().simple());
        let password = Uuid::new_v4().simple().to_string();
        for sql in [
            format!("CREATE ROLE \"{name}\" LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '{password}'"),
            format!("GRANT \"{name}\" TO CURRENT_USER"),
            format!("CREATE DATABASE \"{name}\" OWNER \"{name}\""),
        ] {
            sqlx::query(&sql).execute(&admin).await.expect("create role and database");
        }
        let url = PgConnectOptions::from_str(&admin_url)
            .expect("admin url")
            .username(&name)
            .password(&password)
            .database(&name);
        let engine = BosEngine::connect(url.to_url_lossy().as_str()).await.expect("connect as plain role");
        engine
            .provision_system(Some("shared_rls"))
            .await
            .expect("provision kernel");
        Some(Self { admin, name, url, engine })
    }

    async fn apply(&self, script: String) -> CompileScriptResponse {
        self.engine
            .compile_script(CompileScriptRequest {
                script,
                scripts: Vec::new(),
                package_name: Some("it.pkg".to_string()),
                apply: true,
                allow_destructive: false,
            })
            .await
            .expect("compile")
    }

    async fn drop(self) {
        self.engine.pool().await.close().await;
        for sql in [
            format!("DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)", self.name),
            format!("DROP ROLE IF EXISTS \"{}\"", self.name),
        ] {
            sqlx::query(&sql).execute(&self.admin).await.expect("clean up");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn core_installs_without_bypassing_row_security() {
    let Some(db) = PlainDb::create().await else {
        return;
    };
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/bos.core");
    let mut files: Vec<_> = std::fs::read_dir(core)
        .expect("bos.core")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "bos"))
        .collect();
    files.sort();
    let source = files
        .iter()
        .map(|path| std::fs::read_to_string(path).expect("bos.core source"))
        .collect::<Vec<_>>()
        .join("\n");

    let res = db.apply(source.clone()).await;
    assert!(res.success && res.applied, "{}", res.message);
    // Applying again is a no-op for the seeded rows.
    let again = db.apply(source).await;
    assert!(again.success && again.applied, "{}", again.message);

    let pool = db.engine.pool().await;
    PackageManager::seed_email_defaults(&pool, Uuid::nil()).await;

    let mut tx = pool.begin().await.expect("begin");
    let visible_without_tenant: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "core_setup""#)
        .fetch_one(&mut *tx)
        .await
        .expect("count");
    assert_eq!(visible_without_tenant, 0, "row security must really apply to this role");
    sqlx::query("SELECT set_config('bos.current_tenant_id', $1, true)")
        .bind(Uuid::nil().to_string())
        .execute(&mut *tx)
        .await
        .expect("tenant");
    for table in ["core_setup", "auth_setup", "email_setup"] {
        let rows: i64 = sqlx::query_scalar(&format!(r#"SELECT COUNT(*) FROM "{table}""#))
            .fetch_one(&mut *tx)
            .await
            .expect("count");
        assert_eq!(rows, 1, "{table} needs exactly one PRIMARY row");
    }
    let templates: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "email_template""#)
        .fetch_one(&mut *tx)
        .await
        .expect("count");
    assert!(templates > 0, "built-in email templates must be seeded");
    tx.commit().await.expect("commit");
    db.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_schema_change_is_not_reported_as_applied() {
    let Some(db) = PlainDb::create().await else {
        return;
    };
    // A view of the same name makes the table's DDL fail.
    sqlx::query("CREATE VIEW \"it_blocked\" AS SELECT 1 AS x")
        .execute(&db.engine.pool().await)
        .await
        .expect("view");
    let res = db
        .apply("table ItBlocked { code: String(20) { notNull = true; }; primaryKey(code); }".to_string())
        .await;
    assert!(!res.success, "{}", res.message);
    assert!(!res.applied, "{}", res.message);
    assert!(res.message.contains("database structure was not updated"), "{}", res.message);
    db.drop().await;
}

fn first_run_request() -> FirstRunProvisionRequest {
    serde_json::from_value(serde_json::json!({
        "storage_strategy": "shared_rls",
        "storage_strategy_confirmed": true,
        "import_base_packages": true,
        "tenant_code": "ACME",
        "tenant_name": "Acme",
        "company_code": "MAIN",
        "company_name": "Main",
        "company_template": "setup_only",
        "base_currency": "USD",
        "admin_username": "admin",
        "admin_password": format!("Aa1!{}", Uuid::new_v4().simple()),
        "admin_email": "admin@example.com",
    }))
    .expect("request")
}

/// Provision through `engine` and check the workspace is usable, owned by its tenant and sealed.
async fn assert_first_run(engine: &BosEngine, owner: &PgPool) {
    let session = engine
        .first_run_provision(first_run_request())
        .await
        .expect("first-run provision");
    assert_eq!(session["authenticated"], serde_json::json!(true));

    let state = bosc_runtime::auth_guard::identity_state(engine).await;
    assert!(!state.needs_bootstrap(), "a finished workspace must not look unclaimed");
    let claimed: bool = sqlx::query_scalar(
        r#"SELECT "setup_claimed_at" IS NOT NULL FROM "_bos_sys_info" WHERE "id" = 'core'"#,
    )
    .fetch_one(owner)
    .await
    .expect("claim");
    assert!(claimed, "setup must be sealed in the database");
    assert!(engine.first_run_provision(first_run_request()).await.is_err());

    let tenant: Uuid = sqlx::query_scalar(r#"SELECT "tenant_id" FROM "_bos_tenants" WHERE "code" = 'ACME'"#)
        .fetch_one(owner)
        .await
        .expect("tenant");
    let mut tx = owner.begin().await.expect("begin");
    sqlx::query("SELECT set_config('bos.current_tenant_id', $1, true)")
        .bind(tenant.to_string())
        .execute(&mut *tx)
        .await
        .expect("context");
    for table in ["tenant", "user", "core_setup", "auth_setup", "email_setup"] {
        let rows: i64 = sqlx::query_scalar(&format!(
            r#"SELECT COUNT(*) FROM "{table}" WHERE "_tenant_id" = $1"#
        ))
        .bind(tenant)
        .fetch_one(&mut *tx)
        .await
        .expect("count");
        assert_eq!(rows, 1, "{table} must hold one row of the new tenant");
    }
    tx.commit().await.expect("commit");
    let unforced: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pg_class WHERE relrowsecurity AND NOT relforcerowsecurity",
    )
    .fetch_one(owner)
    .await
    .expect("force check");
    assert_eq!(unforced, 0, "row security must stay forced on every table");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_run_setup_works_for_a_single_plain_role() {
    let Some(db) = PlainDb::create().await else {
        return;
    };
    // bos.core is already there, with placeholder rows that belong to no tenant yet.
    let bundle = bosc_runtime::DatabaseManager::load_base_package_bundle("bos.core")
        .await
        .expect("bos.core bundle");
    db.engine.install_package(bundle, false).await.expect("install");
    let pool = db.engine.pool().await;
    assert_first_run(&db.engine, &pool).await;
    drop(pool);
    db.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_run_setup_uses_the_owner_connection() {
    let Some(db) = PlainDb::create().await else {
        return;
    };
    // The app role may only read and write rows, like `bos_app` from init-db.sh.
    let app = format!("{}_app", db.name);
    let password = Uuid::new_v4().simple().to_string();
    sqlx::query(&format!(
        "CREATE ROLE \"{app}\" LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '{password}'"
    ))
    .execute(&db.admin)
    .await
    .expect("app role");
    let owner = db.engine.pool().await;
    for sql in [
        format!("GRANT USAGE ON SCHEMA public TO \"{app}\""),
        format!("GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO \"{app}\""),
        format!("GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO \"{app}\""),
        format!("ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO \"{app}\""),
        format!("ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO \"{app}\""),
    ] {
        sqlx::query(&sql).execute(&owner).await.expect("grant");
    }
    let app_url = db.url.clone().username(&app).password(&password);
    let engine = BosEngine::connect_with_config(&bosc_runtime::node_config::DatabaseSection {
        url: app_url.to_url_lossy().to_string(),
        owner_url: Some(db.url.to_url_lossy().to_string()),
        ..Default::default()
    })
    .await
    .expect("connect app and owner");
    assert_first_run(&engine, &owner).await;

    engine.pool().await.close().await;
    engine.get_owner_pool().await.close().await;
    sqlx::query(&format!("DROP OWNED BY \"{app}\""))
        .execute(&owner)
        .await
        .ok();
    drop(owner);
    let admin = db.admin.clone();
    db.drop().await;
    sqlx::query(&format!("DROP ROLE IF EXISTS \"{app}\""))
        .execute(&admin)
        .await
        .expect("drop app role");
}
