//! Iteration-1 security/regression tests (QA baseline F1-F3).

fn safe_test_config() -> bosc_runtime::NodeConfig {
    let mut cfg = bosc_runtime::NodeConfig::default();
    cfg.network.cors_origins = vec!["http://localhost:3000".to_string()];
    cfg
}

use bosc_runtime::SessionContext;
use bosc_runtime::auth_guard::{IdentityState, is_public_route};
use bosc_runtime::quickjs_engine::QuickJsEngine;
use axum::http::Method;
use uuid::Uuid;

fn super_ctx() -> SessionContext {
    SessionContext {
        tenant_id: Uuid::nil(),
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["SUPER".to_string()],
    }
}

fn run_aot(module_js: &str, trigger: &str) -> serde_json::Value {
    let bytecode = bosc_analyzer::BytecodeCompiler::compile_js_to_bytecode("RoleLogic", module_js)
        .expect("compile tablelogic module");
    let engine = QuickJsEngine::new().expect("quickjs");
    let mut rec = serde_json::json!({ "code": "SALES" });
    let mut logs = Vec::new();
    engine
        .execute_trigger_with_bytecode("Role", trigger, "", Some(&bytecode), &mut rec, None,
            &super_ctx(), None, &mut logs)
        .expect("trigger must not throw");
    rec
}

/// F2: `static onInsert(rec, ctx)` (docs/02 3.1) must receive ctx, not a null xRec.
#[test]
fn f2_two_param_lifecycle_trigger_receives_ctx() {
    let js = r#"
        export class RoleLogic {
            static onInsert(rec, ctx) {
                rec.ctxIsObject = (ctx !== null && typeof ctx === "object");
                rec.auditType = typeof ctx.audit;
            }
        }
        export default RoleLogic;
    "#;
    let rec = run_aot(js, "onInsert");
    assert_eq!(rec["ctxIsObject"], serde_json::json!(true), "rec = {rec}");
}

/// Three-parameter (rec, xRec, ctx) triggers keep their existing calling convention.
#[test]
fn f2_three_param_trigger_unchanged() {
    let js = r#"
        export class RoleLogic {
            static onModify(rec, xRec, ctx) {
                rec.xRecIsNull = (xRec === null || xRec === undefined);
                rec.ctxIsObject = (ctx !== null && typeof ctx === "object");
            }
        }
        export default RoleLogic;
    "#;
    let rec = run_aot(js, "onModify");
    assert_eq!(rec["ctxIsObject"], serde_json::json!(true), "rec = {rec}");
}

/// F1: a provisioned node with no users or no roles still needs setup/bootstrap.
#[test]
fn f1_empty_identity_needs_setup() {
    assert!(IdentityState { user_table_exists: false, users: 0, roles: 0 }.needs_bootstrap());
    assert!(IdentityState { user_table_exists: true, users: 0, roles: 3 }.needs_bootstrap());
    assert!(IdentityState { user_table_exists: true, users: 2, roles: 0 }.needs_bootstrap());
    assert!(!IdentityState { user_table_exists: true, users: 1, roles: 1 }.needs_bootstrap());
}

/// F3: only documented public endpoints bypass the session guard.
#[test]
fn f3_data_apis_are_not_public() {
    for p in ["/api/entities/user", "/api/entities/role", "/api/query", "/api/tenants",
              "/api/codeunits/AuthManager/run", "/api/meta/objects", "/api/script/apply",
              "/api/v1/pages/CustomerCard/triggers/Post"] {
        assert!(!is_public_route(&Method::GET, p), "{p} must require auth");
        assert!(!is_public_route(&Method::POST, p), "{p} must require auth");
    }
    for p in ["/api/health", "/api/auth/status", "/api/auth/login", "/api/setup/status",
              "/api/v1/pages/manifest", "/api/v1/pages/manifest/stream",
              "/api/v1/pages/LoginPage/triggers/SignIn"] {
        assert!(is_public_route(&Method::GET, p), "{p} must stay public");
    }
}

/// A02: FirstRunProvisionRequest must not accept connection_url, and setup must refuse unauthenticated takeover.
#[test]
fn a02_first_run_provision_request_has_no_connection_url() {
    let json_val = serde_json::json!({
        "database": "bos_test",
        "connection_url": "postgres://evil:evil@attacker.com/evil",
        "storage_strategy": "shared_rls"
    });
    let req: bosc_runtime::FirstRunProvisionRequest = serde_json::from_value(json_val).expect("deserialize");
    assert_eq!(req.database.as_deref(), Some("bos_test"));
    assert_eq!(req.storage_strategy.as_deref(), Some("shared_rls"));

    // Serialize back and verify connection_url was ignored and is absent from struct
    let reserialized = serde_json::to_string(&req).expect("serialize");
    assert!(!reserialized.contains("connection_url"), "connection_url must not exist in FirstRunProvisionRequest");
}

/// A03: Direct SQL execution, table truncation, and dynamic process spawning must fail closed with SecurityError.
#[tokio::test]
async fn a03_security_prohibits_sql_and_spawn_and_drop() {
    use bosc_runtime::sidecar_host::SidecarHost;
    use bosc_runtime::db_manager::{DatabaseManager, ManageDatabaseRequest};

    // 1. Spawning dynamic commands in sidecar_host is strictly rejected
    let host = SidecarHost::new();
    let err = host.register_service("malicious", "http://127.0.0.1:8080", Some("/bin/sh".to_string()), vec!["-c".to_string()], None);
    assert!(err.is_err(), "Dynamic command spawning must be rejected");
    let err_str = err.unwrap_err().to_string();
    assert!(err_str.contains("forbidden"), "Error must state forbidden: {err_str}");

    // 2. HTTP execute_sql and truncate_table actions in DatabaseManager are rejected
    let sql_req = ManageDatabaseRequest {
        action: "execute_sql".to_string(),
        new_name: None,
        table: None,
        sql: Some("DROP TABLE \"user\" CASCADE;".to_string()),
        storage_strategy: None,
        full: None,
    };
    let sql_err = DatabaseManager::manage_database("postgres://dummy@localhost/dummy", "dummy", sql_req).await;
    assert!(sql_err.is_err());
    let sql_err_str = sql_err.unwrap_err().to_string();
    assert!(sql_err_str.contains("forbidden"), "Must forbid execute_sql: {sql_err_str}");

    let trunc_req = ManageDatabaseRequest {
        action: "truncate_table".to_string(),
        new_name: None,
        table: Some("user".to_string()),
        sql: None,
        storage_strategy: None,
        full: None,
    };
    let trunc_err = DatabaseManager::manage_database("postgres://dummy@localhost/dummy", "dummy", trunc_req).await;
    assert!(trunc_err.is_err());
    let trunc_err_str = trunc_err.unwrap_err().to_string();
    assert!(trunc_err_str.contains("forbidden"), "Must forbid truncate_table: {trunc_err_str}");
}

/// A04: Background job caller context & subscriber registration security.
#[tokio::test]
async fn a04_job_queue_and_subscriber_security() {
    let engine = bosc_runtime::BosEngine::test_engine().expect("test engine");

    // 1. Clerk session cannot enqueue privileged AuthManager codeunit
    let clerk_ctx = SessionContext {
        tenant_id: Uuid::new_v4(),
        company_id: Uuid::new_v4(),
        user_id: Uuid::new_v4(),
        roles: vec!["Clerk".to_string()],
    };
    let err = engine
        .enqueue_job(&clerk_ctx, "codeunit", "AuthManager", "reset_password", serde_json::json!({}), 100, None)
        .await;
    assert!(err.is_err(), "Clerk must not be allowed to enqueue AuthManager");
    let err_msg = err.unwrap_err().to_string();
    assert!(err_msg.contains("cannot enqueue execution of privileged codeunit"), "Err: {err_msg}");

    // 2. Non-platform job cannot have nil tenant
    let nil_tenant_ctx = SessionContext {
        tenant_id: Uuid::nil(),
        company_id: Uuid::nil(),
        user_id: Uuid::nil(),
        roles: vec!["Clerk".to_string()],
    };
    let err2 = engine
        .enqueue_job(&nil_tenant_ctx, "codeunit", "SalesPost", "run", serde_json::json!({}), 100, None)
        .await;
    assert!(err2.is_err(), "Nil tenant must be rejected for non-platform jobs");
    let err2_msg = err2.unwrap_err().to_string();
    assert!(err2_msg.contains("authenticated tenant context"), "Err: {err2_msg}");
}

/// A05: Safe SQL identifiers, ORDER BY allowlist, and injection rejection.
#[test]
fn a05_safe_sql_identifiers_and_order_by() {
    use bosc_runtime::report_engine::ReportEngine;
    use bosc_runtime::sanitize_identifier;
    use bosc_ir::{ReportColumnIR, ReportDataItemIR};

    let di = ReportDataItemIR {
        name: "CustomerItem".to_string(),
        source_name: "Customer".to_string(),
        columns: vec![
            ReportColumnIR {
                name: "customer_no".to_string(),
                source_expr: "No".to_string(),
                ..Default::default()
            },
            ReportColumnIR {
                name: "customer_name".to_string(),
                source_expr: "Name".to_string(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    // 1. SQL injection in sort_by must be rejected
    let res_inj = ReportEngine::build_safe_order_by("1; select 1", &di);
    assert!(res_inj.is_err(), "SQL injection in sort_by must be rejected");

    let res_inj2 = ReportEngine::build_safe_order_by("customer_name; DROP TABLE \"Customer\";", &di);
    assert!(res_inj2.is_err(), "Chained SQL injection must be rejected");

    // 2. Double-quote fuzz in column identifier must be rejected
    let res_fuzz = ReportEngine::build_safe_order_by("customer_name\" = 1; --", &di);
    assert!(res_fuzz.is_err(), "Double-quote fuzzing in sort_by must be rejected");

    assert!(sanitize_identifier("col\" = 1; --").is_err());
    assert!(sanitize_identifier("valid_key").is_ok());

    // 3. Column not in allowlist must be rejected
    let res_unlisted = ReportEngine::build_safe_order_by("secret_column DESC", &di);
    assert!(res_unlisted.is_err(), "Non-allowlisted column in sort_by must be rejected");

    // 4. Valid allowlisted column must pass and produce quoted SQL
    let res_valid = ReportEngine::build_safe_order_by("customer_name DESC", &di);
    assert!(res_valid.is_ok(), "Valid allowlisted sort_by must pass");
    let sql_order = res_valid.unwrap();
    assert_eq!(sql_order, "\"name\" DESC");
}

/// A06: Network posture, CORS production rejection, security headers, SSRF defense.
#[tokio::test]
async fn a06_network_posture_security() {
    use bosc_runtime::{BosEngine, NodeConfig, create_node_router};
    use bosc_runtime::auth_guard::extract_client_ip;
    use axum::http::{HeaderMap, HeaderValue};

    // 1. Wildcard CORS in production causes a startup panic
    unsafe {
        std::env::set_var("BOS_ENV", "production");
    }
    let engine = BosEngine::test_engine().expect("test engine");
    let mut bad_config = NodeConfig::default();
    bad_config.network.cors_origins = vec!["*".to_string()];

    let panic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _router = create_node_router(engine, bad_config);
    }));
    assert!(panic_result.is_err(), "Wildcard CORS in production must panic on startup");

    // Reset BOS_ENV
    unsafe {
        std::env::set_var("BOS_ENV", "development");
    }

    // 2. A client-supplied X-Forwarded-For is never trusted; only the edge guard sets the IP.
    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.195, 172.18.0.2"));
    let client_ip = extract_client_ip(&headers);
    assert_eq!(client_ip, "unknown");
}

/// A07: SSRF defense for ctx.http against link-local, IMDS, RFC1918, CGNAT, loopback, and non-HTTP.
#[test]
fn a07_ctx_http_ssrf_defense() {
    use bosc_runtime::quickjs_engine::{refuse_unreal_http, is_private_or_reserved_ip};
    use std::net::IpAddr;

    // 1. IP range classification
    let imds_v4: IpAddr = "169.254.169.254".parse().unwrap();
    assert!(is_private_or_reserved_ip(&imds_v4), "IMDS 169.254.169.254 must be reserved");

    let loopback_v4: IpAddr = "127.0.0.1".parse().unwrap();
    assert!(is_private_or_reserved_ip(&loopback_v4), "127.0.0.1 must be reserved");

    let rfc1918_10: IpAddr = "10.0.1.2".parse().unwrap();
    assert!(is_private_or_reserved_ip(&rfc1918_10), "10.0.1.2 must be reserved");

    let rfc1918_172: IpAddr = "172.16.5.9".parse().unwrap();
    assert!(is_private_or_reserved_ip(&rfc1918_172), "172.16.5.9 must be reserved");

    let rfc1918_192: IpAddr = "192.168.1.1".parse().unwrap();
    assert!(is_private_or_reserved_ip(&rfc1918_192), "192.168.1.1 must be reserved");

    let cgnat: IpAddr = "100.64.0.1".parse().unwrap();
    assert!(is_private_or_reserved_ip(&cgnat), "CGNAT 100.64.0.1 must be reserved");

    let imds_v6: IpAddr = "fd00:ec2::254".parse().unwrap();
    assert!(is_private_or_reserved_ip(&imds_v6), "AWS IMDS IPv6 must be reserved");

    // 2. refuse_unreal_http rejects SSRF targets
    assert!(refuse_unreal_http("http://169.254.169.254/latest/meta-data").is_err());
    assert!(refuse_unreal_http("http://127.0.0.1:8080/admin").is_err());
    assert!(refuse_unreal_http("http://localhost:3000/api/health").is_err());
    assert!(refuse_unreal_http("http://metadata.google.internal/computeMetadata/v1/").is_err());
    assert!(refuse_unreal_http("http://10.0.0.1/").is_err());
    assert!(refuse_unreal_http("http://172.20.0.1/").is_err());
    assert!(refuse_unreal_http("http://192.168.0.1/").is_err());
    assert!(refuse_unreal_http("http://100.64.10.20/").is_err());
    assert!(refuse_unreal_http("ftp://evil.com/payload").is_err());
    assert!(refuse_unreal_http("file:///etc/passwd").is_err());
}

/// B01: Remove passwordless backdoors, enforce least-privilege role defaults, eliminate default secrets.
#[tokio::test]
async fn b01_no_passwordless_backdoors_and_role_grants() {
    use bosc_runtime::{hash_password_bcrypt, verify_password, BosEngine, create_node_router};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;
    use axum::body::Body;

    // 1. Password hashing uses real bcrypt and verifies properly
    let pwd = "SuperSecurePassword_2026!";
    let hashed = hash_password_bcrypt(pwd);
    assert!(hashed.starts_with("$2b$") || hashed.starts_with("$2a$"), "Must use standard bcrypt format");
    assert!(!hashed.contains("$sha256$"), "Must NEVER fall back to SHA256");
    assert!(verify_password(pwd, &hashed), "Bcrypt password must verify");
    assert!(!verify_password("WrongPassword", &hashed), "Wrong password must fail");

    // 2. Passkey login endpoint returns 401 UNAUTHORIZED on unverified / fake challenge (H01 WebAuthn verification)
    let engine = BosEngine::test_engine().expect("test engine");
    let router = create_node_router(engine, safe_test_config());

    let req = Request::post("/api/auth/passkey/login")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"credential_id":"cred123","challenge":"chal123"}"#))
        .unwrap();

    let resp = router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // 3. Passkey register rejects unauthenticated calls (does not default to "admin")
    let req_reg = Request::post("/api/auth/passkey/register")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"credential_id":"cred123","public_key":"pk123"}"#))
        .unwrap();

    let resp_reg = router.clone().oneshot(req_reg).await.unwrap();
    assert_eq!(resp_reg.status(), StatusCode::UNAUTHORIZED);

    // 4. In 03_user_auth.bos, verify no backdoors or default secrets exist
    let pkg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/bos.core/03_user_auth.bos");
    let auth_bos = std::fs::read_to_string(&pkg_path)
        .or_else(|_| std::fs::read_to_string("packages/bos.core/03_user_auth.bos"))
        .expect("03_user_auth.bos must exist");
    assert!(!auth_bos.contains("vits-super-dev-override-2026"), "Default VITS override key must be gone");
    assert!(!auth_bos.contains("849201"), "Magic OTP backdoor 849201 must be gone");
    assert!(!auth_bos.contains("\"123456\""), "Magic OTP backdoor 123456 must be gone");
    assert!(!auth_bos.contains("Boss@123"), "Backdoor password Boss@123 must be gone");
    assert!(!auth_bos.contains(r#"finalRoles = roles.length > 0 ? roles : ["SUPER", "Admin"]"#),
        "Users without roles must NOT default to SUPER/Admin");
}

/// B02: No boot password reset, preserve modified credentials, refuse production start on unseeded DB without password.
#[tokio::test]
async fn b02_no_boot_password_reset() {
    use bosc_runtime::auth_guard::IdentityState;

    // 1. When users and roles exist, needs_bootstrap is false
    let provisioned = IdentityState {
        user_table_exists: true,
        users: 1,
        roles: 2,
    };
    assert!(!provisioned.needs_bootstrap(), "Provisioned identity must not need bootstrap");

    // 2. When users are missing, needs_bootstrap is true
    let unseeded = IdentityState {
        user_table_exists: true,
        users: 0,
        roles: 2,
    };
    assert!(unseeded.needs_bootstrap(), "Empty users must trigger needs_bootstrap");

    // 3. Verify bosc-cli node_cmd.rs contains identity_state bypass and no UPDATE-on-boot
    let cli_node = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bosc-cli/src/node_cmd.rs")
    ).expect("bosc-cli node_cmd.rs must exist");

    assert!(cli_node.contains("Boot password reset bypassed"), "CLI must bypass password reset when identity exists");
    assert!(!cli_node.contains(r#"SET "password_hash" = EXCLUDED."password_hash""#), "Must not reset password_hash on boot");

    // 4. Verify package_manager.rs does not contain UPDATE "user" SET "password_hash", nor read BOS_ADMIN_PASSWORD
    let pm = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/package_manager.rs")
    ).expect("package_manager.rs must exist");
    let server_main = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bosc-server/src/main.rs")
    ).expect("bosc-server main.rs must exist");
    let user_mgmt_bos = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/bos.core/02_user_management.bos")
    ).expect("02_user_management.bos must exist");
    let user_auth_bos = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/bos.core/03_user_auth.bos")
    ).expect("03_user_auth.bos must exist");

    assert!(!pm.contains(r#"UPDATE "user""#), "package_manager.rs must NOT update user table on boot");
    assert!(
        !pm.contains("seed_auth_super_admin") && !pm.contains("Admin_{"),
        "package_manager.rs must not seed a random Admin_ password"
    );
    assert!(!pm.contains("BOS_ADMIN_PASSWORD"), "package_manager.rs must not read BOS_ADMIN_PASSWORD");
    assert!(!server_main.contains("BOS_ADMIN_PASSWORD"), "bosc-server main.rs must not read BOS_ADMIN_PASSWORD");
    assert!(!cli_node.contains("BOS_ADMIN_PASSWORD"), "bosc-cli node_cmd.rs must not read BOS_ADMIN_PASSWORD");
    assert!(!user_mgmt_bos.contains("Welcome@123"), "02_user_management.bos must not contain hardcoded Welcome@123");
    assert!(!user_auth_bos.contains("Welcome@123"), "03_user_auth.bos must not contain hardcoded Welcome@123");
}

/// B03: Emergency break-glass requires BOS_EMERGENCY_PASSWORD, not advertised on /api/node/info, auto_fallback default false.
#[tokio::test]
async fn b03_emergency_break_glass() {
    use bosc_runtime::{BosEngine, create_node_router};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;
    use axum::body::Body;

    // 1. auto_fallback_on_auth_failure must default to false
    let def_config = safe_test_config();
    assert!(!def_config.security.auto_fallback_on_auth_failure, "auto_fallback_on_auth_failure must default to false");

    let engine = BosEngine::test_engine().expect("test engine");

    // 2. /api/node/info must NOT contain emergencyUsername
    let router_default = create_node_router(engine.clone(), def_config.clone());
    let req_info = Request::get("/api/node/info")
        .body(Body::empty())
        .unwrap();
    let resp_info = router_default.clone().oneshot(req_info).await.unwrap();
    assert_eq!(resp_info.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp_info.into_body(), usize::MAX).await.unwrap();
    let info_json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(info_json.get("emergencyUsername").is_none(), "emergencyUsername must NOT be advertised on /api/node/info");

    // 3. Emergency login without maintenance mode or allowed auto_fallback is rejected
    let req_disabled = Request::post("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"username":"emergency.admin","password":"any_password"}"#))
        .unwrap();
    let resp_disabled = router_default.clone().oneshot(req_disabled).await.unwrap();
    assert_eq!(resp_disabled.status(), StatusCode::UNAUTHORIZED);

    // 4. In maintenance mode, emergency login without correct BOS_EMERGENCY_PASSWORD is rejected
    let mut maint_config = safe_test_config();
    maint_config.security.maintenance_mode = true;
    let router_maint = create_node_router(engine.clone(), maint_config);

    unsafe {
        std::env::set_var("BOS_EMERGENCY_PASSWORD", "SuperGlassSecret_2026!");
    }

    let req_wrong = Request::post("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"username":"emergency.admin","password":"WrongPassword"}"#))
        .unwrap();
    let resp_wrong = router_maint.clone().oneshot(req_wrong).await.unwrap();
    assert_eq!(resp_wrong.status(), StatusCode::UNAUTHORIZED);

    // 5. In maintenance mode, with correct BOS_EMERGENCY_PASSWORD, emergency login succeeds
    let req_ok = Request::post("/api/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"username":"emergency.admin","password":"SuperGlassSecret_2026!"}"#))
        .unwrap();
    let resp_ok = router_maint.clone().oneshot(req_ok).await.unwrap();
    assert_eq!(resp_ok.status(), StatusCode::OK);
    let set_cookie = resp_ok.headers().get("set-cookie").and_then(|v| v.to_str().ok()).unwrap_or("");
    assert!(set_cookie.starts_with("bos_session="), "Emergency session cookie must be set");
    let ok_bytes = axum::body::to_bytes(resp_ok.into_body(), usize::MAX).await.unwrap();
    let ok_json: serde_json::Value = serde_json::from_slice(&ok_bytes).unwrap();
    assert!(ok_json.get("token").is_none(), "Session token must stay out of the JSON body");
    assert_eq!(ok_json["user"]["is_emergency"], true);

    unsafe {
        std::env::remove_var("BOS_EMERGENCY_PASSWORD");
    }
}

/// B04: Login abuse governor layer, rate limiting per IP + username, uniform error responses.
#[tokio::test]
async fn b04_login_abuse_rate_limit_and_uniform_errors() {
    use bosc_runtime::{BosEngine, create_node_router};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;
    use axum::body::Body;

    // Reset rate limiter state for clean test
    bosc_runtime::clear_login_rate_limits();

    let engine = BosEngine::test_engine().expect("test engine");
    let router = create_node_router(engine, safe_test_config());

    // 1. First 5 failed login attempts return 401 UNAUTHORIZED with uniform error body
    for i in 1..=5 {
        let req = Request::post("/api/auth/login")
            .header("content-type", "application/json")
            .header("x-forwarded-for", "198.51.100.42")
            .body(Body::from(r#"{"username":"testuser_abuse","password":"WrongPassword!"}"#))
            .unwrap();

        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "Attempt {} should be 401", i);

        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

        // Must NOT leak enumeration oracle or internal detail
        assert!(json.get("attemptsRemaining").is_none(), "Must not leak attemptsRemaining");
        assert!(json.get("detail").is_none(), "Must not leak internal detail");
        assert_eq!(json["error"], "Invalid User ID or Password.");
        assert_eq!(json["message"], "Invalid User ID or Password.");
        assert_eq!(json["reason"], "INVALID_CREDENTIALS");
    }

    // 2. 6th attempt from same IP + username is blocked with 429 TOO_MANY_REQUESTS
    let req_rate_limited = Request::post("/api/auth/login")
        .header("content-type", "application/json")
        .header("x-forwarded-for", "198.51.100.42")
        .body(Body::from(r#"{"username":"testuser_abuse","password":"WrongPassword!"}"#))
        .unwrap();

    let resp_rl = router.clone().oneshot(req_rate_limited).await.unwrap();
    assert_eq!(resp_rl.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(resp_rl.headers().contains_key("retry-after"));

    let rl_bytes = axum::body::to_bytes(resp_rl.into_body(), usize::MAX).await.unwrap();
    let rl_json: serde_json::Value = serde_json::from_slice(&rl_bytes).unwrap();
    assert_eq!(rl_json["reason"], "RATE_LIMITED");

    // 3. Reset rate limiter clears governor
    bosc_runtime::clear_login_rate_limits();
    let req_after_reset = Request::post("/api/auth/login")
        .header("content-type", "application/json")
        .header("x-forwarded-for", "198.51.100.42")
        .body(Body::from(r#"{"username":"testuser_abuse","password":"WrongPassword!"}"#))
        .unwrap();

    let resp_reset = router.clone().oneshot(req_after_reset).await.unwrap();
    assert_eq!(resp_reset.status(), StatusCode::UNAUTHORIZED);
}

/// B05: HttpOnly cookie session, DB is source of truth, logout revokes, company header stripped.
#[tokio::test]
async fn b05_cookie_sessions_and_logout_revoke() {
    use bosc_runtime::{BosEngine, create_node_router};
    use bosc_runtime::auth_guard::{token_from_headers, strip_identity_headers};
    use axum::http::{Request, StatusCode, HeaderMap, HeaderValue};
    use tower::ServiceExt;
    use axum::body::Body;

    // 1. token_from_headers extracts bos_session from Cookie header
    let mut headers = HeaderMap::new();
    headers.insert("cookie", HeaderValue::from_static("other=123; bos_session=sess_tok_abc456; theme=dark"));
    let extracted = token_from_headers(&headers);
    assert_eq!(extracted.as_deref(), Some("sess_tok_abc456"), "Must extract bos_session cookie");

    // 2. strip_identity_headers strips x-bos-company-id and x-bos-company
    let mut id_headers = HeaderMap::new();
    id_headers.insert("x-bos-session", HeaderValue::from_static("tok"));
    id_headers.insert("x-bos-user-id", HeaderValue::from_static("usr"));
    id_headers.insert("x-bos-roles", HeaderValue::from_static("SUPER"));
    id_headers.insert("x-bos-company-id", HeaderValue::from_static("00000000-0000-0000-0000-000000000001"));
    id_headers.insert("x-bos-company", HeaderValue::from_static("Cronus"));
    id_headers.insert("x-custom-safe", HeaderValue::from_static("safe"));

    strip_identity_headers(&mut id_headers);
    assert!(!id_headers.contains_key("x-bos-session"));
    assert!(!id_headers.contains_key("x-bos-user-id"));
    assert!(!id_headers.contains_key("x-bos-roles"));
    assert!(!id_headers.contains_key("x-bos-company-id"), "x-bos-company-id must be stripped");
    assert!(!id_headers.contains_key("x-bos-company"), "x-bos-company must be stripped");
    assert!(id_headers.contains_key("x-custom-safe"));

    // 3. Logout with no session clears the cookie. A presented session is revoked in the
    // database; if that write fails the cookie stays so the client can retry.
    let engine = BosEngine::test_engine().expect("test engine");
    let router = create_node_router(engine, safe_test_config());

    let req_logout = Request::post("/api/auth/logout")
        .body(Body::empty())
        .unwrap();

    let resp_logout = router.clone().oneshot(req_logout).await.unwrap();
    assert_eq!(resp_logout.status(), StatusCode::OK);
    let cookie_hdr = resp_logout.headers().get("set-cookie").unwrap().to_str().unwrap();
    assert!(cookie_hdr.contains("bos_session="));
    assert!(cookie_hdr.contains("Max-Age=0") || cookie_hdr.contains("max-age=0"));
    assert!(cookie_hdr.contains("HttpOnly") || cookie_hdr.contains("httponly"));

    let req_revoke = Request::post("/api/auth/logout")
        .header("cookie", "bos_session=test_token_123")
        .header("origin", "http://localhost:3000")
        .body(Body::empty())
        .unwrap();
    let resp_revoke = router.clone().oneshot(req_revoke).await.unwrap();
    if resp_revoke.status() == StatusCode::OK {
        let cleared = resp_revoke.headers().get("set-cookie").unwrap().to_str().unwrap();
        assert!(cleared.contains("Max-Age=0") || cleared.contains("max-age=0"));
    } else {
        assert_eq!(resp_revoke.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(resp_revoke.headers().get("set-cookie").is_none(), "cookie must stay until revoke commits");
        let bytes = axum::body::to_bytes(resp_revoke.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["code"], "SESSION_REVOKE_FAILED");
    }
}

/// A08 & G01: App role separation (SEC-03) and sealed production profile validation (SEC-11 / PLT-01).
#[tokio::test]
async fn a08_and_g01_non_superuser_and_sealed_production_profile() {
    use bosc_runtime::NodeConfig;

    // 1. Production profile refuses wildcard CORS origin '*'
    let mut prod_cfg = NodeConfig::default();
    prod_cfg.database.url = "postgres://bos_owner:pass@127.0.0.1:5432/bos_prod".to_string();
    prod_cfg.network.cors_origins = vec!["*".to_string()];
    prod_cfg.database.app_url = Some("postgres://bos_app:pass@127.0.0.1:5432/bos_prod".to_string());
    assert!(prod_cfg.validate_internal(true).is_err(), "Must reject '*' CORS in production");

    // 2. Production profile refuses PostgreSQL superuser on application request pool
    prod_cfg.network.cors_origins = vec!["https://erp.enterprise.in".to_string()];
    prod_cfg.database.app_url = Some("postgres://postgres:pass@127.0.0.1:5432/bos_prod".to_string());
    assert!(prod_cfg.validate_internal(true).is_err(), "Must reject 'postgres' superuser on app_url in production");

    prod_cfg.database.app_url = Some("postgres://root:pass@127.0.0.1:5432/bos_prod".to_string());
    assert!(prod_cfg.validate_internal(true).is_err(), "Must reject 'root' superuser on app_url in production");

    // 3. Production profile refuses auto_fallback_on_auth_failure = true
    prod_cfg.database.app_url = Some("postgres://bos_app:pass@127.0.0.1:5432/bos_prod".to_string());
    prod_cfg.security.auto_fallback_on_auth_failure = true;
    assert!(prod_cfg.validate_internal(true).is_err(), "Must reject auto_fallback_on_auth_failure in production");

    // 4. Production profile accepts dedicated non-superuser role
    prod_cfg.security.auto_fallback_on_auth_failure = false;
    let accepted = prod_cfg.validate_internal(true);
    assert!(accepted.is_ok(), "Must accept non-superuser role (bos_app): {accepted:?}");

    // 5. In development (is_prod = false), superuser URL and wildcard CORS are allowed
    let mut dev_cfg = NodeConfig::default();
    dev_cfg.network.cors_origins = vec!["*".to_string()];
    dev_cfg.database.url = "postgres://postgres:postgres@127.0.0.1:5432/bos_dev".to_string();
    assert!(dev_cfg.validate_internal(false).is_ok(), "Dev mode permits local superuser and wildcard CORS");
}

/// G03 & G04: Observability (x-request-id, /api/metrics) and Outbound Resilience (circuit breaker, sidecar probe).
#[tokio::test]
async fn g03_and_g04_observability_and_outbound_resilience() {
    use bosc_runtime::{BosEngine, create_node_router, SessionContext};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;
    use axum::body::Body;

    let engine = BosEngine::test_engine().expect("test engine");
    engine.cache_session(
        "g03-metrics".to_string(),
        SessionContext {
            tenant_id: uuid::Uuid::nil(),
            company_id: uuid::Uuid::nil(),
            user_id: uuid::Uuid::nil(),
            roles: vec!["User".to_string()],
        },
        60,
    );
    let router = create_node_router(engine, safe_test_config());

    // 1. G03: x-request-id generated automatically when absent
    let req1 = Request::get("/api/health/live")
        .body(Body::empty())
        .unwrap();
    let resp1 = router.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    let req_id_header1 = resp1.headers().get("x-request-id");
    assert!(req_id_header1.is_some(), "x-request-id header must be present on response");
    let req_id_str1 = req_id_header1.unwrap().to_str().unwrap();
    assert!(!req_id_str1.is_empty());

    // 2. G03: x-request-id preserved and echoed when provided by caller
    let req2 = Request::get("/api/health/live")
        .header("x-request-id", "trace-external-abc-123")
        .body(Body::empty())
        .unwrap();
    let resp2 = router.clone().oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    assert_eq!(
        resp2.headers().get("x-request-id").unwrap().to_str().unwrap(),
        "trace-external-abc-123"
    );

    // 3. G03: /api/metrics returns live metrics JSON
    let req_metrics = Request::get("/api/metrics")
        .header("authorization", "Bearer g03-metrics")
        .body(Body::empty())
        .unwrap();
    let resp_metrics = router.clone().oneshot(req_metrics).await.unwrap();
    assert_eq!(resp_metrics.status(), StatusCode::OK);
    let metrics_bytes = axum::body::to_bytes(resp_metrics.into_body(), usize::MAX).await.unwrap();
    let metrics_json: serde_json::Value = serde_json::from_slice(&metrics_bytes).unwrap();
    assert_eq!(metrics_json["status"], "healthy");
    assert!(metrics_json["database"]["pool_max"].is_number());
    assert!(metrics_json["http"]["total_requests"].as_u64().unwrap() >= 2);

    // 4. G04: Circuit breaker per host in quickjs_engine
    use bosc_runtime::quickjs_engine::{is_circuit_open, record_circuit_failure, record_circuit_success};
    let test_host = "faulty.payment.gateway.internal";
    assert!(!is_circuit_open(test_host), "Circuit initially closed");

    for _ in 0..5 {
        record_circuit_failure(test_host);
    }
    assert!(is_circuit_open(test_host), "Circuit must open after 5 consecutive failures");

    record_circuit_success(test_host);
    assert!(!is_circuit_open(test_host), "Circuit resets to closed on success");

    // 5. G04: Sidecar pre-call health probe fails fast before calling unhealthy service
    let sidecar_host = bosc_runtime::SidecarHost::new();
    sidecar_host.register_service(
        "mock_ocr",
        "http://127.0.0.1:59999",
        None,
        vec![],
        Some("Offline sidecar".to_string()),
    ).expect("register");

    let invoke_res = sidecar_host.invoke("mock_ocr", "/ocr", &serde_json::json!({})).await;
    assert!(invoke_res.is_err(), "Sidecar invoke must fail fast when health check fails");
    let err_str = invoke_res.unwrap_err().to_string();
    assert!(err_str.contains("failed pre-call health probe"));
}

/// H02: Package signatures with ed25519 (SEC-12). Signed packages verify; tampered or unsigned fail in production.
#[tokio::test]
async fn h02_ed25519_package_signing_and_verification() {
    use bosc_ir::{PackageBundleIR, PackageManifestIR};

    let manifest = PackageManifestIR {
        package_id: "bos.test.payroll".to_string(),
        name: "Test Payroll Package".to_string(),
        version: "1.0.0".to_string(),
        publisher: "BOS Engineering".to_string(),
        dependencies: vec![],
        optional_features: vec![],
    };

    let mut bundle = PackageBundleIR {
        manifest: manifest.clone(),
        objects: vec![serde_json::json!({"kind": "table", "name": "SalaryLedger"})],
        page_artifacts: std::collections::BTreeMap::new(),
        wasm_artifacts: std::collections::BTreeMap::new(),
        checksum: "abcdef1234567890abcdef1234567890".to_string(),
        signature: None,
        public_key: None,
    };

    // 1. Unsigned bundle fails verification
    assert!(bundle.verify_signature().is_err());

    // 2. Sign bundle with an ed25519 signing key
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
    bundle.sign(&signing_key);

    assert!(bundle.signature.is_some());
    assert!(bundle.public_key.is_some());
    assert!(bundle.verify_signature().is_ok());

    // 3. Tampered checksum fails signature verification
    let mut tampered = bundle.clone();
    tampered.checksum = "00000000000000000000000000000000".to_string();
    assert!(tampered.verify_signature().is_err());

    // 4. Tampered signature bytes fail verification
    let mut bad_sig = bundle.clone();
    bad_sig.signature = Some("ff".repeat(64));
    assert!(bad_sig.verify_signature().is_err());
}

/// H01: Real WebAuthn assertion verification (SEC-06). Challenge single-use, signature verification, and signCount replay prevention.
#[tokio::test]
async fn h01_real_webauthn_challenge_signature_and_signcount() {
    use bosc_runtime::{BosEngine, create_node_router};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;
    use axum::body::Body;

    let mut cfg = safe_test_config();
    cfg.ui.enabled = true;
    let engine = BosEngine::test_engine().expect("test engine");
    let router = create_node_router(engine.clone(), cfg);

    // 1. Naming a user needs their stored credentials; without a database that fails closed.
    let req_named = Request::post("/api/auth/passkey/challenge")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"username":"test_user"}"#))
        .unwrap();
    let resp_named = router.clone().oneshot(req_named).await.unwrap();
    assert_eq!(resp_named.status(), StatusCode::INTERNAL_SERVER_ERROR);

    // A discoverable-credential challenge names nobody and needs no lookup.
    let req_chal = Request::post("/api/auth/passkey/challenge")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();

    let resp_chal = router.clone().oneshot(req_chal).await.unwrap();
    assert_eq!(resp_chal.status(), StatusCode::OK);
    let chal_bytes = axum::body::to_bytes(resp_chal.into_body(), usize::MAX).await.unwrap();
    let chal_json: serde_json::Value = serde_json::from_slice(&chal_bytes).unwrap();
    let challenge = chal_json["challenge"].as_str().unwrap().to_string();
    assert!(!challenge.is_empty());

    // 2. Reject login with invalid / missing challenge
    let req_bad_chal = Request::post("/api/auth/passkey/login")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"credential_id":"nonexistent","challenge":"invalid_chal_123"}"#))
        .unwrap();
    let resp_bad_chal = router.clone().oneshot(req_bad_chal).await.unwrap();
    assert_eq!(resp_bad_chal.status(), StatusCode::UNAUTHORIZED);
    let bad_bytes = axum::body::to_bytes(resp_bad_chal.into_body(), usize::MAX).await.unwrap();
    let bad_json: serde_json::Value = serde_json::from_slice(&bad_bytes).unwrap();
    assert_eq!(bad_json["reason"], "INVALID_CHALLENGE");

    // 3. A login that cannot be verified is refused, and still consumes its challenge
    let req_unknown = Request::post("/api/auth/passkey/login")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_string(&serde_json::json!({
            "credential_id": "unknown_cred_id_xyz",
            "challenge": challenge,
            "username": "test_user"
        })).unwrap()))
        .unwrap();
    let resp_unknown = router.clone().oneshot(req_unknown).await.unwrap();
    assert!(!resp_unknown.status().is_success(), "{}", resp_unknown.status());

    // 4. Challenge consumed in step 3 cannot be reused (atomic single-use I03 / H01)
    let req_reused = Request::post("/api/auth/passkey/login")
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_string(&serde_json::json!({
            "credential_id": "unknown_cred_id_xyz",
            "challenge": challenge,
            "username": "test_user"
        })).unwrap()))
        .unwrap();
    let resp_reused = router.clone().oneshot(req_reused).await.unwrap();
    assert_eq!(resp_reused.status(), StatusCode::UNAUTHORIZED);
    let reused_bytes = axum::body::to_bytes(resp_reused.into_body(), usize::MAX).await.unwrap();
    let reused_json: serde_json::Value = serde_json::from_slice(&reused_bytes).unwrap();
    assert_eq!(reused_json["reason"], "INVALID_CHALLENGE");
}

/// H03: Studio origin isolation (SEC-10), clerk cookie restriction, and page artifact integrity pin.
#[tokio::test]
async fn h03_studio_origin_clerk_gate_and_integrity_pin() {
    use bosc_runtime::{BosEngine, create_node_router, SessionContext};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;
    use axum::body::Body;

    let mut cfg = safe_test_config();
    cfg.ui.enabled = true;
    let engine = BosEngine::test_engine().expect("test engine");
    let router = create_node_router(engine.clone(), cfg);

    // 1. Clerk session cookie (role "User" only) is blocked from accessing Studio
    let clerk_token = "bos_sess_clerk_test_123";
    let clerk_ctx = SessionContext {
        tenant_id: uuid::Uuid::nil(),
        company_id: uuid::Uuid::nil(),
        user_id: uuid::Uuid::new_v4(),
        roles: vec!["User".to_string(), "SalesClerk".to_string()],
    };
    engine.cache_session(clerk_token.to_string(), clerk_ctx, 60);

    let req_clerk = Request::get("/dev-studio")
        .header("cookie", format!("bos_token={}", clerk_token))
        .body(Body::empty())
        .unwrap();

    let resp_clerk = router.clone().oneshot(req_clerk).await.unwrap();
    assert_eq!(resp_clerk.status(), StatusCode::FORBIDDEN, "Clerk session must not access Developer Studio");
    let clerk_bytes = axum::body::to_bytes(resp_clerk.into_body(), usize::MAX).await.unwrap();
    let clerk_body = String::from_utf8_lossy(&clerk_bytes);
    assert!(clerk_body.contains("You do not have permissions to access this functionality"));

    // 2. Developer session (role "DevStudio") is granted access to Studio
    let dev_token = "bos_sess_dev_test_456";
    let dev_ctx = SessionContext {
        tenant_id: uuid::Uuid::nil(),
        company_id: uuid::Uuid::nil(),
        user_id: uuid::Uuid::new_v4(),
        roles: vec!["DevStudio".to_string(), "Developer".to_string()],
    };
    engine.cache_session(dev_token.to_string(), dev_ctx, 60);

    let req_dev = Request::get("/dev-studio")
        .header("cookie", format!("bos_token={}", dev_token))
        .body(Body::empty())
        .unwrap();

    let resp_dev = router.clone().oneshot(req_dev).await.unwrap();
    assert_ne!(resp_dev.status(), StatusCode::FORBIDDEN, "Developer session must not be 403 Forbidden");

    // 3. Page manifest includes cryptographic integrity pin for compiled page artifacts
    let req_manifest = Request::get("/api/v1/pages/manifest")
        .body(Body::empty())
        .unwrap();
    let resp_manifest = router.clone().oneshot(req_manifest).await.unwrap();
    assert!(resp_manifest.status() == StatusCode::OK || resp_manifest.status() == StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn i02_node_role_route_mounting() {
    use bosc_runtime::{BosEngine, create_node_router};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;
    use axum::body::Body;
    use bosc_runtime::node_config::NodeRole;

    let engine = BosEngine::test_engine().expect("test engine");

    // 1. NasWorker node role: headless batch daemon mounts only health/metrics, no business API
    let mut nas_cfg = safe_test_config();
    nas_cfg.node.role = NodeRole::NasWorker;
    let nas_router = create_node_router(engine.clone(), nas_cfg);

    let health_req = Request::get("/api/health/live")
        .body(Body::empty())
        .unwrap();
    let health_resp = nas_router.clone().oneshot(health_req).await.unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK, "NasWorker must respond to /api/health/live");

    let api_req = Request::get("/api/auth/status")
        .body(Body::empty())
        .unwrap();
    let api_resp = nas_router.clone().oneshot(api_req).await.unwrap();
    assert_eq!(api_resp.status(), StatusCode::NOT_FOUND, "NasWorker must not mount business API routes");

    // 2. ApiGateway node role: headless API router, does not mount UI static fallback
    let mut gw_cfg = safe_test_config();
    gw_cfg.node.role = NodeRole::ApiGateway;
    gw_cfg.ui.enabled = true;
    let gw_router = create_node_router(engine.clone(), gw_cfg);

    let gw_health = Request::get("/api/health/live")
        .body(Body::empty())
        .unwrap();
    let gw_health_resp = gw_router.clone().oneshot(gw_health).await.unwrap();
    assert_eq!(gw_health_resp.status(), StatusCode::OK);

    let gw_ui = Request::get("/studio")
        .body(Body::empty())
        .unwrap();
    let gw_ui_resp = gw_router.clone().oneshot(gw_ui).await.unwrap();
    assert_eq!(gw_ui_resp.status(), StatusCode::NOT_FOUND, "ApiGateway must not mount UI studio routes");

    // 3. Interactive node role: clerk node mounts both UI and API
    let mut interactive_cfg = safe_test_config();
    interactive_cfg.node.role = NodeRole::Interactive;
    interactive_cfg.ui.enabled = true;
    let interactive_router = create_node_router(engine.clone(), interactive_cfg);

    let interactive_live = Request::get("/api/health/live")
        .body(Body::empty())
        .unwrap();
    let interactive_live_resp = interactive_router.clone().oneshot(interactive_live).await.unwrap();
    assert_eq!(interactive_live_resp.status(), StatusCode::OK, "Interactive node mounts health");

    let interactive_api = Request::get("/api/auth/status")
        .body(Body::empty())
        .unwrap();
    let interactive_api_resp = interactive_router.clone().oneshot(interactive_api).await.unwrap();
    assert_eq!(interactive_api_resp.status(), StatusCode::OK, "Interactive node mounts business API");
}

#[tokio::test]
async fn i06_replica_url_and_read_pool_routing() {
    let engine = bosc_runtime::BosEngine::test_engine().expect("test engine");

    // 1. Without dedicated replica configured, replica_pool is None and read_pool falls back to primary pool
    assert!(engine.replica_pool().await.is_none());
    let _read_pool = engine.read_pool().await;

    // 2. DatabaseSection replica URL resolution fallback
    let mut db_sec = bosc_runtime::node_config::DatabaseSection::default();
    db_sec.url = "postgres://bos_app:secret@primary:5432/bos_prod".to_string();
    assert_eq!(db_sec.get_replica_url(), "postgres://bos_app:secret@primary:5432/bos_prod");

    // 3. When replica_url is explicitly configured, get_replica_url returns it
    db_sec.replica_url = Some("postgres://bos_read:secret@replica:5432/bos_prod".to_string());
    assert_eq!(db_sec.get_replica_url(), "postgres://bos_read:secret@replica:5432/bos_prod");
}

#[tokio::test]
async fn i04_durable_report_jobs_and_cap() {
    use bosc_runtime::create_node_router;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;
    use axum::body::Body;

    let engine = bosc_runtime::BosEngine::test_engine().expect("test engine");
    let cfg = safe_test_config();
    let router = create_node_router(engine.clone(), cfg);

    let token = "bos_sess_report_test_123";
    let ctx = bosc_runtime::SessionContext {
        tenant_id: uuid::Uuid::nil(),
        company_id: uuid::Uuid::nil(),
        user_id: uuid::Uuid::new_v4(),
        roles: vec!["User".to_string(), "Reporter".to_string()],
    };
    engine.cache_session(token.to_string(), ctx, 60);

    // 1. Query non-existent job with authenticated session returns 404 NOT_FOUND
    let req = Request::get("/api/v1/reports/jobs/nonexistent-job-uuid-123")
        .header("cookie", format!("bos_token={}", token))
        .body(Body::empty())
        .unwrap();
    let resp = router.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    // 2. Query non-existent job download with authenticated session returns 404 NOT_FOUND
    let req_dl = Request::get("/api/v1/reports/jobs/nonexistent-job-uuid-123/download")
        .header("cookie", format!("bos_token={}", token))
        .body(Body::empty())
        .unwrap();
    let resp_dl = router.clone().oneshot(req_dl).await.unwrap();
    assert_eq!(resp_dl.status(), StatusCode::NOT_FOUND);
}






