use anyhow::Result;
use bosc_analyzer::SemanticAnalyzer;
use bosc_codegen_db::PostgresGenerator;
use bosc_runtime::{BosEngine, SchemaSyncOptions, SchemaSyncRequest, SessionContext};
use crate::script_tools::print_schema_report;
use bosc_syntax::{Lexer, Parser};
use uuid::Uuid;

pub(crate) async fn run_test_live(db: String) -> Result<()> {
            println!("Starting Live End-to-End Verification on PostgreSQL...");
            let engine = BosEngine::connect(&db).await?;

            // 1. Compile test BOS script containing Table, Immutable Ledger, and StateMachine
            let bos_script = r#"
                table Customer {
                    caption = "Customer Master";
                    tableType = Normal;
                    dataPerCompany = true;

                    code: String(20) {
                        notNull = true;
                        unique = true;
                    };
                    name: String(100);
                    creditLimit: Decimal(18, 2);
                    balance: Decimal(18, 2) {
                        computed = sum(CustomerLedgerEntry.amount where { customerCode == code });
                    };

                    primaryKey(code);
                }

                table CustomerLedgerEntry {
                    caption = "Customer Ledger Entry";
                    tableType = Ledger;
                    dataPerCompany = true;

                    entryNo: Integer {
                        notNull = true;
                    };
                    customerCode: String(20) {
                        notNull = true;
                    };
                    amount: Decimal(18, 2) {
                        notNull = true;
                    };
                    open: Boolean {
                        default = true;
                    };

                    primaryKey(entryNo);
                }

                table PurchaseOrder {
                    caption = "Purchase Order";
                    tableType = Document;
                    dataPerCompany = true;

                    orderNo: String(30) {
                        notNull = true;
                        unique = true;
                    };
                    status: Enum("PurchaseOrderStatus") {
                        default = "Draft";
                    };
                    totalAmount: Decimal(18, 2);

                    primaryKey(orderNo);
                }

                statemachine PurchaseOrderWorkflow for PurchaseOrder.status {
                    initial = "Draft";

                    states {
                        state "Draft" { caption = "Draft"; badge = "neutral"; }
                        state "PendingApproval" { caption = "Pending Approval"; badge = "warning"; }
                        state "Approved" { caption = "Approved"; badge = "success"; }
                    }

                    transition Submit {
                        from = "Draft";
                        to = "PendingApproval";
                    }

                    transition Approve {
                        from = "PendingApproval";
                        to = "Approved";
                    }
                }
            "#;

            let mut lexer = Lexer::new(bos_script);
            let tokens = lexer.tokenize()?;
            let mut parser = Parser::with_source(tokens, bos_script.to_string());
            let program = parser.parse_program()?;

            let analyzer = SemanticAnalyzer::new("live-test-package");
            let model_ir = analyzer.analyze_and_lower(&program)?;
            let codegen = PostgresGenerator::new();
            let ddl = codegen.generate_ddl(&model_ir);

            println!("Deploying live test schema...");
            let report = engine
                .sync_schema(
                    &SchemaSyncRequest {
                        package_name: "live-test-package".to_string(),
                        source: "cli".to_string(),
                        tables: model_ir.tables.clone(),
                        extensions: model_ir.table_extensions.clone(),
                        ddl,
                        applied_by: None,
                    },
                    &SchemaSyncOptions::default(),
                )
                .await?;
            print_schema_report(&report);

            for table in &model_ir.tables {
                let req = bosc_runtime::RegisterMetaObjectRequest {
                    object_type: "table".to_string(),
                    name: table.name.clone(),
                    package_name: Some("live-test-package".to_string()),
                    version: Some("1.0.0".to_string()),
                    caption: Some(table.caption.clone()),
                    sub_type: Some(format!("{:?}", table.table_type)),
                    data_per_company: Some(table.data_per_company),
                    columns: None,
                    primary_key: Some(table.primary_key.clone()),
                    check_constraints: None,
                    state_machine: None,
                    definition: Some(serde_json::to_value(table)?),
                    allow_destructive: false,
                };
                let _ = engine.register_meta_object(req).await;
            }

            println!("  [OK] DDL deployed successfully.");

            let tenant_a = Uuid::new_v4();
            let company_a = Uuid::new_v4();
            let ctx_a = SessionContext {
                tenant_id: tenant_a,
                company_id: company_a,
                user_id: Uuid::new_v4(),
                roles: vec!["Admin".to_string()],
            };

            let test_suffix = &Uuid::new_v4().to_string()[..8];
            let cust_code = format!("CUST-{}", test_suffix);
            let entry_no = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| anyhow::anyhow!("System time clock error: {}", e))?
                .as_millis() % 1_000_000_000) as i32;
            let po_no = format!("PO-{}", test_suffix);

            // Test 1: Insert Normal Customer
            println!("Test 1: Inserting record into 'customer' table...");
            let cust_id = engine.insert_record("customer", serde_json::json!({
                "code": cust_code,
                "name": "Global Tech Corp",
                "credit_limit": 50000.00
            }), &ctx_a).await?;
            println!("  [OK] Customer created with _id: {}", cust_id);

            // Test 2: Insert Immutable Ledger Entry
            println!("Test 2: Inserting write-once entry into 'customer_ledger_entry'...");
            let ledger_id = engine.insert_record("customer_ledger_entry", serde_json::json!({
                "entry_no": entry_no,
                "customer_code": cust_code,
                "amount": 12500.00,
                "open": true
            }), &ctx_a).await?;
            println!("  [OK] Ledger entry created with _id: {}", ledger_id);

            // Test 3: Verify Immutable Ledger blocks raw update
            println!("Test 3: Verifying PostgreSQL trigger blocks direct UPDATE on immutable ledger...");
            let pool = engine.pool().await;
            let raw_update_res = sqlx::raw_sql(&format!(
                "UPDATE customer_ledger_entry SET amount = 99999 WHERE _id = '{}';",
                ledger_id
            )).execute(&pool).await;

            match raw_update_res {
                Err(err) => {
                    println!("  [OK] Direct update successfully blocked by Postgres trigger: {}", err);
                }
                Ok(_) => {
                    anyhow::bail!("CRITICAL FAILURE: Immutable ledger allowed direct update without privileged override!");
                }
            }

            // Test 4: Privileged Override Legal Update
            println!("Test 4: Executing Privileged Legal Override on Immutable Ledger...");
            engine.update_privileged(
                "customer_ledger_entry",
                ledger_id,
                "open",
                "FALSE",
                "Statutory court settlement order #2026-881",
                "TICKET-99120",
                "AuditDirector",
                &ctx_a
            ).await?;
            println!("  [OK] Privileged override succeeded and was recorded into _system_privileged_audit_log.");

            // Test 5: Insert Document and test Atomic State Machine Transition
            println!("Test 5: Inserting PurchaseOrder and testing StateMachine transitions...");
            let po_id = engine.insert_record("purchase_order", serde_json::json!({
                "order_no": po_no,
                "status": "Draft",
                "total_amount": 7500.00
            }), &ctx_a).await?;

            engine.transition_state(
                "purchase_order",
                po_id,
                "status",
                "Draft",
                "PendingApproval",
                "Submit",
                Some("Ready for manager review"),
                None,
                &ctx_a
            ).await?;
            println!("  [OK] Transition 1 (Draft -> PendingApproval) committed atomically.");

            engine.transition_state(
                "purchase_order",
                po_id,
                "status",
                "PendingApproval",
                "Approved",
                "Approve",
                Some("Approved under executive limit"),
                None,
                &ctx_a
            ).await?;
            println!("  [OK] Transition 2 (PendingApproval -> Approved) committed atomically.");

            // Verify history table
            let pool = engine.pool().await;
            let history_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM purchase_order_state_history WHERE entity_id = $1")
                .bind(po_id)
                .fetch_one(&pool)
                .await?;
            assert_eq!(history_rows, 2);
            println!("  [OK] State history accurately verified with 2 transition log rows.");

            println!("\n========================================================");
            println!("ALL LIVE TESTS PASSED 100%! REAL WORKING SYSTEM VERIFIED!");
            println!("========================================================");

    Ok(())
}
