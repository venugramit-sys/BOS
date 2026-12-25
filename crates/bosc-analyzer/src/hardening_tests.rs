//! Compiler hardening tests: exact FlowField SQL for every supported filter shape, refusal of every
//! unsupported shape, string formula/check parsing, `ctx.decimal` text, destructive DDL, and the
//! publish gate.

use crate::*;
use bosc_syntax::{parse_program_strict, Lexer, Parser};

fn program(src: &str) -> bosc_syntax::Program {
    let tokens = Lexer::new(src).tokenize_for_parser().expect("lex");
    Parser::with_source(tokens, src.to_string()).parse_program().expect("parse")
}

fn recovering(src: &str) -> ModelIR {
    SemanticAnalyzer::new("bos.test").lower_recovering(&program(src))
}

fn errors(model: &ModelIR) -> Vec<&CompilerDiagnosticIR> {
    model.diagnostics.iter().filter(|d| d.severity == DiagnosticSeverity::Error).collect()
}

/// Lowers one FlowField declared on `Customer` (sql `customer`) over `CustomerLedgerEntry`
/// (sql `customer_ledger_entry`) and returns its SQL subquery.
fn flowfield_sql(formula: &str, per_company: bool) -> Result<String, Vec<CompilerDiagnosticIR>> {
    let src = format!(
        r#"
        table Customer {{
            dataPerCompany = {per_company};
            no: String(20);
            name: String(100);
            calc: Decimal(18, 2) {{ computed = {formula}; }};
            primaryKey(no);
        }}
        "#
    );
    let model = recovering(&src);
    let errs: Vec<CompilerDiagnosticIR> = errors(&model).into_iter().cloned().collect();
    if !errs.is_empty() {
        assert!(model.tables[0].flow_fields.is_empty(), "a refused FlowField must not be emitted");
        return Err(errs);
    }
    Ok(model.tables[0].flow_fields[0].sql_subquery.clone())
}

const E: &str = "\"customer_ledger_entry\"";

#[test]
fn flowfield_sum_eq_parent_field() {
    assert_eq!(
        flowfield_sql("sum(CustomerLedgerEntry.amount where { customerNo == no })", false).unwrap(),
        format!("(SELECT COALESCE(SUM(\"amount\"), 0) FROM {E} WHERE {E}.\"customer_no\" = \"customer\".\"no\")")
    );
}

#[test]
fn flowfield_company_scoping_wraps_the_filter() {
    assert_eq!(
        flowfield_sql("sum(CustomerLedgerEntry.amount where { customerNo == no })", true).unwrap(),
        format!(
            "(SELECT COALESCE(SUM(\"amount\"), 0) FROM {E} WHERE ({E}.\"customer_no\" = \"customer\".\"no\") AND {E}.\"_company_id\" = \"customer\".\"_company_id\")"
        )
    );
}

#[test]
fn flowfield_count_ne_string_literal() {
    assert_eq!(
        flowfield_sql("count(CustomerLedgerEntry where { status != \"Closed\" })", false).unwrap(),
        format!("(SELECT COUNT(*) FROM {E} WHERE {E}.\"status\" <> 'Closed')")
    );
}

#[test]
fn flowfield_exist_with_ordering_operators_and_precedence() {
    assert_eq!(
        flowfield_sql(
            "exist(CustomerLedgerEntry where { amount < 0 && amount <= 10 || amount > 100 && amount >= 1000 })",
            false
        )
        .unwrap(),
        format!(
            "(SELECT EXISTS(SELECT 1 FROM {E} WHERE (({E}.\"amount\" < 0 AND {E}.\"amount\" <= 10) OR ({E}.\"amount\" > 100 AND {E}.\"amount\" >= 1000))))"
        )
    );
}

#[test]
fn flowfield_lookup_with_in_list_and_and() {
    assert_eq!(
        flowfield_sql(
            "lookup(CustomerLedgerEntry.description where { entryType in [\"Invoice\", \"Payment\"] && customerNo == no })",
            false
        )
        .unwrap(),
        format!(
            "(SELECT \"description\" FROM {E} WHERE ({E}.\"entry_type\" IN ('Invoice', 'Payment') AND {E}.\"customer_no\" = \"customer\".\"no\") LIMIT 1)"
        )
    );
}

#[test]
fn flowfield_not_and_null_tests() {
    assert_eq!(
        flowfield_sql("count(CustomerLedgerEntry where { !(closedAt == null) && dueDate != null })", false).unwrap(),
        format!("(SELECT COUNT(*) FROM {E} WHERE (NOT ({E}.\"closed_at\" IS NULL) AND {E}.\"due_date\" IS NOT NULL))")
    );
}

#[test]
fn flowfield_min_max_average_clock_negative_and_member_values() {
    assert_eq!(
        flowfield_sql("min(CustomerLedgerEntry.amount where { postedAt <= now() })", false).unwrap(),
        format!("(SELECT MIN(\"amount\") FROM {E} WHERE {E}.\"posted_at\" <= NOW())")
    );
    assert_eq!(
        flowfield_sql("max(CustomerLedgerEntry.amount where { dueDate < today() })", false).unwrap(),
        format!("(SELECT MAX(\"amount\") FROM {E} WHERE {E}.\"due_date\" < CURRENT_DATE)")
    );
    assert_eq!(
        flowfield_sql("avg(CustomerLedgerEntry.amount where { amount > -5 || amount == 1.25 })", false).unwrap(),
        format!("(SELECT COALESCE(AVG(\"amount\"), 0) FROM {E} WHERE ({E}.\"amount\" > -5 OR {E}.\"amount\" = 1.25))")
    );
    assert_eq!(
        flowfield_sql("count(CustomerLedgerEntry where { customerNo == this.no || customerNo == Customer.no })", false)
            .unwrap(),
        format!("(SELECT COUNT(*) FROM {E} WHERE ({E}.\"customer_no\" = \"customer\".\"no\" OR {E}.\"customer_no\" = \"customer\".\"no\"))")
    );
}

#[test]
fn flowfield_boolean_column_and_empty_list() {
    assert_eq!(
        flowfield_sql("count(CustomerLedgerEntry where { open && !blocked })", false).unwrap(),
        format!("(SELECT COUNT(*) FROM {E} WHERE ({E}.\"open\" = TRUE AND NOT ({E}.\"blocked\" = TRUE)))")
    );
    assert_eq!(
        flowfield_sql("count(CustomerLedgerEntry where { status in [] })", false).unwrap(),
        format!("(SELECT COUNT(*) FROM {E} WHERE FALSE)")
    );
}

#[test]
fn flowfield_unsupported_shapes_are_errors_never_true() {
    let cases = [
        "count(CustomerLedgerEntry where { status in openStatuses })",
        "count(CustomerLedgerEntry where { status in \"Open\" })",
        "count(CustomerLedgerEntry where { true })",
        "count(CustomerLedgerEntry where { 1 })",
        "count(CustomerLedgerEntry where { amount + 1 })",
        "count(CustomerLedgerEntry where { amount > random() })",
        "count(CustomerLedgerEntry where { amount > rec.qty * 2 })",
        "count(CustomerLedgerEntry where { amount > -qty })",
        "count(CustomerLedgerEntry where { this.no == customerNo })",
        "count(CustomerLedgerEntry where { 5 == amount })",
        "count(CustomerLedgerEntry where { status == [\"A\"] })",
        "count(CustomerLedgerEntry where { null == null })",
        "count(CustomerLedgerEntry where { f(x).y == 1 })",
    ];
    for formula in cases {
        let errs = flowfield_sql(formula, true).expect_err(formula);
        assert!(
            errs.iter().any(|d| d.code == diag_codes::INVALID_PROPERTY_VALUE && d.message.contains("computed")),
            "{formula}: {errs:#?}"
        );
    }
}

#[test]
fn unsupported_flowfield_filter_fails_analyze_and_lower() {
    let src = r#"
        table Customer {
            no: String(20);
            calc: Integer { computed = count(CustomerLedgerEntry where { status in openStatuses }); };
            primaryKey(no);
        }
    "#;
    let err = SemanticAnalyzer::new("bos.test").analyze_and_lower(&program(src)).expect_err("must refuse");
    assert!(err.to_string().contains("computed"), "{err}");
}

// ---------------- string formula / check / validate ----------------

fn column<'a>(model: &'a ModelIR, name: &str) -> &'a ColumnIR {
    model.tables[0].columns.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("column {name}"))
}

#[test]
fn string_formula_and_check_lower_like_expressions() {
    let model = recovering(
        r#"
        table SalesLine {
            no: String(20);
            quantity: Decimal { check = "quantity >= 0"; };
            unitPrice: Decimal { validate = "unitPrice > 0 && unitPrice < 1000000"; };
            status: String(20) { check = "status in [\"Open\", \"Released\"]"; };
            lineAmount: Decimal { formula = "round(quantity * unitPrice, 2)"; };
            label: String(50) { formula = "coalesce(status, 'n/a')"; };
            primaryKey(no);
        }
        "#,
    );
    assert!(errors(&model).is_empty(), "{:#?}", model.diagnostics);
    assert_eq!(column(&model, "quantity").check_constraint.as_deref(), Some("(\"quantity\" >= 0)"));
    assert_eq!(
        column(&model, "unitPrice").check_constraint.as_deref(),
        Some("((\"unit_price\" > 0) AND (\"unit_price\" < 1000000))")
    );
    assert_eq!(column(&model, "status").check_constraint.as_deref(), Some("(\"status\" IN ('Open', 'Released'))"));
    assert_eq!(column(&model, "lineAmount").formula.as_deref(), Some("round((\"quantity\" * \"unit_price\"), 2)"));
}

#[test]
fn string_formula_rejects_sql_statements_and_trailing_input() {
    let hostile = [
        ("formula", "quantity; DROP TABLE customer"),
        ("formula", "quantity * unitPrice extra"),
        ("check", "1); DROP TABLE customer; --"),
        ("check", ""),
        ("check", "quantity >= 0 OR 1=1"),
        ("validate", "pg_sleep(10) > 0"),
        ("formula", "quantity -- comment"),
        ("check", "status in openStatuses"),
    ];
    for (prop, text) in hostile {
        let src = format!(
            "table T {{ no: String(20); quantity: Decimal {{ {prop} = \"{}\"; }}; primaryKey(no); }}",
            text.replace('"', "\\\"")
        );
        let model = recovering(&src);
        let col = column(&model, "quantity");
        assert!(col.formula.is_none() && col.check_constraint.is_none(), "{prop}={text:?} stored: {col:#?}");
        assert!(
            errors(&model).iter().any(|d| d.code == diag_codes::INVALID_PROPERTY_VALUE),
            "{prop}={text:?}: {:#?}",
            model.diagnostics
        );
    }
}

// ---------------- ctx.decimal text in validate guards ----------------

#[test]
fn ctx_decimal_accepts_only_decimal_literal_text() {
    for ok in ["0", "-1", "150.50", "-0.0001", "12345678901234567890"] {
        assert!(crate::script_pipeline::is_decimal_literal_text(ok), "{ok}");
    }
    for bad in ["", "-", "1.", ".5", "1e5", "1_000", "+1", "1.2.3", "0x10", "1; select 1", "abc", " 1"] {
        assert!(!crate::script_pipeline::is_decimal_literal_text(bad), "{bad}");
    }
}

#[test]
fn ctx_decimal_non_numeric_string_is_an_error_and_no_check_is_invented() {
    let model = recovering(
        r#"
        table OrderLine {
            id: Id;
            quantity: Decimal(18, 2) {
                validate(val) {
                    if (val <= ctx.decimal("0) OR (1=1")) {
                        error("Quantity must be positive");
                    }
                }
            };
            primaryKey(id);
        }
        "#,
    );
    let qty = model.tables[0].columns.iter().find(|c| c.sql_name == "quantity").expect("quantity");
    assert!(qty.check_constraint.is_none(), "{:?}", qty.check_constraint);
    assert!(
        model.diagnostics.iter().any(|d| d.code == diag_codes::DECIMAL_LITERAL_INVALID && d.severity == DiagnosticSeverity::Error),
        "{:#?}",
        model.diagnostics
    );
}

#[test]
fn ctx_decimal_numeric_string_still_becomes_a_check() {
    let model = recovering(
        r#"
        table OrderLine {
            id: Id;
            quantity: Decimal(18, 2) {
                validate(val) {
                    if (val <= ctx.decimal("-2.50")) {
                        error("too small");
                    }
                }
            };
            primaryKey(id);
        }
        "#,
    );
    let qty = model.tables[0].columns.iter().find(|c| c.sql_name == "quantity").expect("quantity");
    assert_eq!(qty.check_constraint.as_deref(), Some("(\"quantity\" > -2.50)"));
}

// ---------------- destructive DDL ----------------

#[test]
fn forbidden_ddl_is_case_insensitive_and_whitespace_normalized() {
    use crate::script_pipeline::find_forbidden_ddl;
    let hits = |s: &str| find_forbidden_ddl(s).into_iter().map(|(k, _, _)| k).collect::<Vec<_>>();
    assert_eq!(hits("const q = \"drop   table customer\";"), vec!["DROP TABLE"]);
    assert_eq!(hits("ctx.sql(`Drop\n\tSchema public`)"), vec!["DROP SCHEMA"]);
    assert_eq!(hits("run('DROP DATABASE bos')"), vec!["DROP DATABASE"]);
    assert_eq!(hits("run('drop index idx_a')"), vec!["DROP INDEX"]);
    assert_eq!(hits("run('truncate customer')"), vec!["TRUNCATE"]);
    assert_eq!(hits("run('TRUNCATE TABLE customer')"), vec!["TRUNCATE"]);
    assert_eq!(hits("run('alter table customer drop column name')"), vec!["ALTER TABLE ... DROP"]);
    assert!(hits("run('alter table customer add column x int; drop_tmp()')").is_empty());
    assert!(hits("const dropTable = truncate(name); dropIndex();").is_empty());
    assert!(hits("// drop table customer\nconst x = 1;").is_empty());
}

#[test]
fn lowercase_ddl_in_a_codeunit_blocks_publish() {
    // Real newline between DROP and TABLE (raw-string `\n` is two characters and would not match).
    let src = "
        codeunit Cleaner {
            run() {
                const sql = \"drop
 table customer\";
                return sql;
            }
        }
    ";
    let model = recovering(src);
    assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::RAW_DDL_FORBIDDEN));
    let err = SemanticAnalyzer::new("bos.test").compile_for_publish(&program(src)).expect_err("publish must refuse");
    assert!(err.diagnostics().iter().any(|d| d.code == diag_codes::RAW_DDL_FORBIDDEN), "{err}");
}

// ---------------- publish gate ----------------

const CLEAN: &str = r#"
    table Customer {
        no: String(20);
        name: String(100);
        primaryKey(no);
    }

    page CustomerCard for Customer {
        pageType = Card;
        layout {
            area(Content) {
                group(General) {
                    field(no);
                    field(name);
                }
            }
        }
    }
"#;

#[test]
fn publish_accepts_a_clean_package() {
    let model = SemanticAnalyzer::new("bos.test").compile_for_publish(&program(CLEAN)).expect("clean source publishes");
    assert_eq!(model.tables.len(), 1);
    assert_eq!(model.pages.len(), 1);
    let model = SemanticAnalyzer::new("bos.test")
        .compile_sources_for_publish(&[(Some("customer.bos"), CLEAN)], &[])
        .expect("clean sources publish");
    assert_eq!(model.pages.len(), 1);
}

#[test]
fn publish_refuses_script_errors_that_analyze_and_lower_accepts() {
    let src = r#"
        codeunit Bad {
            run() {
                eval("1+1");
            }
        }
    "#;
    assert!(SemanticAnalyzer::new("bos.test").analyze_and_lower(&program(src)).is_ok());
    let err = SemanticAnalyzer::new("bos.test").compile_for_publish(&program(src)).expect_err("publish refuses eval");
    assert!(err.diagnostics().iter().any(|d| d.code == diag_codes::EVAL_FORBIDDEN), "{err}");
}

#[test]
fn publish_refuses_unknown_page_type() {
    let src = CLEAN.replace("pageType = Card;", "pageType = Cardd;");
    assert!(SemanticAnalyzer::new("bos.test").analyze_and_lower(&program(&src)).is_ok());
    let err = SemanticAnalyzer::new("bos.test").compile_for_publish(&program(&src)).expect_err("BOS3010 refuses publish");
    assert!(err.diagnostics().iter().any(|d| d.code == diag_codes::PAGE_TYPE_UNKNOWN), "{err}");

    let model = SemanticAnalyzer::new("bos.test").lower_recovering(&program(&src));
    let catalog = ModelCatalog::new(vec![&model]).closed();
    let page_err = compile_page_for_publish(&model.pages[0], &[], &catalog).expect_err("no Card substitution");
    assert!(page_err.diagnostics.iter().any(|d| d.code == "BOS3010"), "{page_err}");
    assert!(compile_page_for_publish(&recovering(CLEAN).pages[0], &[], &ModelCatalog::new(vec![&recovering(CLEAN)]).closed()).is_ok());
}

#[test]
fn publish_refuses_missing_developer_extension_anchor() {
    let src = format!(
        "{CLEAN}\n pageextension CustomerCardExt extends CustomerCard {{ layout {{ addAfter(doesNotExist) {{ field(name); }} }} }}"
    );
    let err = SemanticAnalyzer::new("bos.test").compile_for_publish(&program(&src)).expect_err("BOS3007 refuses publish");
    assert!(err.diagnostics().iter().any(|d| d.code == diag_codes::PAGE_EXT_ANCHOR_MISSING), "{err}");
}

#[test]
fn publish_forces_a_closed_catalog() {
    let src = CLEAN.replace("page CustomerCard for Customer", "page CustomerCard for Vendor");
    let open = SemanticAnalyzer::new("bos.test").lower_units_with_catalog(&[(None, &program(&src))], &[], false);
    assert!(
        !open.diagnostics.iter().any(|d| d.severity == DiagnosticSeverity::Error && d.code == diag_codes::PAGE_TABLE_UNKNOWN),
        "open catalog keeps unknown tables as warnings: {:#?}",
        open.diagnostics
    );
    let err = SemanticAnalyzer::new("bos.test").compile_for_publish(&program(&src)).expect_err("closed catalog");
    assert!(err.diagnostics().iter().any(|d| d.code == diag_codes::PAGE_TABLE_UNKNOWN), "{err}");
}

#[test]
fn publish_refuses_any_syntax_error_instead_of_lowering_a_partial_ast() {
    let broken = format!("{CLEAN}\n table Broken {{ no: String(20) primaryKey(no); }}");
    let mut parser = Parser::with_source(Lexer::new(&broken).tokenize_for_parser().expect("lex"), broken.clone());
    let (partial, errs) = parser.parse_program_recovering();
    assert!(!errs.is_empty() && !partial.items.is_empty(), "recovering parser keeps a partial AST");
    assert!(parse_program_strict(&broken).is_err());
    let err = SemanticAnalyzer::new("bos.test")
        .compile_sources_for_publish(&[(Some("broken.bos"), &broken)], &[])
        .expect_err("syntax error refuses publish");
    assert!(matches!(err, PublishError::Syntax { ref file, .. } if file == "broken.bos"), "{err}");
}

#[test]
fn lower_recovering_stays_infallible_for_the_lsp() {
    let src = r#"
        table Customer {
            no: String(20);
            calc: Integer { computed = count(CustomerLedgerEntry where { status in openStatuses }); };
            amount: Decimal { formula = "1; DROP TABLE x"; };
            primaryKey(no);
        }
        codeunit Bad { run() { eval("1"); const q = "TRUNCATE customer"; } }
    "#;
    let model = recovering(src);
    assert_eq!(model.tables.len(), 1);
    assert_eq!(model.codeunits.len(), 1);
    assert!(errors(&model).len() >= 4, "{:#?}", model.diagnostics);
}

// ---------------- property tests ----------------

mod props {
    use super::*;
    use proptest::prelude::*;

    fn leaf() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("status".to_string()),
            Just("amount".to_string()),
            Just("no".to_string()),
            Just("this.no".to_string()),
            Just("Customer.no".to_string()),
            Just("\"Open\"".to_string()),
            Just("0".to_string()),
            Just("-5".to_string()),
            Just("1.25".to_string()),
            Just("null".to_string()),
            Just("true".to_string()),
            Just("now()".to_string()),
            Just("random()".to_string()),
            Just("[\"A\", \"B\"]".to_string()),
            Just("[]".to_string()),
        ]
    }

    fn filter() -> impl Strategy<Value = String> {
        leaf().prop_recursive(4, 24, 2, |inner| {
            prop_oneof![
                (inner.clone(), prop::sample::select(vec!["==", "!=", "<", "<=", ">", ">=", "in", "&&", "||", "+", "*"]), inner.clone())
                    .prop_map(|(l, op, r)| format!("({l} {op} {r})")),
                inner.prop_map(|e| format!("!({e})")),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        /// Whatever the filter, a FlowField either lowers to a predicate that references the target
        /// table (or the empty-list FALSE) or is refused. It never degrades to an always-true WHERE.
        #[test]
        fn flowfield_filter_never_widens_to_true(f in filter()) {
            match flowfield_sql(&format!("count(CustomerLedgerEntry where {{ {f} }})"), false) {
                Ok(sql) => {
                    let where_part = sql.split(" WHERE ").nth(1).unwrap_or_default();
                    prop_assert!(!where_part.trim_end_matches(')').trim().eq_ignore_ascii_case("TRUE"), "{f} -> {sql}");
                    prop_assert!(!where_part.contains("(TRUE") && !where_part.starts_with("TRUE"), "{f} -> {sql}");
                    prop_assert!(where_part.contains(E) || where_part.contains("FALSE"), "{f} -> {sql}");
                }
                Err(errs) => prop_assert!(!errs.is_empty()),
            }
        }
    }
}
