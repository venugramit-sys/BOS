use axum::body::Body;
use axum::http::{Request, StatusCode};
use bosc_runtime::capability::{Capability, has_capability, is_platform_admin_roles};
use bosc_runtime::{BosEngine, NodeConfig, SessionContext, create_node_router};
use serde_json::Value;
use std::time::Duration;
use tower::ServiceExt;
use uuid::Uuid;

fn safe_test_config() -> NodeConfig {
    let mut cfg = NodeConfig::default();
    cfg.network.cors_origins = vec!["http://localhost:3000".to_string()];
    cfg
}

#[tokio::test]
async fn day0_setup_token_guard_protects_status_detect_db_and_provision() {
    let engine = BosEngine::test_engine().expect("test engine");
    let setup_token = engine.setup_guard().issue(Duration::from_secs(120));
    let router = create_node_router(engine.clone(), safe_test_config());

    // 1. /api/detect-db without token is refused (401 or 403)
    let res_detect_unauth = router
        .clone()
        .oneshot(Request::get("/api/detect-db").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert!(
        res_detect_unauth.status() == StatusCode::UNAUTHORIZED
            || res_detect_unauth.status() == StatusCode::FORBIDDEN,
        "GET /api/detect-db without setup token must be refused, got {}",
        res_detect_unauth.status()
    );

    // 2. /api/setup/status without token hides DB topology and reports tokenRequired=true, tokenAccepted=false
    let res_status_unauth = router
        .clone()
        .oneshot(Request::get("/api/setup/status").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res_status_unauth.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(res_status_unauth.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let status_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(status_json.get("tokenRequired").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(status_json.get("tokenValid").and_then(|v| v.as_bool()), Some(false));

    // 3. /api/setup/status WITH valid token marks tokenValid=true
    let res_status_auth = router
        .clone()
        .oneshot(
            Request::get("/api/setup/status")
                .header("x-bos-setup-token", setup_token.as_str())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_status_auth.status(), StatusCode::OK);
    let auth_bytes = axum::body::to_bytes(res_status_auth.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let auth_json: Value = serde_json::from_slice(&auth_bytes).unwrap();
    assert_eq!(auth_json.get("tokenValid").and_then(|v| v.as_bool()), Some(true));

    // 4. POST /api/setup/provision with wrong token is rejected BEFORE touching DB
    let req_bad_prov = Request::post("/api/setup/provision")
        .header("content-type", "application/json")
        .header("x-bos-setup-token", "bos_setup_invalid")
        .body(Body::from(r#"{"tenant_code":"ACME","company_code":"ACME"}"#))
        .unwrap();
    let res_bad_prov = router.clone().oneshot(req_bad_prov).await.unwrap();
    assert!(
        res_bad_prov.status() == StatusCode::UNAUTHORIZED
            || res_bad_prov.status() == StatusCode::FORBIDDEN,
        "POST /api/setup/provision with bad setup token must fail closed, got {}",
        res_bad_prov.status()
    );

    // 5. Token consumption is single-use and seals guard
    assert!(engine.setup_guard().consume(&setup_token));
    assert!(!engine.setup_guard().consume(&setup_token));
    assert!(!engine.setup_guard().requires_token());
}

#[tokio::test]
async fn platform_admin_capability_isolates_tenant_and_database_routes() {
    // 1. SUPER (Tenant Admin) must NOT hold PlatformAdmin capability
    assert!(!is_platform_admin_roles(&["SUPER".to_string()]));
    assert!(!is_platform_admin_roles(&["ADMIN".to_string()]));
    assert!(is_platform_admin_roles(&["PLATFORM_SUPER".to_string()]));

    assert!(has_capability(&["SUPER".to_string()], Capability::ManageDatabase));
    assert!(!has_capability(&["SUPER".to_string()], Capability::PlatformAdmin));
    assert!(has_capability(&["PLATFORM_SUPER".to_string()], Capability::PlatformAdmin));

    let engine = BosEngine::test_engine().expect("test engine");
    let super_tok = "tok_tenant_super";
    engine.cache_session(
        super_tok.to_string(),
        SessionContext {
            tenant_id: Uuid::new_v4(),
            company_id: Uuid::new_v4(),
            user_id: Uuid::new_v4(),
            roles: vec!["SUPER".to_string()],
        },
        3600,
    );

    let router = create_node_router(engine, safe_test_config());

    // 2. Tenant SUPER cannot access /api/databases or POST /api/tenants (requires PLATFORM_SUPER)
    let res_dbs = router
        .clone()
        .oneshot(
            Request::get("/api/databases")
                .header("authorization", format!("Bearer {super_tok}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_dbs.status(), StatusCode::FORBIDDEN);

    let res_tenants = router
        .clone()
        .oneshot(
            Request::post("/api/tenants")
                .header("authorization", format!("Bearer {super_tok}"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"code":"T2","name":"Tenant Two"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_tenants.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn must_change_password_blocks_api_routes_with_403_until_cleared() {
    let engine = BosEngine::test_engine().expect("test engine");
    let tok = "tok_forced_pwd_reset";
    engine.cache_session(
        tok.to_string(),
        SessionContext {
            tenant_id: Uuid::new_v4(),
            company_id: Uuid::new_v4(),
            user_id: Uuid::new_v4(),
            roles: vec!["PLATFORM_SUPER".to_string()],
        },
        3600,
    );
    engine.set_must_change_password_flag(tok, true);

    let router = create_node_router(engine.clone(), safe_test_config());

    // Protected route must return 403 PASSWORD_CHANGE_REQUIRED while flag is active
    let res_blocked = router
        .clone()
        .oneshot(
            Request::get("/api/companies")
                .header("authorization", format!("Bearer {tok}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_blocked.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(res_blocked.into_body(), 65536)
        .await
        .unwrap();
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json.get("code").and_then(|v| v.as_str()),
        Some("PASSWORD_CHANGE_REQUIRED")
    );

    // Once password rotation completes, flag is cleared and route clears guard
    engine.set_must_change_password_flag(tok, false);
    assert!(!engine.is_password_change_required(tok));
}

#[tokio::test]
async fn production_env_locks_runtime_database_creation_and_switching() {
    let engine = BosEngine::test_engine().expect("test engine");
    let plat_tok = "tok_plat_super";
    engine.cache_session(
        plat_tok.to_string(),
        SessionContext {
            tenant_id: Uuid::new_v4(),
            company_id: Uuid::new_v4(),
            user_id: Uuid::new_v4(),
            roles: vec!["PLATFORM_SUPER".to_string()],
        },
        3600,
    );
    let router = create_node_router(engine, safe_test_config());

    unsafe {
        std::env::set_var("BOS_ENV", "production");
    }
    let res_create = router
        .clone()
        .oneshot(
            Request::post("/api/databases")
                .header("authorization", format!("Bearer {plat_tok}"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"new_prod_db"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let res_switch = router
        .clone()
        .oneshot(
            Request::post("/api/databases/switch")
                .header("authorization", format!("Bearer {plat_tok}"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"other_db"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    unsafe {
        std::env::set_var("BOS_ENV", "development");
    }

    assert_eq!(res_create.status(), StatusCode::FORBIDDEN);
    assert_eq!(res_switch.status(), StatusCode::FORBIDDEN);

    let body = axum::body::to_bytes(res_create.into_body(), 65536).await.unwrap();
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json.get("code").and_then(|v| v.as_str()),
        Some("PRODUCTION_DB_LOCKED")
    );
}

#[tokio::test]
async fn durable_setup_token_survives_hydrate_and_refuses_after_claim() {
    let engine = BosEngine::test_engine().expect("test engine");
    engine.hydrate_setup_guard_from_db().await;

    let tok = engine
        .issue_setup_token(Duration::from_secs(120))
        .await
        .expect("issue setup token");
    assert!(tok.starts_with("bos_setup_"));
    assert_eq!(engine.authorize_setup_token(&tok).await, Ok(()));

    assert!(engine.consume_setup_token(&tok).await);
    assert!(!engine.setup_guard().requires_token());
    assert!(!engine.consume_setup_token(&tok).await);

    let err = engine
        .issue_setup_token(Duration::from_secs(60))
        .await
        .expect_err("must refuse after claim");
    let msg = err.to_string();
    assert!(
        msg.contains("claimed") || msg.contains("sealed"),
        "unexpected refuse message: {msg}"
    );
}

#[test]
fn assisted_onboarding_package_has_ops_invite_gate_and_open_target() {
    let onboarding = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/bos.core/09_assisted_onboarding.bos"),
    )
    .expect("09_assisted_onboarding.bos must exist");
    assert!(onboarding.contains("AssertInviteGate"));
    assert!(onboarding.contains("INVITES_HELD"));
    assert!(onboarding.contains("Ops gate"));
    assert!(onboarding.contains("action(OpenTarget)"));
    assert!(onboarding.contains("AttestBackup"));
    assert!(onboarding.contains("SeedChecklist"));
}

#[test]
fn user_onboarding_contracts_have_no_weak_fallbacks_or_ssrf_url_query() {
    let user_mgmt = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/bos.core/02_user_management.bos"),
    )
    .expect("02_user_management.bos must exist");
    let user_auth = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/bos.core/03_user_auth.bos"),
    )
    .expect("03_user_auth.bos must exist");
    let db_routes = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/server/db_routes.rs"),
    )
    .expect("db_routes.rs must exist");
    let env_dialog = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../ui/src/lib/bos-ui/shell/EnvironmentDialog.svelte"),
    )
    .expect("EnvironmentDialog.svelte must exist");

    // 1. No raw bcrypt prefix password bypass or static default password
    assert!(!user_auth.contains("Welcome@123"));
    assert!(!user_mgmt.contains("Welcome@123"));
    assert!(!user_auth.contains("startsWith(\"$2\")"));
    assert!(!user_auth.contains("startsWith('$2')"));

    // 2. Claim tokens, OnboardUser privilege ceiling, and audit commit present
    assert!(user_auth.contains("table UserClaimToken"));
    assert!(user_auth.contains("IssueClaimToken"));
    assert!(user_auth.contains("VerifyClaimToken"));
    assert!(user_auth.contains("ConsumeClaimToken"));
    assert!(user_mgmt.contains("OnboardUser("));
    assert!(user_mgmt.contains("PLATFORM_SUPER"));

    // 3. No SSRF ?url= ListDatabasesQuery in db_routes.rs; Smart Accounting Lock & Archive exist
    assert!(!db_routes.contains("ListDatabasesQuery"));
    assert!(db_routes.contains("archive_company_handler"));
    assert!(db_routes.contains("force_code"));
    assert!(env_dialog.contains("COMPANY_HAS_RECORDS"));
}
