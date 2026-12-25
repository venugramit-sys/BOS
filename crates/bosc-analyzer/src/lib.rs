use bosc_syntax::ast::*;
use bosc_ir::*;
use thiserror::Error;

pub mod script_pipeline;
pub mod bytecode_compiler;
pub mod page_merger;
pub mod page_expr;
pub mod page_resolver;
pub mod report_merger;
pub mod report_resolver;
mod page_check;
mod page_lower;
#[cfg(test)]
mod page_tests;
#[cfg(test)]
mod report_tests;
#[cfg(test)]
mod hardening_tests;
pub use script_pipeline::strip_typescript;
pub use bytecode_compiler::BytecodeCompiler;
pub mod wasm_transpiler;
pub use wasm_transpiler::{can_transpile_to_wasm, transpile_codeunit_to_wasm, transpile_method_to_wat};
pub use page_merger::{merge_page_detailed, merge_page_with_extensions, sort_extensions_for_merge, MergeOrphan, MergeOutcome};
pub use page_check::check_pages_with_catalog;
pub mod publish;
pub use publish::{compile_page_for_publish, ensure_publishable, PagePublishError, PublishError};
pub use page_resolver::{compile_page, prettify_caption, ModelCatalog, PageCatalog, PageCompileResult};

#[derive(Debug, Error)]
pub enum AnalyzerError {
    #[error("Unknown type: {0}")]
    UnknownType(String),
    #[error("Target table not found: {0}")]
    TableNotFound(String),
    #[error("Invalid state transition in {0}: from {1} to {2}")]
    InvalidTransition(String, String, String),
    #[error("Invalid property '{property}' on {owner}: {reason}")]
    InvalidProperty { owner: String, property: String, reason: String },
}

pub(crate) fn property_text(value: &Expr) -> Option<String> {
    match value {
        Expr::StringLit(s) | Expr::Ident(s) => Some(s.clone()),
        _ => None,
    }
}

pub(crate) fn parse_data_classification(owner: &str, value: &Expr) -> Result<DataClassificationIR, AnalyzerError> {
    const VALID: &str = "CustomerContent, EUII, EUPI, OII, AccountData, SystemMetadata, ToBeClassified";
    let raw = property_text(value).ok_or_else(|| AnalyzerError::InvalidProperty {
        owner: owner.to_string(),
        property: "dataClassification".to_string(),
        reason: format!("expected one of {VALID}"),
    })?;
    DataClassificationIR::parse(&raw).ok_or_else(|| AnalyzerError::InvalidProperty {
        owner: owner.to_string(),
        property: "dataClassification".to_string(),
        reason: format!("'{raw}' is not one of {VALID}"),
    })
}

/// Lower a field `formula` / `check` / `validate` value to a SQL fragment.
///
/// A string value is BOS expression text (`formula = "quantity * unitPrice"`): it must parse as exactly
/// one expression with the BOS expression parser and is then lowered like the unquoted form. Raw SQL,
/// `;`, and statements are rejected. Identifiers become quoted snake_case column names.
pub(crate) fn expr_to_sql_fragment(expr: &Expr) -> Result<String, String> {
    match expr {
        Expr::StringLit(text) => {
            // SQL comment markers survive a BOS parse (`quantity -- x` becomes subtraction).
            // Reject them in the authored text so a string formula cannot smuggle comments.
            if text.contains("--") || text.contains("/*") || text.contains("*/") || text.contains(';') {
                return Err(format!(
                    "\"{text}\" is not a single BOS expression: SQL comments and ';' are forbidden"
                ));
            }
            let parsed = bosc_syntax::parse_single_expression(text)
                .map_err(|e| format!("\"{text}\" is not a single BOS expression: {e}"))?;
            if expr_has_literal_comparison(&parsed) {
                return Err(format!(
                    "\"{text}\" compares two literals; write a condition over fields of this record"
                ));
            }
            expr_to_sql_term(&parsed)
        }
        other => expr_to_sql_term(other),
    }
}

fn expr_is_sql_literal(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::IntLit(_)
            | Expr::DecimalLit(_)
            | Expr::StringLit(_)
            | Expr::BoolLit(_)
            | Expr::NullLit
    )
}

/// `1 = 1`, `'x' = 'x'`, and similar tautologies/contradictions have no place in a stored formula or CHECK.
fn expr_has_literal_comparison(expr: &Expr) -> bool {
    match expr {
        Expr::Binary { left, op, right }
            if matches!(
                op,
                BinaryOp::Eq
                    | BinaryOp::NotEq
                    | BinaryOp::Lt
                    | BinaryOp::Lte
                    | BinaryOp::Gt
                    | BinaryOp::Gte
            ) && expr_is_sql_literal(left)
                && expr_is_sql_literal(right) =>
        {
            true
        }
        Expr::Binary { left, right, .. } => {
            expr_has_literal_comparison(left) || expr_has_literal_comparison(right)
        }
        Expr::Unary { operand, .. } => expr_has_literal_comparison(operand),
        Expr::Call { args, .. } => args.iter().any(expr_has_literal_comparison),
        Expr::ArrayLit(items) => items.iter().any(expr_has_literal_comparison),
        _ => false,
    }
}

fn expr_to_sql_term(expr: &Expr) -> Result<String, String> {
    match expr {
        Expr::StringLit(s) => Ok(format!("'{}'", s.replace('\'', "''"))),
        Expr::Ident(name) => Ok(format!("\"{}\"", to_snake_case(name))),
        Expr::IntLit(n) => Ok(n.to_string()),
        Expr::DecimalLit(d) => Ok(d.clone()),
        Expr::BoolLit(b) => Ok(if *b { "TRUE" } else { "FALSE" }.to_string()),
        Expr::NullLit => Ok("NULL".to_string()),
        Expr::Unary { op, operand } => {
            let inner = expr_to_sql_term(operand)?;
            let sql_op = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "NOT ",
            };
            Ok(format!("({sql_op}{inner})"))
        }
        Expr::Binary { left, op: BinaryOp::In, right } => {
            let Expr::ArrayLit(items) = right.as_ref() else {
                return Err("`in` needs a list such as `status in [\"Open\", \"Released\"]`".to_string());
            };
            if items.is_empty() {
                return Err("`in []` is never true; remove the condition or list values".to_string());
            }
            let values = items.iter().map(expr_to_sql_term).collect::<Result<Vec<_>, _>>()?;
            Ok(format!("({} IN ({}))", expr_to_sql_term(left)?, values.join(", ")))
        }
        Expr::Binary { left, op, right } => {
            let sql_op = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Eq => "=",
                BinaryOp::NotEq => "<>",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "AND",
                BinaryOp::Or => "OR",
                BinaryOp::In => return Err("`in` needs a list on the right".to_string()),
            };
            Ok(format!(
                "({} {} {})",
                expr_to_sql_term(left)?,
                sql_op,
                expr_to_sql_term(right)?
            ))
        }
        Expr::Call { callee, args } => {
            let Expr::Ident(name) = callee.as_ref() else {
                return Err("formula functions must be a bare name such as round(...)".to_string());
            };
            let allowed = matches!(
                name.to_ascii_lowercase().as_str(),
                "round"
                    | "abs"
                    | "coalesce"
                    | "greatest"
                    | "least"
                    | "length"
                    | "char_length"
                    | "lower"
                    | "upper"
                    | "trim"
                    | "btrim"
                    | "nullif"
            );
            if !allowed {
                return Err(format!("function '{name}' is not allowed in a stored formula"));
            }
            let mut parts = Vec::new();
            for arg in args {
                parts.push(expr_to_sql_term(arg)?);
            }
            Ok(format!("{}({})", name.to_ascii_lowercase(), parts.join(", ")))
        }
        Expr::ArrayLit(_) | Expr::MemberAccess { .. } | Expr::Range { .. } => {
            Err("this expression cannot be stored as a SQL formula".to_string())
        }
    }
}

struct CopyBinding {
    source_table: String,
    source_field: String,
    target_field: String,
}

pub(crate) fn copy_bindings(expr: &Expr) -> Result<Vec<CopyBinding>, String> {
    match expr {
        Expr::ArrayLit(items) => {
            let mut out = Vec::new();
            for item in items {
                out.extend(copy_bindings(item)?);
            }
            Ok(out)
        }
        Expr::MemberAccess { object, member } => {
            let Expr::Ident(table) = object.as_ref() else {
                return Err("copyFrom expects Customer.field or a list of those".to_string());
            };
            Ok(vec![CopyBinding {
                source_table: table.clone(),
                source_field: member.clone(),
                target_field: member.clone(),
            }])
        }
        _ => Err("copyFrom expects Customer.field or [Customer.name, Customer.currencyCode]".to_string()),
    }
}


mod diagnostics;
mod lower;
pub use lower::format_expr;
pub(crate) use lower::to_snake_case;

pub struct SemanticAnalyzer {
    package_name: String,
}


#[cfg(test)]
mod tests {
    use super::*;
    use bosc_syntax::{Lexer, Parser};

    #[test]
    fn test_lower_codeunit_with_if_and_calls() {
        let source = r#"
            codeunit OrderProcessor {
                Process(orderId: String, amount: Decimal) {
                    validateRequired(orderId);
                    if (amount > 1000) {
                        assert(amount < 1000000, "Limit exceeded");
                        logAudit("Large order approved");
                        status = "Approved";
                    } else {
                        status = "AutoApproved";
                    }
                    AuditLogger.RecordActivity();
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize_for_parser().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source);
        let program = parser.parse_program().expect("Parsing failed");

        let analyzer = SemanticAnalyzer::new("test-pkg");
        let model = analyzer.analyze_and_lower(&program).expect("Lowering failed");

        assert_eq!(model.codeunits.len(), 1);
        let cu = &model.codeunits[0];
        assert_eq!(cu.name, "OrderProcessor");
        assert_eq!(cu.methods.len(), 1);

        let m = &cu.methods[0];
        assert_eq!(m.name, "Process");
        assert_eq!(m.actions.len(), 3);

        // Action 1: ValidateRequired
        match &m.actions[0] {
            ActionIR::ValidateRequired { field, .. } => assert_eq!(field, "orderId"),
            _ => panic!("Expected ValidateRequired"),
        }

        // Action 2: IfElse
        match &m.actions[1] {
            ActionIR::IfElse { condition, then_branch, else_branch, .. } => {
                assert!(condition.contains("amount > 1000"));
                assert_eq!(then_branch.len(), 3);
                assert!(else_branch.is_some());
                assert_eq!(else_branch.as_ref().unwrap().len(), 1);
            }
            _ => panic!("Expected IfElse"),
        }

        // Action 3: CallProcedure
        match &m.actions[2] {
            ActionIR::CallProcedure { codeunit, method, .. } => {
                assert_eq!(codeunit, "AuditLogger");
                assert_eq!(method, "RecordActivity");
            }
            _ => panic!("Expected CallProcedure"),
        }
    }

    #[test]
    fn test_lower_table_with_hash_password_trigger() {
        let source = r#"
            table SecUser {
                username: String(50) { notNull = true; };
                passwordHash: String(255) { notNull = true; };

                onInsert() {
                    validateRequired(username);
                    hashPassword(password, passwordHash);
                    validateRequired(passwordHash);
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize_for_parser().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source);
        let program = parser.parse_program().expect("Parsing failed");

        let analyzer = SemanticAnalyzer::new("bos.core");
        let model = analyzer.analyze_and_lower(&program).expect("Lowering failed");

        assert_eq!(model.tables.len(), 1);
        let tbl = &model.tables[0];
        assert_eq!(tbl.triggers.len(), 1);
        let trg = &tbl.triggers[0];
        assert_eq!(trg.name, "onInsert");
        assert_eq!(trg.actions.len(), 3);

        match &trg.actions[1] {
            ActionIR::HashPassword { source_field, target_field, .. } => {
                assert_eq!(source_field, "password");
                assert_eq!(target_field, "passwordHash");
            }
            _ => panic!("Expected HashPassword action"),
        }
    }

    #[test]
    fn test_lower_table_with_typescript_raw_source() {
        let source = r#"
            table SecUser {
                username: String(50) { notNull = true; };
                passwordHash: String(255) { notNull = true; };

                onInsert(rec, ctx) {
                    if (rec.password) {
                        const salt = ctx.crypto.randomBytes(8).toHex();
                        rec.passwordHash = `$sha256$${salt}$${ctx.crypto.sha256(salt + rec.password)}`;
                        delete rec.password;
                    }
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        let analyzer = SemanticAnalyzer::new("bos.core");
        let model = analyzer.analyze_and_lower(&program).expect("Lowering failed");

        assert_eq!(model.tables.len(), 1);
        let tbl = &model.tables[0];
        assert_eq!(tbl.triggers.len(), 1);
        let trg = &tbl.triggers[0];
        assert_eq!(trg.name, "onInsert");
        assert!(trg.script.is_some());
        let script = trg.script.as_ref().unwrap();
        assert!(script.contains("ctx.crypto.randomBytes"));
        assert!(script.contains("delete rec.password"));
    }

    #[test]
    fn test_lower_permissionset_view_and_query() {
        let source = r#"
            permissionset SalesRole {
                caption = "Sales Representative";
                permissions = {
                    Customer = RIM;
                    SalesOrder = R where { status == "Open" };
                };
                execute = [SalesPostingCU];
            }

            view OpenSalesOrderView {
                caption = "Open Sales Orders";
                materialized = false;
                select {
                    id,
                    orderNo,
                    amount
                }
                from SalesOrder;
            }

            query SalesOrderStatsQuery {
                caption = "Sales Order Statistics";
                elements {
                    dataitem(so; SalesOrder) {
                        column(soCustomer; customerId) {}
                        column(totalSales; amount; sum) {}
                    }
                }
                groupBy(so.customerId);
                orderBy(totalSales desc);
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize_for_parser().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source);
        let program = parser.parse_program().expect("Parsing failed");

        let analyzer = SemanticAnalyzer::new("bos.sales");
        let model = analyzer.analyze_and_lower(&program).expect("Lowering failed");

        assert_eq!(model.permission_sets.len(), 1);
        let ps = &model.permission_sets[0];
        assert_eq!(ps.name, "SalesRole");
        assert_eq!(ps.permissions.len(), 2);
        assert!(ps.permissions[0].can_read);
        assert!(ps.permissions[0].can_insert);
        assert!(ps.permissions[0].can_modify);
        assert!(!ps.permissions[0].can_delete);
        assert_eq!(ps.execute, vec!["SalesPostingCU"]);

        assert_eq!(model.views.len(), 1);
        let v = &model.views[0];
        assert_eq!(v.name, "OpenSalesOrderView");
        assert_eq!(v.sql_view_name, "open_sales_order_view");
        assert_eq!(v.select_fields.len(), 3);

        assert_eq!(model.queries.len(), 1);
        let q = &model.queries[0];
        assert_eq!(q.name, "SalesOrderStatsQuery");
        assert!(q.sql_query.contains("SELECT"));
        assert!(q.sql_query.contains("SUM(\"so\".\"amount\") AS \"totalSales\""));
        assert!(q.sql_query.contains("GROUP BY \"so\".\"customer_id\""), "{}", q.sql_query);
        assert!(q.sql_query.contains("ORDER BY \"totalSales\" DESC"));
    }

    #[test]
    fn test_diagnostics_and_all_meta_object_lowering() {
        let source = r#"
            table InvoiceHeader {
                tableType: Document;
                id: UUID notNull;
                code: String(20);
                code: String(20);
                primaryKey(missing_col);
            }

            statemachine InvoiceWorkflow for InvoiceHeader.status {
                initial state Draft {}
                transition release from Draft to UndeclaredState {}
            }

            codeunit InvoiceService {
                procedure post(rec: any) {
                    const x = 1;
                }
                procedure post(rec: any) {
                    const y = 2;
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        let analyzer = SemanticAnalyzer::new("bos.sales");
        let model = analyzer.analyze_and_lower(&program).expect("Lowering failed");

        let codes: Vec<&str> = model.diagnostics.iter().map(|d| d.code.as_str()).collect();
        // Duplicate field `code` -> BOS2001
        assert!(codes.contains(&"BOS2001"), "Expected BOS2001 in {:?}", codes);
        // Primary key references non-existent field `missing_col` -> BOS2003
        assert!(codes.contains(&"BOS2003"), "Expected BOS2003 in {:?}", codes);
        // Document table missing `status` field -> BOS2005
        assert!(codes.contains(&"BOS2005"), "Expected BOS2005 in {:?}", codes);
        // StateMachine transition to `UndeclaredState` -> BOS2006
        assert!(codes.contains(&"BOS2006"), "Expected BOS2006 in {:?}", codes);
        // Duplicate procedure `post` -> BOS2007
        assert!(codes.contains(&"BOS2007"), "Expected BOS2007 in {:?}", codes);
    }

    #[test]
    fn test_all_gap_fixes_extensions_types_and_state_machine_policies() {
        let source = r#"
            enum OrderStatus {
                value(Draft);
                value(Released);
            }

            enumextension OrderStatusExt extends OrderStatus {
                value(Archived);
            }

            table Note {
                code: Code(30) check("LENGTH(code) > 0");
                content: Text;
                status: Enum(OrderStatus);
                primaryKey(code);
                key idx_status(status);
            }

            tablelogicextension NoteLogicExt for Note {
                afterInsert(rec: any) {
                    ctx.ui.confirm("Confirm Note?");
                }
            }

            statemachine NoteWorkflow for Note.status {
                initial state Draft {
                    allowModify: true;
                    allowDelete: true;
                }
                state Released {
                    allowModify: false;
                    allowDelete: false;
                }
                transition release {
                    from: Draft;
                    to: Released;
                    guard(rec) {
                        return rec.code !== "";
                    }
                    onTransition(rec) {
                        rec.status = "Released";
                    }
                }
            }

            statemachineextension NoteWorkflowExt extends NoteWorkflow {
                state Archived {
                    allowModify: false;
                    allowDelete: false;
                }
                transition archive from Released to Archived {}
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        let analyzer = SemanticAnalyzer::new("bos.core");
        let model = analyzer.analyze_and_lower(&program).expect("Lowering failed");

        assert!(model.diagnostics.is_empty(), "Expected 0 diagnostics, got: {:?}", model.diagnostics);
        assert_eq!(model.enum_extensions.len(), 1);
        assert_eq!(model.enums[0].members.len(), 3, "Enum extension should merge into base enum");
        assert_eq!(model.state_machine_extensions.len(), 1);
        assert_eq!(model.state_machines[0].states.len(), 3, "StateMachine extension should merge into base state machine");
        assert_eq!(model.state_machines[0].states[1].allow_modify, false);
        assert_eq!(model.state_machines[0].states[1].allow_delete, false);
        assert!(model.state_machines[0].transitions[0].guard_script.is_some());
        assert!(model.state_machines[0].transitions[0].on_transition_script.is_some());
        assert_eq!(model.tables[0].columns[0].is_nullable, false, "primaryKey(code) should mark code as NOT NULL");
        assert_eq!(model.tables[0].columns[0].is_unique, true, "primaryKey(code) should mark code as UNIQUE");
        assert_eq!(model.tables[0].indexes[0].name, "idx_status");
        assert_eq!(model.tables[0].indexes[0].columns, vec!["status".to_string()], "Named key idx_status(status) should index status column");
    }

    fn lower(source: &str) -> Result<ModelIR, AnalyzerError> {
        let tokens = Lexer::new(source).tokenize().expect("Lexing failed");
        let program = Parser::with_source(tokens, source.to_string()).parse_program().expect("Parsing failed");
        SemanticAnalyzer::new("bos.test").analyze_and_lower(&program)
    }

    #[test]
    fn relations_on_delete_and_renames_are_lowered() {
        let model = lower(
            r#"
            table SalesOrder {
                renamedFrom = "Order";
                no: String(20) { notNull = true; };
                customerNo: String(20) { relation = Customer.no; onDelete = setNull; };
                itemNo: String(20) { relation: Item.no; };
                shipTo: String(100) { renamedFrom = "address"; };
                primaryKey(no);
            }
            "#,
        )
        .expect("lowering succeeds");
        let table = &model.tables[0];
        assert_eq!(table.renamed_from.as_deref(), Some("order"));
        let customer = table.columns.iter().find(|c| c.sql_name == "customer_no").expect("customer_no");
        let fk = customer.foreign_key.as_ref().expect("relation");
        assert_eq!((fk.target_table.as_str(), fk.target_column.as_str(), fk.on_delete.as_str()), ("customer", "no", "SET NULL"));
        let item = table.columns.iter().find(|c| c.sql_name == "item_no").expect("item_no");
        assert_eq!(item.foreign_key.as_ref().map(|f| f.on_delete.as_str()), Some("RESTRICT"));
        let ship_to = table.columns.iter().find(|c| c.sql_name == "ship_to").expect("ship_to");
        assert_eq!(ship_to.renamed_from.as_deref(), Some("address"));
    }

    #[test]
    fn invalid_relation_options_are_rejected() {
        let unknown = lower("table T { a: String(10) { relation = Customer.no; onDelete = explode; }; }");
        assert!(matches!(unknown, Err(AnalyzerError::InvalidProperty { .. })), "{unknown:?}");

        let without_relation = lower("table T { a: String(10) { onDelete = cascade; }; }");
        assert!(matches!(without_relation, Err(AnalyzerError::InvalidProperty { .. })), "{without_relation:?}");

        let set_null_required = lower("table T { a: String(10) { notNull = true; relation = Customer.no; onDelete = setNull; }; }");
        assert!(matches!(set_null_required, Err(AnalyzerError::InvalidProperty { .. })), "{set_null_required:?}");
    }

    #[test]
    fn pushdown_is_strictly_opt_in_with_annotation() {
        let model = lower(
            r#"
            codeunit Poster {
                mark(rec) {
                    rec.status = "Posted";
                }
                @pushdown
                postOk(rec) {
                    rec.status = "Posted";
                }
                @pushdown
                load(rec) {
                    const item = Item.get(rec.itemNo);
                }
            }
            "#,
        )
        .expect("lowering succeeds");
        let unit = &model.codeunits[0];
        assert!(!unit.methods[0].is_pushdown, "unannotated method stays on QuickJS");
        assert!(unit.methods[1].is_pushdown, "@pushdown method with translatable body runs in PostgreSQL");
        assert!(!unit.methods[1].pushdown_body.is_empty());
        assert!(!unit.methods[2].is_pushdown, "a get stays on QuickJS");
        assert!(model.diagnostics.iter().any(|d| d.code == "BOS3301"));
    }

    #[test]
    fn sift_index_uses_the_equality_filter() {
        let model = lower(
            r#"
            table Customer {
                no: String(20);
                balance: Decimal flowField(sum(CustLedgerEntry.amount where (customerNo == rec.no)));
            }
            "#,
        )
        .expect("lowering succeeds");
        let table = &model.tables[0];
        let balance = table.flow_fields.iter().find(|f| f.name == "balance").expect("balance");
        assert_eq!(balance.index_columns, vec!["customer_no".to_string()]);
        assert!(balance.sql_subquery.contains("\"customer_no\""));
        // `where (true)` is refused: a FlowField must never silently widen to every row.
        let loose = lower(
            r#"
            table Customer {
                no: String(20);
                loose: Decimal flowField(sum(CustLedgerEntry.amount where (true)));
            }
            "#,
        );
        assert!(matches!(loose, Err(AnalyzerError::InvalidProperty { .. })), "{loose:?}");
    }

    #[test]
    fn formula_check_copy_series_and_when_lower_to_sql_and_scripts() {
        let model = lower(
            r#"
            table SalesLine {
                no: String(20) { series = "SO"; };
                customerNo: String(20) { copyFrom = [Customer.name, Customer.paymentTermsCode]; };
                quantity: Decimal { check = quantity >= 0; };
                unitPrice: Decimal;
                lineAmount: Decimal { formula = quantity * unitPrice; };

                onInsert(rec, ctx) {
                    rec.lineAmount = rec.unitPrice * rec.quantity;
                }

                onModify(rec, xRec) when status {
                    rec.changed = true;
                }
            }
            "#,
        )
        .expect("lowering succeeds");

        let table = &model.tables[0];
        let quantity = table.columns.iter().find(|c| c.name == "quantity").expect("quantity");
        assert_eq!(quantity.check_constraint.as_deref(), Some("(\"quantity\" >= 0)"));
        let line_amount = table.columns.iter().find(|c| c.name == "lineAmount").expect("lineAmount");
        assert_eq!(
            line_amount.formula.as_deref(),
            Some("(\"quantity\" * \"unit_price\")")
        );

        let script = |name: &str| {
            table
                .triggers
                .iter()
                .find(|t| t.name == name)
                .unwrap_or_else(|| panic!("missing trigger {name}"))
                .script
                .clone()
                .unwrap_or_default()
        };
        let series = script("onInsert");
        assert!(series.contains("ctx.noseries.next(\"SO\")"), "{series}");
        let copied = script("onValidatecustomerNo");
        assert!(copied.contains("Customer.get(rec.customerNo)"), "{copied}");
        assert!(copied.contains("rec.paymentTermsCode = __bosSrc.paymentTermsCode"), "{copied}");
        let insert = script("onInsert");
        assert!(
            insert.contains("ctx.decimal(rec.unitPrice).mul(rec.quantity).toString()"),
            "{insert}"
        );
        let modify = script("onModify");
        assert!(modify.contains("String(rec.status)"), "{modify}");
        assert!(modify.contains("rec.changed = true"), "{modify}");
    }

    #[test]
    fn interface_bound_enum_and_fieldgroup_diagnostics_and_decimal_cmp() {
        let model = lower(
            r#"
            interface ITaxCalculator {
                calculate(amount: Decimal): Decimal;
            }
            codeunit Incomplete implements ITaxCalculator {
                helper() {}
            }
            codeunit CompleteTax implements ITaxCalculator {
                calculate(amount: Decimal): Decimal {
                    return amount;
                }
            }
            enum TaxStrategy implements ITaxCalculator {
                Standard = CompleteTax;
                Broken = Incomplete;
                Missing = NonExistentCu;
            }
            table Item {
                no: String(20);
                name: String(100);
                unitPrice: Decimal;
                primaryKey(no);
                fieldgroup DropDown(no, name);
                fieldgroup Brick(no, unknownCol);
                onInsert(rec, ctx) {
                    if (rec.unitPrice > 100) {
                        rec.name = "Premium";
                    }
                }
            }
            "#,
        )
        .expect("lowering succeeds");

        assert!(model.diagnostics.iter().any(|d| d.code == "BOS2008"), "expected BOS2008 for unknown fieldgroup column");
        assert!(model.diagnostics.iter().any(|d| d.code == "BOS2014"), "expected BOS2014 for incomplete codeunit");
        assert!(model.diagnostics.iter().any(|d| d.code == "BOS2015"), "expected BOS2015 for enum binding incomplete codeunit");
        assert!(model.diagnostics.iter().any(|d| d.code == "BOS2016"), "expected BOS2016 for enum binding missing codeunit");
        assert_eq!(model.tables[0].field_groups.len(), 2);
        let insert_script = model.tables[0].triggers[0].script.as_deref().unwrap_or("");
        assert!(
            insert_script.contains("ctx.decimal(rec.unitPrice).gt(100)"),
            "expected decimal comparison rewrite, got: {insert_script}"
        );
    }

    #[test]
    fn compact_page_and_menu_syntax_lowering() {
        let model = lower(
            r#"
            page CustomerList {
                type = List;
                source = Customer;
                caption = "Customers";
                editable = false;
                cardPageId = "CustomerCard";
                views {
                    view Active {
                        caption = "Active Customers";
                        where = "blocked == false";
                        orderBy = "name asc";
                        default = true;
                    }
                }
                layout {
                    repeater(Rows) {
                        no;
                        name { importance = Promoted; }
                        balance { drillDown = "CustLedgerEntries"; }
                    }
                }
                actions {
                    action Post {
                        caption = "Post Order";
                        primary = true;
                        shortcut = "F9";
                        confirm = "Post this order?";
                        showWhen = status == "Released";
                        run = "SalesPost.run";
                    }
                }
            }
            menu SalesNavigation {
                label = "Sales";
                role = "SalesManager";
                group Orders {
                    label = "Order Processing";
                    item Customers {
                        label = "Customers";
                        page = "CustomerList";
                        icon = "users";
                        badge = "openCount";
                    }
                }
            }
            "#,
        )
        .expect("compact page and menu lowering succeeds");

        assert_eq!(model.pages.len(), 1);
        let page = &model.pages[0];
        assert_eq!(page.source_table.as_deref(), Some("Customer"));
        assert_eq!(page.editable, Some(false));
        assert_eq!(page.views.len(), 1);
        assert_eq!(page.views[0].name, "Active");
        assert!(page.views[0].is_default);
        assert_eq!(page.actions.len(), 1);
        assert!(page.actions[0].primary);
        assert_eq!(page.actions[0].shortcut.as_deref(), Some("F9"));
        assert_eq!(page.actions[0].run_codeunit.as_deref(), Some("SalesPost.run"));

        assert_eq!(model.menus.len(), 1);
        let menu = &model.menus[0];
        assert_eq!(menu.name, "SalesNavigation");
        assert_eq!(menu.role.as_deref(), Some("SalesManager"));
        assert_eq!(menu.items.len(), 1);
        assert_eq!(menu.items[0].items.len(), 1);
        assert_eq!(menu.items[0].items[0].page.as_deref(), Some("CustomerList"));
    }

    #[test]
    fn test_codeunit_this_diagnostic_and_self_lowering() {
        let mut diags = Vec::new();
        let bad_script = "const setup = this.GetAuthSetup();";
        crate::script_pipeline::scan_codeunit_this("AuthManager", bad_script, &mut diags);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "BOS1003");
        assert!(diags[0].message.contains("'this.GetAuthSetup' is not valid"));

        let self_script = "const setup = self.GetAuthSetup(); self.TerminateAllSessions(targetUser);";
        let lowered = crate::script_pipeline::rewrite_self_in_script(self_script, "AuthManager");
        assert_eq!(lowered, "const setup = ctx.call(\"AuthManager\", \"GetAuthSetup\"); ctx.call(\"AuthManager\", \"TerminateAllSessions\", targetUser);");
    }

    #[test]
    fn test_validate_pushdown_synthesis_and_check_constraints() {
        let model = lower(
            r#"
            table SalesLine {
                id: Id;
                quantity: Integer {
                    validate: quantity > 0;
                };
                unitPrice: Decimal {
                    validate(val) { val >= 0; }
                };
                primaryKey(id);
            }
            "#,
        )
        .expect("lowering succeeds");

        let table = &model.tables[0];
        let qty_col = table.columns.iter().find(|c| c.name == "quantity").expect("quantity column");
        assert_eq!(qty_col.check_constraint.as_deref(), Some("(\"quantity\" > 0)"));

        let price_col = table.columns.iter().find(|c| c.name == "unitPrice").expect("unitPrice column");
        assert_eq!(price_col.check_constraint.as_deref(), Some("(\"unit_price\" >= 0)"));
    }
    #[test]
    fn test_lower_setup_table_type() {
        let model = lower(
            r#"
            table GeneralLedgerSetup {
                tableType = Setup;
                primaryKeyCode: Code(10) { notNull = true; };
                allowPostingFrom: Date;
                allowPostingTo: Date;
                primaryKey(primaryKeyCode);
            }
            "#,
        )
        .expect("setup table lowers successfully");

        let table = &model.tables[0];
        assert_eq!(table.table_type, TableTypeIR::Setup);
        assert_eq!(table.name, "GeneralLedgerSetup");
    }

    #[test]
    fn test_flowfield_filter_dsl_preserved() {
        let model = lower(
            r#"
            table User {
                username: String(50) { notNull = true; };
                activeSessionCount: Integer {
                    computed = count(UserSession where { username == username && sessionState == "Active" && expiresAt > now() });
                };
                primaryKey(username);
            }
            "#,
        )
        .expect("table with flowfield lowers successfully");

        let table = &model.tables[0];
        assert_eq!(table.flow_fields.len(), 1);
        let ff = &table.flow_fields[0];
        assert_eq!(ff.name, "activeSessionCount");
        assert_eq!(ff.target_table, "UserSession");
        assert_eq!(
            ff.filter_dsl,
            "username == username && sessionState == \"Active\" && expiresAt > now()"
        );
        assert_eq!(ff.index_columns, vec!["username", "session_state"]);
    }

    #[test]
    fn test_data_classification_lowering_and_validation() {
        let model = lower(
            r#"
            table Patient {
                dataClassification = CustomerContent;
                id: Id { notNull = true; };
                email: String(100) {
                    dataClassification = EUII;
                };
                auditToken: String(64) {
                    dataClassification = SystemMetadata;
                };
                primaryKey(id);
            }
            "#,
        )
        .expect("valid dataClassification values lower cleanly");

        let table = &model.tables[0];
        assert_eq!(table.data_classification, Some(DataClassificationIR::CustomerContent));
        let email_col = table.columns.iter().find(|c| c.name == "email").expect("email");
        assert_eq!(email_col.data_classification, Some(DataClassificationIR::EUII));
        let token_col = table.columns.iter().find(|c| c.name == "auditToken").expect("auditToken");
        assert_eq!(token_col.data_classification, Some(DataClassificationIR::SystemMetadata));

        let err = lower(
            r#"
            table BadClassification {
                id: Id {
                    dataClassification = BogusClass;
                };
                primaryKey(id);
            }
            "#,
        )
        .expect_err("unknown classification must fail validation");
        assert!(matches!(err, AnalyzerError::InvalidProperty { property, .. } if property == "dataClassification"));
    }

    #[test]
    fn rewrite_self_ignores_strings_and_comments() {
        let src = r#"
            // self.skipComment() — UTF-8 ₹
            const s = "self.skipString() — €";
            const t = `self.skipTemplate()`;
            /* self.skipBlockComment() */
            return self.compute(1);
        "#;
        let out = crate::script_pipeline::rewrite_self_in_script(src, "OrderService");
        assert!(out.contains("// self.skipComment() — UTF-8 ₹"));
        assert!(out.contains("\"self.skipString() — €\""));
        assert!(out.contains("`self.skipTemplate()`"));
        assert!(out.contains("/* self.skipBlockComment() */"));
        assert!(out.contains("ctx.call(\"OrderService\", \"compute\", 1)"), "{out}");
    }

    #[test]
    fn host_member_scanner_skips_comments_and_strings() {
        let mut diags = Vec::new();
        let script = r#"
            // ctx.bogusComment()
            /* ctx.bogusBlock() */
            const msg = "ctx.bogusString()";
            ctx.log("ok");
        "#;
        crate::script_pipeline::scan_host_members(script, &mut diags);
        assert!(diags.is_empty(), "unexpected diagnostics: {diags:#?}");
    }

    #[test]
    fn test_imperative_validate_guard_lowers_to_check_constraint() {
        let model = lower(
            r#"
            table OrderLine {
                id: Id;
                quantity: Decimal(18, 2) {
                    validate(val) {
                        if (val <= 0) {
                            error("Quantity must be positive");
                        }
                    }
                };
                primaryKey(id);
            }

            page OrderLineCard for OrderLine {
                pageType = Card;
                layout {
                    area(Content) {
                        group(General) {
                            field(quantity);
                        }
                    }
                }
            }
            "#,
        )
        .expect("lower must succeed");

        let tbl = &model.tables[0];
        let qty = tbl.columns.iter().find(|c| c.sql_name == "quantity").expect("quantity column");
        assert_eq!(qty.check_constraint.as_deref(), Some("(\"quantity\" > 0)"));

        let catalog = ModelCatalog::new(vec![&model]).closed();
        let compiled = compile_page(&model.pages[0], &[], &catalog);
        let ctrl = &compiled.page.controls[0].children[0].children[0];
        assert_eq!(
            ctrl.field.as_ref().and_then(|f| f.check_constraint.as_deref()),
            Some("(\"quantity\" > 0)")
        );
    }

    #[test]
    fn lower_recovering_collects_property_and_script_diagnostics_without_aborting() {
        let src = r#"
            table BrokenTable {
                dataClassification = NotARealClass;
                id: Id;
                primaryKey(id);
            }
            codeunit DemoCu {
                badProc() {
                    return this.nope();
                }
            }
        "#;
        let tokens = Lexer::new(src).tokenize_for_parser().expect("lex");
        let prog = Parser::with_source(tokens, src.to_string()).parse_program().expect("parse");
        let analyzer = SemanticAnalyzer::new("test.recover");

        // Strict build/deploy lowering still returns the error:
        assert!(matches!(
            analyzer.analyze_and_lower(&prog),
            Err(AnalyzerError::InvalidProperty { .. })
        ));

        // Recovering lowering continues past the table error and reports BOTH BOS2021 and BOS1003:
        let model = analyzer.lower_recovering(&prog);
        assert_eq!(model.tables.len(), 1);
        assert_eq!(model.codeunits.len(), 1);
        assert!(
            model.diagnostics.iter().any(|d| d.code == diag_codes::INVALID_PROPERTY_VALUE),
            "expected BOS2021 in {:#?}",
            model.diagnostics
        );
        assert!(
            model.diagnostics.iter().any(|d| d.code == diag_codes::CODEUNIT_THIS_FORBIDDEN),
            "expected BOS1003 in {:#?}",
            model.diagnostics
        );
    }

    #[test]
    fn page_on_action_and_report_triggers_emit_script_diagnostics() {
        let src = r#"
            table Item { id: Id; primaryKey(id); }
            page ItemCard for Item {
                pageType = Card;
                actions {
                    area(Processing) {
                        action(Ping) {
                            onAction(rec, ctx) {
                                ctx.nonExistentNs.fail();
                            }
                        }
                    }
                }
            }
            report ItemListReport {
                sourceTable = Item;
                onPreReport() {
                    ctx.missingHelper.run();
                }
            }
        "#;
        let model = lower(src).expect("lowering succeeds");
        let host_errs: Vec<_> = model
            .diagnostics
            .iter()
            .filter(|d| d.code == diag_codes::INVALID_HOST_MEMBER)
            .collect();
        assert_eq!(host_errs.len(), 2, "expected page & report host member diagnostics: {host_errs:#?}");
    }

    #[test]
    fn permission_set_exclude_fields_accepts_snake_case_sql_name() {
        let src = r#"
            table Vendor {
                id: Id;
                contactEmail: String(120);
                primaryKey(id);
            }
            permissionset Buyer {
                permissions = {
                    Vendor = R {
                        exclude: [contactEmail];
                    };
                };
            }
        "#;
        let model = lower(src).expect("lowering succeeds");
        assert!(
            !model.diagnostics.iter().any(|d| d.code == "BOS4003"),
            "snake_case excludeFields must match camelCase column: {:#?}",
            model.diagnostics
        );
    }

    #[test]
    fn three_level_nested_query_and_view_sql_escape() {
        let src = r#"
            table Customer { id: Id; name: String(80); primaryKey(id); }
            table SalesHeader { id: Id; customerId: Id; status: String(20); primaryKey(id); }
            table SalesLine { id: Id; headerId: Id; lineTotal: Decimal(18, 2); primaryKey(id); }

            view SpecialCustomerView {
                select {
                    id,
                    name as customerName
                }
                from Customer;
                where(name == "O'Brien & Co");
            }

            query ThreeLevelSales {
                elements {
                    dataitem(c; Customer) {
                        column(custName; name) {}
                        dataitem(h; SalesHeader) {
                            innerJoin(h.customerId == c.id);
                            dataitem(l; SalesLine) {
                                innerJoin(l.headerId == h.id);
                                column(totalAmount; lineTotal; sum) {}
                            }
                        }
                    }
                }
                groupBy(c.name);
            }
        "#;
        let model = lower(src).expect("lowering succeeds");
        let view = &model.views[0];
        assert!(
            view.where_clause.as_deref().unwrap_or("").contains("''O''Brien")
                || view.where_clause.as_deref().unwrap_or("").contains("'O''Brien & Co'"),
            "view SQL must escape single quotes: {:?}",
            view.where_clause
        );
        let q = &model.queries[0];
        assert!(q.sql_query.contains("\"c\".\"name\" AS \"custName\""), "{}", q.sql_query);
        assert!(q.sql_query.contains("INNER JOIN \"sales_header\" AS \"h\""), "{}", q.sql_query);
        assert!(q.sql_query.contains("INNER JOIN \"sales_line\" AS \"l\""), "{}", q.sql_query);
        assert!(q.sql_query.contains("SUM(\"l\".\"line_total\") AS \"totalAmount\""), "{}", q.sql_query);
        assert!(q.sql_query.contains("GROUP BY \"c\".\"name\""), "{}", q.sql_query);
    }

    #[test]
    fn scoped_compound_unary_and_null_safe_decimal_lowering() {
        let src = r#"
            table SalesLine {
                id: Id;
                unitPrice: Decimal(18, 4);
                lineTotal: Decimal(18, 4);
                primaryKey(id);
            }
            codeunit PriceCalc {
                adjust(lineId: Id, delta: Decimal, expected: Decimal) {
                    const line = SalesLine.get(lineId);
                    line.lineTotal += delta;
                    const negated = -line.unitPrice;
                    if (line.lineTotal === expected) {
                        return negated;
                    }
                    if (line.lineTotal == null) {
                        return 0;
                    }
                }
            }
        "#;
        let model = lower(src).expect("lowering succeeds");
        let js = model.codeunits[0].methods[0].script.as_deref().unwrap_or("");
        assert!(
            js.contains("line.lineTotal = ctx.decimal(line.lineTotal).add(delta).toString()"),
            "compound += must use exact decimal: {js}"
        );
        assert!(
            js.contains("ctx.decimal(0).sub(line.unitPrice).toString()"),
            "unary negation must use ctx.decimal(0).sub: {js}"
        );
        assert!(
            js.contains("!= null && expected != null && ctx.decimal(line.lineTotal).eq(expected)"),
            "=== on Decimal must rewrite null-safely: {js}"
        );
        assert!(
            js.contains("line.lineTotal == null"),
            "== null check must stay plain JS null check: {js}"
        );
    }

    #[test]
    fn security_codes_and_interface_arity_check() {
        let src = r#"
            interface IPricer {
                quote(qty: Integer, tier: String): Decimal;
            }
            codeunit BadPricer implements IPricer {
                quote(qty: Integer): Decimal {
                    eval("1+1");
                    const sql = "DROP TABLE customer;";
                    return 0;
                }
            }
        "#;
        let model = lower(src).expect("lowering succeeds");
        assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::EVAL_FORBIDDEN));
        assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::RAW_DDL_FORBIDDEN));
        assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::ENUM_CODEUNIT_MISSING_METHOD));
    }

    #[test]
    fn cross_object_semantic_checks_and_check_sql_and_wasm_cache_and_linemap() {
        let src = r#"
            @bogusDirective
            table Invoice {
                id: Id;
                vendorId: Id { relation = MissingVendor.id; };
                amount: Decimal(18, 2) {
                    validate(value) {
                        if (value <= 0m) {
                            throw new Error("Positive only");
                        }
                    }
                };
                primaryKey(id);
            }
            codeunit FastMath {
                @wasm
                addNums(a: f64, b: f64): f64 {
                    return a + b;
                }
            }
            job NightlySync {
                cron = "not a cron";
                codeunit = FastMath;
                procedure = missingProc;
            }
            query BadQuery {
                elements {
                    dataitem(inv; Invoice) {
                        column(ghost; nonExistentCol) {}
                    }
                }
            }
        "#;
        let model = lower(src).expect("lowering succeeds");
        assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::INVALID_ANNOTATION), "{:#?}", model.diagnostics);
        assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::RELATION_TARGET_UNKNOWN), "{:#?}", model.diagnostics);
        assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::INVALID_JOB_CRON), "{:#?}", model.diagnostics);
        assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::JOB_TARGET_UNKNOWN), "{:#?}", model.diagnostics);
        assert!(model.diagnostics.iter().any(|d| d.code == diag_codes::QUERY_VIEW_TARGET_UNKNOWN), "{:#?}", model.diagnostics);

        let amt_col = model.tables[0].find_column("amount").expect("amount col");
        assert_eq!(amt_col.check_constraint.as_deref(), Some("(\"amount\" > 0)"));

        let fast_fn = &model.codeunits[0].methods[0];
        assert!(fast_fn.wasm_bytes.as_ref().is_some_and(|b| !b.is_empty()), "single-pass @wasm must cache WAT bytes");
        assert!(fast_fn.body_line > 1);

        let artifact = bytecode_compiler::BytecodeCompiler::compile_codeunit(&model.codeunits[0])
            .expect("compile codeunit");
        assert!(!artifact.line_map.is_empty(), "bytecode artifact must populate line_map");
        let first_gen_line = artifact.line_map[0].gen_line_start;
        let mapped = artifact.map_generated_line(first_gen_line);
        assert!(mapped.is_some(), "map_generated_line must resolve generated line");
        assert!(mapped.unwrap().1 >= fast_fn.body_line);
    }
}



