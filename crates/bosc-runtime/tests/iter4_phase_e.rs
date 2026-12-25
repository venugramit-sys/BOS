//! Iteration-3 Phase E tests (DBI-03, DBI-06, DBI-07, L2-6).

use bosc_runtime::{
    is_deadlock_or_serialization_error, report_engine::amount_to_words_decimal,
    BosEngine, NodeConfig, RuntimeError, SessionContext,
};
use rust_decimal::Decimal;
use std::str::FromStr;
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
        tenant_id: Uuid::new_v4(),
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    }
}

/// E02: is_deadlock_or_serialization_error classifies 40P01 and 40001
#[test]
fn e02_deadlock_and_serialization_detection() {
    let err_deadlock = RuntimeError::Internal("Query failed: 40P01 deadlock detected".to_string());
    assert!(is_deadlock_or_serialization_error(&err_deadlock));

    let err_serialization = RuntimeError::TransactionError("could not serialize access due to concurrent update (40001)".to_string());
    assert!(is_deadlock_or_serialization_error(&err_serialization));

    let err_normal = RuntimeError::NotFound("Customer".to_string(), "CUST001".to_string());
    assert!(!is_deadlock_or_serialization_error(&err_normal));
}

/// E03: amount_to_words_decimal handles exact precision without float rounding artifacts
#[test]
fn e03_exact_decimal_words() {
    let amount_usd = Decimal::from_str("1250.50").unwrap();
    let words_usd = amount_to_words_decimal(amount_usd, Some("USD"));
    assert_eq!(
        words_usd,
        "One Thousand Two Hundred Fifty Dollars and Fifty Cents Only"
    );

    let amount_inr = Decimal::from_str("125000.50").unwrap();
    let words_inr = amount_to_words_decimal(amount_inr, Some("INR"));
    assert_eq!(
        words_inr,
        "One Lakh Twenty-Five Thousand Rupees and Fifty Paises Only"
    );

    let zero = Decimal::from_str("0.00").unwrap();
    assert_eq!(amount_to_words_decimal(zero, Some("USD")), "Zero Dollars Only");
}

/// E02 & E04: Idempotency table and replay verification
#[tokio::test]
async fn e02_and_e04_idempotency_storage_and_replay() {
    let cfg = safe_test_config();
    let engine = BosEngine::connect(&cfg.database.url).await.expect("connect");
    let ctx = super_ctx();

    // Ensure _bos_idempotency table exists
    let pool = engine.pool().await;
    let _ = sqlx::query(
        r#"CREATE TABLE IF NOT EXISTS "_bos_idempotency" (
            "tenant_id" UUID NOT NULL,
            "idempotency_key" VARCHAR(255) NOT NULL,
            "request_hash" VARCHAR(64) NOT NULL,
            "response_status" INT NOT NULL,
            "response_body" JSONB NOT NULL,
            "created_at" TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            PRIMARY KEY ("tenant_id", "idempotency_key")
        ) WITH (fillfactor = 70);"#
    )
    .execute(&pool)
    .await;

    let key = format!("test-idemp-{}", Uuid::new_v4());
    let req_hash = "abc123hash";
    let body = serde_json::json!({
        "success": true,
        "record_id": Uuid::new_v4().to_string(),
        "amount": "1500.75"
    });

    // 1. Initial check returns None
    let initial = engine.check_idempotency(ctx.tenant_id, &key).await.expect("check");
    assert!(initial.is_none());

    // 2. Save idempotency record
    engine.save_idempotency(ctx.tenant_id, &key, req_hash, axum::http::StatusCode::CREATED, &body)
        .await
        .expect("save");

    // 3. Replay check returns cached response status and body
    let cached = engine.check_idempotency(ctx.tenant_id, &key).await.expect("check cached");
    assert!(cached.is_some());
    let (status, cached_body) = cached.unwrap();
    assert_eq!(status, axum::http::StatusCode::CREATED);
    assert_eq!(cached_body["success"], true);
    assert_eq!(cached_body["amount"], "1500.75");
}
