//! Regressions for authorization bypasses: role preview, raw SQL, masked-field filters, related
//! records and unreadable security policies.
//!
//! Database checks need `BOS_TEST_DATABASE_URL` (a role allowed to create databases) and are
//! skipped without it. Each uses its own throwaway database.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bosc_runtime::{
    BosEngine, CompileScriptRequest, EntityQueryParams, NodeConfig, QueryRequest, RuntimeError,
    SessionContext, create_node_router,
};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

fn session(roles: &[&str]) -> SessionContext {
    SessionContext {
        tenant_id: Uuid::new_v4(),
        company_id: Uuid::new_v4(),
        user_id: Uuid::new_v4(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
    }
}

fn router(engine: BosEngine) -> axum::Router {
    let mut cfg = NodeConfig::default();
    cfg.network.cors_origins = vec!["http://localhost:3000".to_string()];
    create_node_router(engine, cfg)
}

async fn send(router: &axum::Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = router.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let body = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn preview_header_cannot_raise_rights() {
    let engine = BosEngine::test_engine().expect("test engine");
    engine.cache_session("designer".into(), session(&["PageDesigner"]), 3600);
    engine.cache_session("super".into(), session(&["SUPER"]), 3600);
    let router = router(engine);

    for token in ["designer", "super"] {
        for role in ["PLATFORM_SUPER", "Admin", "system"] {
            let req = Request::get("/api/databases")
                .header("authorization", format!("Bearer {token}"))
                .header("x-bos-preview-role", role)
                .body(Body::empty())
                .unwrap();
            let (status, body) = send(&router, req).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{token} as {role}: {body}");
            assert_eq!(body["code"], "PREVIEW_ROLE_FORBIDDEN", "{token} as {role}: {body}");
        }
    }
}

#[tokio::test]
async fn raw_sql_endpoint_is_platform_only() {
    let engine = BosEngine::test_engine().expect("test engine");
    engine.cache_session("user".into(), session(&["User"]), 3600);
    engine.cache_session("admin".into(), session(&["Admin"]), 3600);
    let router = router(engine);

    for token in ["user", "admin"] {
        let req = Request::post("/api/v1/query/pipelined")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(r#"{"queries":[{"sql":"SELECT 1"}]}"#))
            .unwrap();
        let (status, body) = send(&router, req).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{token}: {body}");
        assert_eq!(body["required_capability"], "PlatformAdmin", "{token}: {body}");
    }
}

struct TestDb {
    admin_url: String,
    name: String,
    engine: BosEngine,
}

impl TestDb {
    async fn create() -> Option<Self> {
        let Ok(admin_url) = std::env::var("BOS_TEST_DATABASE_URL") else {
            eprintln!("BOS_TEST_DATABASE_URL is not set; skipping database integration test");
            return None;
        };
        let name = format!("bos_it_{}", Uuid::new_v4().simple());
        let admin = PgPoolOptions::new()
            .max_connections(1)
            .connect(&admin_url)
            .await
            .expect("connect admin");
        sqlx::query(&format!("CREATE DATABASE \"{name}\""))
            .execute(&admin)
            .await
            .expect("create database");
        admin.close().await;
        let base = admin_url.split('?').next().unwrap_or(&admin_url);
        let prefix = &base[..base
            .rfind('/')
            .expect("database URL must contain a database name")];
        let engine = BosEngine::connect(&format!("{prefix}/{name}"))
            .await
            .expect("connect test database");
        engine
            .provision_system(Some("shared_rls"))
            .await
            .expect("provision kernel");
        Some(Self {
            admin_url,
            name,
            engine,
        })
    }

    async fn apply(&self, script: String) {
        let res = self
            .engine
            .compile_script(CompileScriptRequest {
                script,
                scripts: Vec::new(),
                package_name: Some("it.pkg".to_string()),
                apply: true,
                allow_destructive: false,
            })
            .await
            .expect("apply script");
        assert!(res.success, "apply script: {:?}", res.diagnostics);
    }

    async fn exec(&self, sql: &str) {
        sqlx::raw_sql(sql)
            .execute(&self.engine.pool().await)
            .await
            .expect(sql);
    }

    async fn drop(self) {
        self.engine.pool().await.close().await;
        let admin = PgPoolOptions::new()
            .max_connections(1)
            .connect(&self.admin_url)
            .await
            .expect("connect admin");
        sqlx::query(&format!(
            "DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)",
            self.name
        ))
        .execute(&admin)
        .await
        .expect("drop database");
        admin.close().await;
    }
}

const TABLES: &str = r#"
    table ItGateway {
        dataPerCompany = false;
        code: String(20) { notNull = true; };
        apiKey: String(80);
        primaryKey(code);
    }
"#;

fn refused<T: std::fmt::Debug>(what: &str, result: Result<T, RuntimeError>) {
    assert!(
        matches!(result, Err(RuntimeError::SecurityError(_))),
        "{what} must be refused: {result:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn masked_fields_cannot_be_probed_through_filters_or_sorts() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    db.apply(TABLES.to_string()).await;
    let ctx = session(&["Admin"]);
    db.engine
        .insert_record("ItGateway", json!({ "code": "G1", "apiKey": "topsecret" }), &ctx)
        .await
        .expect("insert");

    let list = |filter: Option<&str>, sort: Option<&str>| EntityQueryParams {
        filter: filter.map(str::to_string),
        sort: sort.map(str::to_string),
        ..Default::default()
    };
    let allowed = db
        .engine
        .query_records_paginated("ItGateway", &list(Some(r#"{"code":"G1"}"#), Some("-code")), &ctx)
        .await
        .expect("ordinary filter and sort still work");
    assert_eq!(allowed.records.len(), 1);
    assert!(!allowed.records[0].to_string().contains("topsecret"));

    for (filter, sort) in [
        (Some(r#"{"apiKey":"tops"}"#), None),
        (Some(r#"{"api_key":{"$contains":"tops"}}"#), None),
        (Some(r#"{"API_KEY":{"$ne":null}}"#), None),
        (None, Some("-apiKey")),
        (None, Some("code,api_key:desc")),
        (None, Some("+api_key desc")),
    ] {
        let params = list(filter, sort);
        refused(
            &format!("{filter:?} {sort:?}"),
            db.engine.query_records_paginated("ItGateway", &params, &ctx).await,
        );
        refused(
            &format!("stream {filter:?} {sort:?}"),
            db.engine.query_records_stream_json("ItGateway", &params, &ctx).await,
        );
    }

    for body in [
        json!({ "entity": "ItGateway", "filter": { "apiKey": { "$like": "t%" } } }),
        json!({ "entity": "ItGateway", "orderBy": [{ "field": "apiKey", "desc": true }] }),
    ] {
        let req: QueryRequest = serde_json::from_value(body.clone()).expect("query request");
        refused(&body.to_string(), db.engine.execute_query(&req, &ctx).await);
    }
    db.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn related_records_need_their_own_read_permission() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    db.apply(format!(
        "{TABLES}\n table ItNote {{ dataPerCompany = false; code: String(20) {{ notNull = true; }}; primaryKey(code); }}\n\
         permissionset ItReader {{ permissions = {{ ItNote = R; }}; }}"
    ))
    .await;
    db.engine
        .cache_session("reader".into(), session(&["ItReader"]), 3600);
    let router = router(db.engine.clone());
    let query = |body: Value| {
        Request::post("/api/query")
            .header("authorization", "Bearer reader")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };

    let (status, body) = send(&router, query(json!({ "entity": "ItNote" }))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let include = json!({
        "entity": "ItNote",
        "include": [{ "relation": "g", "entity": "ItGateway", "foreignKey": "_id" }]
    });
    let (status, body) = send(&router, query(include)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["entity"], "ItGateway", "{body}");
    drop(router);
    db.drop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreadable_security_policies_fail_closed_and_are_not_cached() {
    let Some(db) = TestDb::create().await else {
        return;
    };
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/bos.core/05_rbac_and_menus.bos");
    let source = std::fs::read_to_string(core)
        .expect("bos.core RBAC source")
        .replace("\r\n", "\n");
    // Only the policy tables and their enums: the rest of the file depends on other bos.core files.
    let policy_objects: String = source
        .split_inclusive("\n}\n")
        .filter(|chunk| {
            chunk
                .lines()
                .find(|l| l.starts_with("table ") || l.starts_with("enum "))
                .is_some_and(|l| {
                    l.starts_with("enum Sec")
                        || l.starts_with("table SecurityPolic")
                        || l.starts_with("table SecurityBinding")
                })
        })
        .collect();
    db.apply(format!(
        "{policy_objects}\n{TABLES}\n permissionset ItReader {{ permissions = {{ ItGateway = R; }}; }}"
    ))
    .await;
    let ctx = session(&["ItReader"]);

    // The policy query is valid against the shipped schema and finds nothing to apply.
    assert!(
        db.engine
            .check_permission(&ctx, "ItGateway", "read")
            .await
            .expect("healthy policy lookup")
    );

    let other = SessionContext {
        user_id: Uuid::new_v4(),
        ..ctx.clone()
    };
    db.exec("ALTER TABLE security_binding RENAME TO security_binding_off")
        .await;
    for _ in 0..2 {
        let result = db.engine.check_permission(&other, "ItGateway", "read").await;
        assert!(result.is_err(), "a failed policy lookup must not grant access: {result:?}");
    }
    assert!(db.engine.get_excluded_fields(&other, "ItGateway").await.is_err());

    // The failure was not cached, so access recovers with the table.
    db.exec("ALTER TABLE security_binding_off RENAME TO security_binding")
        .await;
    assert!(
        db.engine
            .check_permission(&other, "ItGateway", "read")
            .await
            .expect("recovered")
    );
    db.drop().await;
}

/// The policy query must be valid against the complete shipped schema: it now fails closed, so a
/// broken query would lock every non-administrator out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn policies_apply_on_the_full_core_schema() {
    let Some(db) = TestDb::create().await else {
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
    db.apply(source).await;
    db.apply(TABLES.to_string()).await;

    let ctx = session(&["Clerk"]);
    assert!(
        !db.engine
            .check_permission(&ctx, "ItGateway", "read")
            .await
            .expect("policy lookup without bindings")
    );

    db.exec(&format!(
        r#"
        INSERT INTO "security_policy" ("_tenant_id", "code", "name", "is_muting", "is_active")
            VALUES ('{t}', 'ITP', 'It', false, true);
        INSERT INTO "security_policy_rule" ("_tenant_id", "id", "policy_code", "object_name", "actions", "exclude_fields")
            VALUES ('{t}', 'ITP-1', 'ITP', 'ItGateway', 'R', 'code');
        INSERT INTO "security_binding" ("_tenant_id", "id", "tenant_id", "company_code", "subject_type", "subject_id", "policy_code", "is_active")
            VALUES ('{t}', 'ITB-1', '*', '*', 'Role', 'clerk', 'ITP', true);
        "#,
        t = ctx.tenant_id,
    ))
    .await;
    // Another tenant's `*` binding never reaches this tenant's users, or the other way round.
    assert!(
        !db.engine
            .check_permission(&session(&["Clerk"]), "ItGateway", "read")
            .await
            .expect("other tenant lookup")
    );
    let bound = SessionContext {
        user_id: Uuid::new_v4(),
        ..ctx
    };
    assert!(
        db.engine
            .check_permission(&bound, "ItGateway", "read")
            .await
            .expect("bound policy lookup")
    );
    let excluded = db
        .engine
        .get_excluded_fields(&bound, "ItGateway")
        .await
        .expect("excluded fields");
    assert!(excluded.iter().any(|f| f == "code"), "{excluded:?}");

    // Every way to scope a binding: tenant code, company code, user name and user group.
    let ids = SessionContext {
        user_id: Uuid::new_v4(),
        ..bound.clone()
    };
    db.exec(&format!(
        r#"
        INSERT INTO "_bos_tenants" ("tenant_id", "code", "name", "is_active") VALUES ('{t}', 'ITT', 'It', true);
        INSERT INTO "company" ("_id", "_tenant_id", "code", "name") VALUES ('{c}', '{t}', 'ITC', 'It');
        INSERT INTO "user" ("_id", "_tenant_id", "username", "password_hash", "full_name", "email") VALUES ('{u}', '{t}', 'ituser', 'unused', 'It', 'it@example.test');
        INSERT INTO "user_group" ("_tenant_id", "code", "name") VALUES ('{t}', 'ITG', 'It');
        INSERT INTO "user_group_member" ("_tenant_id", "group_code", "username") VALUES ('{t}', 'ITG', 'ituser');
        "#,
        t = ids.tenant_id,
        c = ids.company_id,
        u = ids.user_id,
    ))
    .await;
    for (tenant, company, subject_type, subject, allowed) in [
        ("ITT", "ITC", "User", "ituser", true),
        ("*", "*", "UserGroup", "ITG", true),
        ("OTHER", "*", "User", "ituser", false),
        ("*", "OTHER", "User", "ituser", false),
        ("*", "*", "User", "someone", false),
    ] {
        db.exec(&format!(
            r#"UPDATE "security_binding" SET "tenant_id" = '{tenant}', "company_code" = '{company}',
               "subject_type" = '{subject_type}', "subject_id" = '{subject}' WHERE "id" = 'ITB-1'"#
        ))
        .await;
        // A distinct role name gives each case its own policy cache entry.
        let caller = SessionContext {
            roles: vec![format!("r-{tenant}-{company}-{subject_type}-{subject}")],
            ..ids.clone()
        };
        let got = db
            .engine
            .check_permission(&caller, "ItGateway", "read")
            .await
            .expect("scoped policy lookup");
        assert_eq!(got, allowed, "{tenant}/{company}/{subject_type}/{subject}");
    }

    // A field hidden by policy is refused as a filter for this role.
    let params = EntityQueryParams {
        filter: Some(r#"{"code":"G1"}"#.to_string()),
        ..Default::default()
    };
    refused(
        "policy-excluded filter",
        db.engine.query_records_paginated("ItGateway", &params, &bound).await,
    );
    db.drop().await;
}
