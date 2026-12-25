//! Iteration-2 Phase C tests (RES-01, L1-5, L1-9, L1-8, DBI-01, DBI-02, RES-03).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;
use bosc_runtime::{
    BosEngine, NodeConfig, SessionContext, create_node_router,
    db_session::DbSession, quickjs_engine::QuickJsEngine,
};
use uuid::Uuid;

fn safe_test_config() -> NodeConfig {
    let mut cfg = NodeConfig::default();
    cfg.network.cors_origins = vec!["http://localhost:3000".to_string()];
    if let Ok(url) = std::env::var("BOS_TEST_DATABASE_URL") {
        cfg.database.url = url;
    } else {
        cfg.database.url = "postgresql://postgres:postgres@127.0.0.1:5432/postgres".to_string();
    }
    cfg
}

fn super_ctx() -> SessionContext {
    SessionContext {
        tenant_id: Uuid::nil(),
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    }
}

async fn router_gate() -> tokio::sync::MutexGuard<'static, ()> {
    static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    GATE.lock().await
}

/// C01: /api/health/live and /api/health/ready endpoints
#[tokio::test]
async fn c01_health_live_and_ready_probes() {
    let _gate = router_gate().await;
    let cfg = safe_test_config();
    let engine = BosEngine::connect(&cfg.database.url).await.expect("connect");
    let router = create_node_router(engine, cfg);

    // 1. /api/health/live (Liveness probe - immediate 200)
    let req = Request::builder()
        .uri("/api/health/live")
        .method("GET")
        .body(Body::empty())
        .expect("build request");

    let res = router.clone().oneshot(req).await.expect("execute request");
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.expect("bytes");
    let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(json["status"], "alive");

    // 2. /api/health/ready (Readiness probe - DB SELECT 1 check)
    let req2 = Request::builder()
        .uri("/api/health/ready")
        .method("GET")
        .body(Body::empty())
        .expect("build request");

    let res2 = router.clone().oneshot(req2).await.expect("execute request");
    assert_eq!(res2.status(), StatusCode::OK);
    let body2 = axum::body::to_bytes(res2.into_body(), usize::MAX).await.expect("bytes");
    let json2: serde_json::Value = serde_json::from_slice(&body2).expect("json");
    assert_eq!(json2["status"], "ready");
    assert_eq!(json2["database"], "up");
}

/// C02: BosEngine::connect_with_config pool knobs
#[tokio::test]
async fn c02_pool_configuration_knobs() {
    let mut db_cfg = safe_test_config().database;
    db_cfg.min_pool_size = 2;
    db_cfg.max_pool_size = 10;
    db_cfg.connection_timeout_seconds = 5;
    db_cfg.idle_timeout_seconds = 300;
    db_cfg.max_lifetime_seconds = 900;

    let engine = BosEngine::connect_with_config(&db_cfg).await.expect("connect with config");
    let pool = engine.pool().await;
    assert!(pool.size() >= 2);
    assert!(pool.size() <= 10);
}

/// C03: Concurrency limit & shed load returns 429 Too Many Requests with Retry-After header
#[tokio::test]
async fn c03_concurrency_limit_and_shed_load() {
    let _gate = router_gate().await;
    let mut cfg = safe_test_config();
    cfg.database.max_pool_size = 5;
    let engine = BosEngine::connect(&cfg.database.url).await.expect("connect");
    let router = create_node_router(engine, cfg);

    // Exhaust semaphore completely
    let sem = bosc_runtime::get_concurrency_semaphore(5);
    let mut permits = Vec::new();
    while let Ok(p) = sem.try_acquire() {
        permits.push(p);
    }

    // Now the next request must be rejected with 429 Too Many Requests
    let req = Request::builder()
        .uri("/api/health/ready")
        .method("GET")
        .body(Body::empty())
        .expect("build request");

    let res = router.oneshot(req).await.expect("execute request");
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        res.headers().get("retry-after").and_then(|h| h.to_str().ok()),
        Some("5")
    );
    let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.expect("bytes");
    let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(json["code"], "CONCURRENCY_LIMIT_EXCEEDED");

    // Free permits
    drop(permits);
}

/// C04: Timeouts initialized in DbSession::begin
#[tokio::test]
async fn c04_timeouts_set_local() {
    let cfg = safe_test_config();
    let engine = BosEngine::connect(&cfg.database.url).await.expect("connect");
    let pool = engine.pool().await;

    let session = DbSession::begin(&pool).await.expect("session begin");
    let mut conn = session.conn().await.expect("acquire connection");

    let stmt_timeout: String = sqlx::query_scalar("SHOW statement_timeout")
        .fetch_one(&mut *conn)
        .await
        .expect("fetch stmt_timeout");
    let lock_timeout: String = sqlx::query_scalar("SHOW lock_timeout")
        .fetch_one(&mut *conn)
        .await
        .expect("fetch lock_timeout");

    assert_eq!(stmt_timeout, "15s");
    assert_eq!(lock_timeout, "5s");
}

/// C05: Fail closed for advisory locks without session, and is_immutable_ledger
#[tokio::test]
async fn c05_fail_closed_advisory_lock_and_immutable_ledger() {
    let cfg = safe_test_config();
    let engine = BosEngine::connect(&cfg.database.url).await.expect("connect");

    // 1. is_immutable_ledger returns Result<bool, RuntimeError>
    let res = engine.is_immutable_ledger("NonExistentLedgerTable").await;
    assert!(res.is_ok());
    assert_eq!(res.unwrap(), false);

    // 2. Advisory lock without active DbSession transaction fails closed
    let qjs = QuickJsEngine::new().expect("quickjs");
    let js = r#"
        export class TestLock {
            static onRun(rec, ctx) {
                // Should throw because no DbSession is mounted
                rec.locked = ctx.lock.advisory("test_key_fail_closed");
            }
        }
        export default TestLock;
    "#;
    let bytecode = bosc_analyzer::BytecodeCompiler::compile_js_to_bytecode("TestLock", js)
        .expect("compile");
    let mut rec = serde_json::json!({});
    let mut logs = Vec::new();

    // Must fail closed because there's no active database session
    let outcome = qjs.execute_trigger_with_bytecode(
        "TestTable",
        "onRun",
        "",
        Some(&bytecode),
        &mut rec,
        None,
        &super_ctx(),
        None,
        &mut logs,
    );
    assert!(outcome.is_err(), "Advisory lock without DB session must fail closed!");
}

/// C06: HTTP lock_record is prohibited and returns 410 GONE
#[tokio::test]
async fn c06_http_lock_record_prohibited() {
    let _gate = router_gate().await;
    let cfg = safe_test_config();
    let engine = BosEngine::connect(&cfg.database.url).await.expect("connect");
    let test_token = "c06_test_lock_token".to_string();
    engine.cache_session(test_token.clone(), super_ctx(), 3600);
    let router = create_node_router(engine, cfg);

    let id = Uuid::new_v4();
    let req = Request::builder()
        .uri(&format!("/api/entities/Customer/{}/lock", id))
        .method("POST")
        .header("authorization", format!("Bearer {}", test_token))
        .body(Body::empty())
        .expect("build request");

    let res = router.oneshot(req).await.expect("execute request");
    assert_eq!(res.status(), StatusCode::GONE);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.expect("bytes");
    let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(json["code"], "HTTP_LOCK_PROHIBITED");
}

/// C08: Per-request SQL statement governor
#[tokio::test]
async fn c08_statement_governor_limit() {
    let cfg = safe_test_config();
    let engine = BosEngine::connect(&cfg.database.url).await.expect("connect");
    let pool = engine.pool().await;

    // Set budget to 3 statements
    unsafe {
        std::env::set_var("BOS_MAX_SQL_STATEMENTS", "3");
    }

    let session = DbSession::begin(&pool).await.expect("begin");
    assert_eq!(session.max_statements(), 3);

    // Stmt 1
    let mut c1 = session.conn().await.expect("stmt 1");
    let _: i32 = sqlx::query_scalar("SELECT 1").fetch_one(&mut *c1).await.expect("s1");
    drop(c1);

    // Stmt 2
    let mut c2 = session.conn().await.expect("stmt 2");
    let _: i32 = sqlx::query_scalar("SELECT 2").fetch_one(&mut *c2).await.expect("s2");
    drop(c2);

    // Stmt 3 (limit reached)
    let mut c3 = session.conn().await.expect("stmt 3");
    let _: i32 = sqlx::query_scalar("SELECT 3").fetch_one(&mut *c3).await.expect("s3");
    drop(c3);

    // Stmt 4 (must exceed limit and fail)
    let c4_res = session.conn().await;
    assert!(c4_res.is_err(), "Exceeding SQL statement governor budget must fail!");
    let err_str = c4_res.err().unwrap().to_string();
    assert!(err_str.contains("SQL statement governor exceeded limit"));

    // Reset env var
    unsafe {
        std::env::set_var("BOS_MAX_SQL_STATEMENTS", "20");
    }
}
