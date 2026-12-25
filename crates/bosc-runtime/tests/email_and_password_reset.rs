//! End-to-end integration test for BOS native email client, `.bos` email module,
//! Secret credential redaction, and self-service password reset over real PostgreSQL
//! and a real loopback TCP RFC 5321 ESMTP server.
//!
//! Set `BOS_TEST_DATABASE_URL` (e.g. `postgres://postgres:postgres@localhost:5432/postgres`).
//! Without it, the test skips cleanly.

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use bosc_runtime::{BosEngine, FirstRunProvisionRequest, NodeConfig, create_node_router};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tower::ServiceExt;
use uuid::Uuid;

struct TestDb {
    admin_url: String,
    name: String,
    engine: BosEngine,
}

impl TestDb {
    async fn create() -> Option<Self> {
        let Ok(admin_url) = std::env::var("BOS_TEST_DATABASE_URL") else {
            eprintln!("BOS_TEST_DATABASE_URL is not set; skipping email integration test");
            return None;
        };
        let name = format!("bos_email_it_{}", Uuid::new_v4().simple());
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
        let mut email_cfg = (*engine.email_config()).clone();
        email_cfg.allow_private_relay = true;
        engine.set_email_config(email_cfg);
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

async fn start_loopback_smtp_server() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind smtp");
    let port = listener.local_addr().expect("local addr").port();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = Arc::clone(&captured);

    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };
            let store = Arc::clone(&captured_clone);
            tokio::spawn(async move {
                let (reader, mut writer) = socket.into_split();
                let mut lines = BufReader::new(reader).lines();
                if writer
                    .write_all(b"220 127.0.0.1 ESMTP BOS-Integration\r\n")
                    .await
                    .is_err()
                {
                    return;
                }
                let mut in_data = false;
                let mut current_msg = String::new();
                while let Ok(Some(line)) = lines.next_line().await {
                    if in_data {
                        if line == "." {
                            in_data = false;
                            if let Ok(mut g) = store.lock() {
                                g.push(std::mem::take(&mut current_msg));
                            }
                            let _ = writer
                                .write_all(b"250 2.0.0 Ok: queued as smtp-it-msg\r\n")
                                .await;
                        } else {
                            current_msg.push_str(&line);
                            current_msg.push('\n');
                        }
                        continue;
                    }
                    let upper = line.to_ascii_uppercase();
                    if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                        let _ = writer
                            .write_all(b"250-127.0.0.1\r\n250 AUTH PLAIN LOGIN\r\n")
                            .await;
                    } else if upper.starts_with("AUTH PLAIN") {
                        let _ = writer
                            .write_all(b"235 2.7.0 Authentication successful\r\n")
                            .await;
                    } else if upper.starts_with("MAIL FROM:") || upper.starts_with("RCPT TO:") {
                        let _ = writer.write_all(b"250 2.1.0 Ok\r\n").await;
                    } else if upper == "DATA" {
                        in_data = true;
                        let _ = writer
                            .write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")
                            .await;
                    } else if upper == "QUIT" {
                        let _ = writer.write_all(b"221 2.0.0 Bye\r\n").await;
                        break;
                    } else {
                        let _ = writer.write_all(b"250 Ok\r\n").await;
                    }
                }
            });
        }
    });

    (port, captured)
}

async fn json_call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(tok) = token {
        builder = builder.header("authorization", format!("Bearer {tok}"));
    }
    let req = if let Some(b) = body {
        builder
            .header("content-type", "application/json")
            .body(Body::from(b.to_string()))
            .expect("build request")
    } else {
        builder.body(Body::empty()).expect("build request")
    };
    let resp = app.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 2 * 1024 * 1024)
        .await
        .expect("read body");
    let parsed = serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|_| json!({}));
    (status, parsed)
}

#[tokio::test]
async fn email_client_and_password_reset_e2e() {
    let Some(tdb) = TestDb::create().await else {
        return;
    };

    let (smtp_port, captured_emails) = start_loopback_smtp_server().await;

    let prov_req = FirstRunProvisionRequest {
        database: None,
        storage_strategy: Some("shared_rls".to_string()),
        storage_strategy_confirmed: true,
        india_residency_confirmed: false,
        india_backup_checklist_confirmed: false,
        import_base_packages: true,
        packages: Vec::new(),
        tenant_code: Some("DEFAULT".to_string()),
        tenant_name: Some("Default Tenant".to_string()),
        company_code: Some("MAIN_COMPANY".to_string()),
        company_name: Some("Main Enterprise".to_string()),
        company_template: Some("setup_only".to_string()),
        base_currency: Some("USD".to_string()),
        country_code: Some("US".to_string()),
        admin_username: Some("admin".to_string()),
        admin_email: Some("admin@example.test".to_string()),
        admin_password: Some("InitialPass#2026".to_string()),
        admin_display_name: Some("Platform Admin".to_string()),
        fiscal_year_start_month: None,
        setup_token: None,
        email_configure_later: false,
        email_connector: Some("smtp".to_string()),
        email_from_name: Some("BOS Test".to_string()),
        email_from_address: Some("noreply@example.test".to_string()),
        email_reply_to: None,
        email_smtp_host: Some("127.0.0.1".to_string()),
        email_smtp_port: Some(smtp_port),
        email_smtp_tls_mode: Some("none".to_string()),
        email_smtp_username: None,
        email_smtp_password: None,
        email_api_endpoint: None,
        email_api_key: None,
        email_public_base_url: Some("https://erp.example.test".to_string()),
    };
    tdb.engine
        .first_run_provision(prov_req)
        .await
        .expect("first_run_provision must succeed");

    let mut node_cfg = NodeConfig::default();
    node_cfg.network.cors_origins = vec!["http://localhost:3000".to_string()];
    node_cfg.email.allow_private_relay = true;
    node_cfg.email.public_base_url = Some("https://erp.example.test".to_string());
    tdb.engine.set_email_config(node_cfg.email.clone());

    let app = create_node_router(tdb.engine.clone(), node_cfg);

    // 1. Login as admin
    let (st, login_json) = json_call(
        &app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({
            "username": "admin",
            "password": "InitialPass#2026"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "login failed: {login_json}");
    let token = login_json["token"]
        .as_str()
        .expect("session token")
        .to_string();

    // 2. Configure EmailSetup.publicBaseUrl and create SMTP EmailAccount
    let (st, setup_list) = json_call(
        &app,
        Method::GET,
        "/api/entities/EmailSetup",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "list EmailSetup failed: {setup_list}");
    let setup_row = setup_list
        .as_array()
        .and_then(|arr| arr.first())
        .or_else(|| setup_list["records"].as_array().and_then(|arr| arr.first()))
        .or_else(|| setup_list["data"].as_array().and_then(|arr| arr.first()))
        .or_else(|| setup_list["items"].as_array().and_then(|arr| arr.first()))
        .and_then(|row| if row.get("_id").is_some() { Some(row) } else { row.get("data") })
        .expect("seeded EmailSetup row must be returned");
    let id = setup_row["_id"]
        .as_str()
        .expect("seeded EmailSetup _id must be returned")
        .to_string();
    let setup_ver = setup_row["_system_version"].as_i64().unwrap_or(1);
    let (st, setup_res) = json_call(
        &app,
        Method::PUT,
        &format!("/api/entities/EmailSetup/{id}"),
        Some(&token),
        Some(json!({
            "_system_version": setup_ver,
            "publicBaseUrl": "https://erp.example.test",
            "defaultAccountId": "PRIMARY_SMTP",
            "isEnabled": true
        })),
    )
    .await;
    assert!(st.is_success(), "update EmailSetup failed ({st}): {setup_res}");

    let (st, acc_res) = json_call(
        &app,
        Method::POST,
        "/api/entities/EmailAccount",
        Some(&token),
        Some(json!({
            "accountId": "PRIMARY_SMTP",
            "name": "Primary Loopback SMTP",
            "connectorType": "SMTP",
            "senderName": "BOS Identity",
            "senderEmail": "identity@example.test",
            "smtpHost": "127.0.0.1",
            "smtpPort": smtp_port,
            "tlsMode": "None",
            "smtpUsername": "mailer",
            "smtpPassword": "TopSecretSmtpPassword!",
            "isDefault": true,
            "isActive": true
        })),
    )
    .await;
    assert!(st.is_success(), "create EmailAccount failed ({st}): {acc_res}");
    let acc_id = acc_res["_id"]
        .as_str()
        .expect("created EmailAccount _id")
        .to_string();

    // Verify Secret preservation when updating EmailAccount with blank smtpPassword
    let (st, upd_acc_res) = json_call(
        &app,
        Method::PUT,
        &format!("/api/entities/EmailAccount/{acc_id}"),
        Some(&token),
        Some(json!({
            "_system_version": 1,
            "name": "Primary Loopback SMTP Updated",
            "smtpPassword": ""
        })),
    )
    .await;
    assert!(
        st.is_success(),
        "update EmailAccount failed ({st}): {upd_acc_res}"
    );

    // 3. Verify Secret field masking on entity read
    let (st, accounts_json) = json_call(
        &app,
        Method::GET,
        "/api/entities/EmailAccount",
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "list EmailAccount failed: {accounts_json}");
    let serialized = accounts_json.to_string();
    assert!(
        !serialized.contains("TopSecretSmtpPassword!"),
        "Secret smtpPassword must never leak through entity API: {serialized}"
    );

    // 4. Send test email via /api/email/test and verify real SMTP delivery + diagnostics update
    let (st, test_res) = json_call(
        &app,
        Method::POST,
        "/api/email/test",
        Some(&token),
        Some(json!({
            "accountId": "PRIMARY_SMTP",
            "to": "ops@example.org"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "/api/email/test failed: {test_res}");
    assert_eq!(test_res["success"], json!(true));

    let (st, acc_after) = json_call(
        &app,
        Method::GET,
        &format!("/api/entities/EmailAccount/{acc_id}"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "get EmailAccount failed: {acc_after}");
    assert!(
        !acc_after.to_string().contains("TopSecretSmtpPassword!"),
        "Secret smtpPassword leaked in detail view: {acc_after}"
    );
    let last_status = acc_after["last_test_status"]
        .as_str()
        .or_else(|| acc_after["lastTestStatus"].as_str())
        .or_else(|| acc_after["record"]["last_test_status"].as_str())
        .or_else(|| acc_after["record"]["lastTestStatus"].as_str())
        .unwrap_or("");
    assert!(
        last_status.starts_with("OK ("),
        "Expected OK test status, got: {acc_after}"
    );

    // 5. Request password reset via public /api/auth/forgot-password
    let (st, forgot_res) = json_call(
        &app,
        Method::POST,
        "/api/auth/forgot-password",
        None,
        Some(json!({ "identifier": "admin@example.test" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "forgot-password failed: {forgot_res}");
    assert_eq!(forgot_res["success"], json!(true));

    // Process email outbox deterministically (also covers Interactive nodes)
    let (st, proc_res) = json_call(
        &app,
        Method::POST,
        "/api/email/outbox/process",
        Some(&token),
        Some(json!({ "batch_size": 20 })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "email outbox process failed: {proc_res}");

    // Allow any spawned background flush to settle
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let reset_raw = {
        let g = captured_emails.lock().expect("lock captured");
        g.iter()
            .find(|raw| raw.contains("bos_claim_"))
            .cloned()
            .unwrap_or_else(|| panic!("Expected password reset email with bos_claim_ token; got {} messages: {:?}", g.len(), *g))
    };
    // Decode quoted-printable soft line breaks and `=3D` (`=`) before inspecting claim URL/token.
    let normalized = reset_raw
        .replace("=\r\n", "")
        .replace("=\n", "")
        .replace("=3D", "=");
    assert!(
        normalized.contains("https://erp.example.test/?claim_token=bos_claim_"),
        "Reset email must contain resolved claimUrl: {normalized}"
    );
    let idx = normalized.find("bos_claim_").expect("bos_claim_ prefix");
    let claim_token: String = normalized[idx..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    assert!(claim_token.len() > 20, "Invalid extracted claim token: {claim_token}");

    // 6. Verify claim token via /api/auth/claim/verify
    let (st, verify_res) = json_call(
        &app,
        Method::POST,
        "/api/auth/claim/verify",
        None,
        Some(json!({ "token": claim_token })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "claim/verify failed: {verify_res}");
    assert_eq!(verify_res["valid"], json!(true));
    assert_eq!(verify_res["username"], json!("admin"));

    // 7. Consume claim token to set new password via /api/auth/claim/consume
    let (st, consume_res) = json_call(
        &app,
        Method::POST,
        "/api/auth/claim/consume",
        None,
        Some(json!({
            "token": claim_token,
            "password": "RotatedPass#2026!",
            "dpdp_consent": true,
            "dpdp_notice_version": "2023-act-v1"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "claim/consume failed: {consume_res}");
    assert_eq!(consume_res["authenticated"], json!(true));

    // Flush password-changed security notification email
    let _ = json_call(
        &app,
        Method::POST,
        "/api/email/outbox/process",
        Some(&token),
        Some(json!({ "batch_size": 20 })),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    // 8. Verify old password fails and new password succeeds
    let (st_old, _) = json_call(
        &app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({
            "username": "admin",
            "password": "InitialPass#2026"
        })),
    )
    .await;
    assert_ne!(st_old, StatusCode::OK, "Old password must be rejected after reset");

    let (st_new, login_new) = json_call(
        &app,
        Method::POST,
        "/api/auth/login",
        None,
        Some(json!({
            "username": "admin",
            "password": "RotatedPass#2026!"
        })),
    )
    .await;
    assert_eq!(st_new, StatusCode::OK, "New password login failed: {login_new}");
    assert_eq!(login_new["authenticated"], json!(true));

    // Verify security notification email arrived too
    let has_pwd_changed = {
        let g = captured_emails.lock().expect("lock captured");
        g.iter().any(|raw| raw.contains("password was changed"))
    };
    assert!(has_pwd_changed, "Expected AUTH_PASSWORD_CHANGED security alert email");

    tdb.drop().await;
}
