pub mod ast;
pub mod lexer;
pub mod parser;
pub mod token;

pub use ast::*;
pub use lexer::{Lexer, LexerError};
pub use parser::{
    parse_page_action_snippet, parse_page_control_snippet, parse_program_strict, parse_property_snippet,
    parse_single_expression, Parser, ParserError, StrictParseError,
};
pub use token::{Span, Token, TokenKind};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lex_and_parse_table() {
        let source = r#"
            table Customer {
                caption = "Customer Master";
                tableType = Normal;
                dataPerCompany = true;

                id: UUID;
                code: String(20) {
                    notNull = true;
                    unique = true;
                };
                name: String(100);
                balance: Decimal(18, 2) {
                    computed = sum(CustomerLedgerEntry.amount where { customerId == id });
                };

                primaryKey(id);
                key(code);

                onInsert() {
                    if (this.code == null) {
                        this.code = "CUST-001";
                    }
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source);
        let program = parser.parse_program().expect("Parsing failed");

        assert_eq!(program.items.len(), 1);
        match &program.items[0] {
            Item::Table(t) => {
                assert_eq!(t.name, "Customer");
                assert_eq!(t.fields.len(), 4);
                assert_eq!(t.primary_key, vec!["id"]);
                assert_eq!(t.triggers.len(), 1);
            }
            _ => panic!("Expected table"),
        }
    }

    #[test]
    fn test_parse_table_with_typescript_trigger() {
        let source = r#"
            table SecUser {
                username: String(50) { notNull = true; };
                passwordHash: String(255);

                onInsert(rec, ctx) {
                    if (!rec.username) throw new Error("Username required");
                    const salt = ctx.crypto.randomBytes(8).toHex();
                    rec.passwordHash = `$sha256$${salt}$${ctx.crypto.sha256(salt + rec.password)}`;
                    delete rec.password;
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        assert_eq!(program.items.len(), 1);
        if let Item::Table(t) = &program.items[0] {
            assert_eq!(t.name, "SecUser");
            assert_eq!(t.triggers.len(), 1);
            let trg = &t.triggers[0];
            assert_eq!(trg.name, "onInsert");
            assert_eq!(trg.params, vec!["rec", "ctx"]);
            assert!(trg.body.raw_source.is_some());
            let script = trg.body.raw_source.as_ref().unwrap();
            assert!(script.contains("throw new Error"));
            assert!(script.contains("ctx.crypto.sha256"));
            assert!(script.contains("delete rec.password"));
        } else {
            panic!("Expected Table");
        }
    }

    #[test]
    fn test_event_keeps_template_and_regex_braces() {
        let source = r#"
            tablelogic NoteLogic for Note {
                onInsert(rec, ctx) {
                    let dt: Date = new Date();
                    const pattern = /}/;
                    const half = rec.qty / 2;
                    ctx.ui.message(`date ${dt}`, "info");
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        let Item::TableLogic(logic) = &program.items[0] else {
            panic!("Expected TableLogic");
        };
        let script = logic.triggers[0].body.raw_source.as_deref().expect("event body");
        assert!(script.contains("/}/"), "{script}");
        assert!(script.contains("`date ${dt}`"), "{script}");
        assert!(script.contains("rec.qty / 2"), "{script}");
        assert!(script.contains("ctx.ui.message"), "{script}");
    }

    #[test]
    fn test_parse_permissionset_view_and_query() {
        let source = r#"
            permissionset SalesAdmin {
                caption = "Sales Administrator";
                permissions = {
                    Customer = RIMD;
                    SalesOrder = RIM where { amount <= 50000 };
                };
                execute = [OrderPostCodeunit, InvoiceService];
            }

            view CustomerSummaryView {
                caption = "Customer Summary View";
                materialized = false;
                select {
                    id,
                    name,
                    code
                }
                from Customer;
            }

            query TopCustomersQuery {
                caption = "Top Customers By Volume";
                elements {
                    dataitem(cust; Customer) {
                        column(custId; id) {}
                        column(custName; name) {}
                        dataitem(orders; SalesOrder) {
                            left join (orders.customerId == cust.id);
                            column(totalAmount; amount; sum) {}
                        }
                    }
                }
                groupBy(cust.id, cust.name);
                orderBy(totalAmount desc);
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source);
        let program = parser.parse_program().expect("Parsing failed");

        assert_eq!(program.items.len(), 3);

        match &program.items[0] {
            Item::PermissionSet(ps) => {
                assert_eq!(ps.name, "SalesAdmin");
                assert_eq!(ps.permissions.len(), 2);
                assert_eq!(ps.permissions[0].table_name, "Customer");
                assert_eq!(ps.permissions[0].actions.len(), 4); // R, I, M, D
                assert_eq!(ps.permissions[1].table_name, "SalesOrder");
                assert_eq!(ps.permissions[1].actions.len(), 3); // R, I, M
                assert!(ps.permissions[1].row_filter.is_some());
                assert_eq!(ps.execute, vec!["OrderPostCodeunit", "InvoiceService"]);
            }
            _ => panic!("Expected PermissionSet"),
        }

        match &program.items[1] {
            Item::View(v) => {
                assert_eq!(v.name, "CustomerSummaryView");
                assert_eq!(v.source_table, "Customer");
                assert_eq!(v.select_fields.len(), 3);
            }
            _ => panic!("Expected View"),
        }

        match &program.items[2] {
            Item::Query(q) => {
                assert_eq!(q.name, "TopCustomersQuery");
                assert_eq!(q.elements.len(), 1);
                let root_elem = &q.elements[0];
                assert_eq!(root_elem.name, "cust");
                assert_eq!(root_elem.table_name, "Customer");
                assert_eq!(root_elem.columns.len(), 2);
                assert_eq!(root_elem.data_items.len(), 1);
                assert_eq!(q.group_by.len(), 2);
                assert_eq!(q.order_by.len(), 1);
                assert_eq!(q.order_by[0].column, "totalAmount");
                assert_eq!(q.order_by[0].ascending, false);
            }
            _ => panic!("Expected Query"),
        }
    }

    #[test]
    fn test_parse_table_logic_and_extension() {
        let source = r#"
            tablelogic UserLogic for User {
                validate email(val) {
                    if (!val.includes("@")) {
                        throw new Error("Invalid email");
                    }
                }

                beforeInsert(rec, ctx) {
                    rec.createdAt = new Date().toISOString();
                }

                isSuperAdmin(rec) {
                    return rec.role === "Admin";
                }
            }

            tablelogicextension UserAuditLogic for User {
                afterModify(rec, oldRec, ctx) {
                    ctx.logAudit("User modified", rec.id);
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        assert_eq!(program.items.len(), 2);

        match &program.items[0] {
            Item::TableLogic(tl) => {
                assert_eq!(tl.name, "UserLogic");
                assert_eq!(tl.target_table, "User");
                assert_eq!(tl.field_validations.len(), 1);
                assert_eq!(tl.field_validations[0].field_name, "email");
                assert_eq!(tl.field_validations[0].param_name, "val");
                assert_eq!(tl.triggers.len(), 1);
                assert_eq!(tl.triggers[0].name, "beforeInsert");
                assert_eq!(tl.methods.len(), 1);
                assert_eq!(tl.methods[0].name, "isSuperAdmin");
            }
            _ => panic!("Expected TableLogic"),
        }

        match &program.items[1] {
            Item::TableLogicExtension(tle) => {
                assert_eq!(tle.name, "UserAuditLogic");
                assert_eq!(tle.target_table, "User");
                assert_eq!(tle.triggers.len(), 1);
                assert_eq!(tle.triggers[0].name, "afterModify");
            }
            _ => panic!("Expected TableLogicExtension"),
        }
    }

    #[test]
    fn test_parse_page_report_custommetadata_and_async_codeunit() {
        let source = r#"
            page CustomerCard for Customer {
                pageType: Card;
                caption: "Customer Card";
                layout {
                    area(Content) {
                        group(General) {
                            field(code) { caption = "No."; };
                            field(name) { caption = "Customer Name"; };
                        }
                    }
                }
                actions {
                    action(Approve) {
                        caption: "Approve Customer";
                    }
                }
            }

            pageextension CustomerCardExt extends CustomerCard {
                layout {
                    field(loyalty_tier) { caption: "Loyalty Tier"; }
                }
            }

            report CustomerTrialBalance {
                caption: "Customer Trial Balance";
                dataset: Customer;
                columns {
                    column(id, id);
                    column(name, name);
                }
            }

            custommetadata TaxEngineSetting {
                provider_code: String(30) notNull;
                endpoint_url: String(250);
            }

            statemachine DocumentWorkflow for SalesHeader {
                initial: Draft;
                states: [Draft, PendingApproval, Released];
                transition submit from Draft to PendingApproval;
                transition release from PendingApproval to Released;
            }

            codeunit SalesOrderOrchestrator {
                @subscribeEvent(SalesPost, "onAfterPost")
                async function execute(id: UUID, mode: string | null): Promise<boolean> {
                    const rec = await models.SalesHeader.get(id);
                    return rec !== null;
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        assert_eq!(program.items.len(), 6);
        assert!(matches!(&program.items[0], Item::Page(p) if p.name == "CustomerCard" && p.source_table.as_deref() == Some("Customer")));
        assert!(matches!(&program.items[1], Item::PageExtension(pe) if pe.name == "CustomerCardExt" && pe.target_page == "CustomerCard"));
        assert!(matches!(&program.items[2], Item::Report(r) if r.name == "CustomerTrialBalance" && r.source_table.as_deref() == Some("Customer")));
        assert!(matches!(&program.items[3], Item::CustomMetadata(cm) if cm.name == "TaxEngineSetting" && cm.fields.len() == 2));
        assert!(matches!(&program.items[4], Item::StateMachine(sm) if sm.name == "DocumentWorkflow" && sm.states.len() == 3 && sm.transitions.len() == 2));
        assert!(matches!(&program.items[5], Item::Codeunit(cu) if cu.name == "SalesOrderOrchestrator" && cu.methods.len() == 1));
    }

    #[test]
    fn test_parse_arbitrary_layout_page_and_extension_directives() {
        let source = r#"
            page SalesOrderWorkspace for SalesHeader {
                caption: "Sales Order Workspace";
                pageType = Workspace;

                layout {
                    flex(direction = "row", gap = 4) {
                        card("KPI Summary") {
                            field(totalAmount) { readonly; }
                            field(status);
                        }
                    }

                    split(ratio = "70:30") {
                        tabs {
                            tab("General") {
                                grid(cols = 3, gap = 2) {
                                    field(orderNo);
                                    field(customerId);
                                    field(orderDate);
                                }
                            }
                            tab("Lines") {
                                repeater SalesLines {
                                    field(itemNo);
                                    field(quantity);
                                    field(unitPrice);
                                }
                            }
                        }
                        accordion {
                            panel("FactBox") {
                                field(customerBalance);
                            }
                        }
                    }
                }
            }

            pageextension SuperLogisticsExt extends SalesOrderWorkspace {
                layout {
                    addAfter(orderDate) {
                        field(trackingNumber);
                        field(vesselName);
                    }
                    modify(customerId) {
                        label = "Client Account";
                        required;
                    }
                    wrap(customerBalance) {
                        flex(gap = 2) {
                            field(creditLimit);
                        }
                    }
                }
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        assert_eq!(program.items.len(), 2);
        match &program.items[0] {
            Item::Page(p) => {
                assert_eq!(p.name, "SalesOrderWorkspace");
                assert_eq!(p.controls.len(), 2); // flex and split
                assert_eq!(p.controls[0].kind, "flex");
                assert_eq!(p.controls[1].kind, "split");
            }
            _ => panic!("Expected Page"),
        }
        match &program.items[1] {
            Item::PageExtension(pe) => {
                assert_eq!(pe.name, "SuperLogisticsExt");
                assert_eq!(pe.target_page, "SalesOrderWorkspace");
                assert_eq!(pe.controls.len(), 3);
                assert_eq!(pe.controls[0].kind, "addAfter");
                assert_eq!(pe.controls[0].name, "orderDate");
                assert_eq!(pe.controls[1].kind, "modify");
                assert_eq!(pe.controls[1].name, "customerId");
                assert_eq!(pe.controls[2].kind, "wrap");
                assert_eq!(pe.controls[2].name, "customerBalance");
            }
            _ => panic!("Expected PageExtension"),
        }
    }

    fn parse(source: &str) -> Program {
        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        parser.parse_program().expect("Parsing failed")
    }

    #[test]
    fn test_parse_page_v2_style_responsive_variables_and_action_areas() {
        let program = parse(
            r##"
            page SignIn for AuthConfiguration {
                pageType = StandardDialog;
                style { background = surface; radius = lg; }
                variables {
                    password: String(128) { caption = "Password"; };
                    rememberMe: Boolean = false;
                }
                layout {
                    area(Content) {
                        group(Credentials) {
                            field(password) {
                                extendedDatatype = Masked;
                                style { borderColor = "#1e40af"; borderWidth = 1; emphasis = Attention; icon = "lock"; }
                                responsive { md = 6; hideBelow = sm; }
                            }
                            spacer;
                        }
                    }
                }
                actions {
                    area(Processing) {
                        group(Session) {
                            caption = "Session";
                            action(SignIn) {
                                caption = "Sign In";
                                style { icon = "log-in"; }
                                onAction(rec, ctx) { ctx.ui.toast("ok"); }
                            }
                            separator;
                        }
                    }
                    area(Promoted) {
                        actionref(SignIn_Promoted; SignIn) {}
                    }
                }
            }
            "##,
        );
        let Item::Page(p) = &program.items[0] else { panic!("expected page") };
        assert_eq!(p.style.len(), 2);
        assert_eq!(p.variables.len(), 2);
        assert_eq!(p.variables[0].name, "password");
        assert_eq!(p.variables[0].field_type, FieldType::String(Some(128)));
        assert_eq!(p.variables[1].properties[0].name, "default");

        let field = &p.controls[0].children[0].children[0];
        assert_eq!(field.kind, "field");
        assert_eq!(field.style.len(), 4);
        assert_eq!(field.responsive.len(), 2);
        assert_eq!(p.controls[0].children[0].children[1].kind, "spacer");

        assert_eq!(p.actions.len(), 2);
        let processing = &p.actions[0];
        assert_eq!((processing.kind.as_str(), processing.name.as_str()), ("area", "Processing"));
        let group = &processing.children[0];
        assert_eq!(group.kind, "group");
        assert_eq!(group.children.len(), 2);
        assert_eq!(group.children[0].name, "SignIn");
        assert!(group.children[0].on_action.is_some());
        assert_eq!(group.children[0].style.len(), 1);
        assert_eq!(group.children[1].kind, "separator");
        let promoted = &p.actions[1].children[0];
        assert_eq!(promoted.kind, "actionref");
        assert_eq!(promoted.target.as_deref(), Some("SignIn"));
    }

    #[test]
    fn test_parse_page_extension_move_and_action_directives() {
        let program = parse(
            r##"
            pageextension CustomerCardCustomization extends CustomerCard {
                caption = "Client";
                layout {
                    moveAfter(name; creditLimit);
                    moveFirst(General) { balance; }
                    modify(name) { style { background = "#FFF7ED"; } }
                }
                actions {
                    addAfter(Post) { action(PostAndPrint) { caption = "Post and Print"; } }
                    modify(Post) { caption = "Post Invoice"; }
                    hide(Delete);
                }
            }
            "##,
        );
        let Item::PageExtension(pe) = &program.items[0] else { panic!("expected page extension") };
        assert_eq!(pe.properties[0].name, "caption");
        assert_eq!(pe.controls[0].kind, "moveAfter");
        assert_eq!(pe.controls[0].name, "name");
        assert_eq!(pe.controls[0].source_expr.as_deref(), Some("creditLimit"));
        assert_eq!(pe.controls[1].kind, "moveFirst");
        assert_eq!(pe.controls[1].children[0].name, "balance");
        assert_eq!(pe.controls[2].style.len(), 1);
        assert_eq!(pe.actions.len(), 3);
        assert_eq!((pe.actions[0].kind.as_str(), pe.actions[0].name.as_str()), ("addAfter", "Post"));
        assert_eq!(pe.actions[0].children[0].name, "PostAndPrint");
        assert_eq!(pe.actions[1].kind, "modify");
        assert_eq!((pe.actions[2].kind.as_str(), pe.actions[2].name.as_str()), ("hide", "Delete"));
    }

    #[test]
    fn test_semantic_types_and_punctuation_modifiers() {
        let program = parse(
            r##"
            table VendorMaster {
                code: Code!* "Vendor Code";
                name: Name! "Vendor Name";
                email: Email "Contact Email";
                totalSpend: Money = sum(PurchaseOrder.total where (vendor == code));
                isBlocked: Boolean = false "Blocked";
                rating: Rating(100) = 50;
                minPassLength: Integer(6..128) = 8;
                id: Id;
                postingDate: PostingDate!;
                createdAt: CreatedAt;
                updatedAt: UpdatedAt;
                notes: Description(500);

                primaryKey(code);
            }
            "##,
        );
        let Item::Table(t) = &program.items[0] else { panic!("expected table") };
        assert_eq!(t.fields.len(), 12);
        
        // code: Code!* "Vendor Code";
        let f0 = &t.fields[0];
        assert_eq!(f0.name, "code");
        assert_eq!(f0.field_type, FieldType::Code(None));
        assert!(f0.properties.iter().any(|p| p.name == "notNull" && p.value == Expr::BoolLit(true)));
        assert!(f0.properties.iter().any(|p| p.name == "unique" && p.value == Expr::BoolLit(true)));
        assert!(f0.properties.iter().any(|p| p.name == "caption" && p.value == Expr::StringLit("Vendor Code".into())));

        // isBlocked: Boolean = false "Blocked";
        let f4 = &t.fields[4];
        assert_eq!(f4.name, "isBlocked");
        assert_eq!(f4.field_type, FieldType::Boolean);
        assert!(f4.properties.iter().any(|p| p.name == "default" && p.value == Expr::BoolLit(false)));
        assert!(f4.properties.iter().any(|p| p.name == "caption" && p.value == Expr::StringLit("Blocked".into())));

        // totalSpend: Money = sum(...)
        let f3 = &t.fields[3];
        assert_eq!(f3.name, "totalSpend");
        assert_eq!(f3.field_type, FieldType::Money(None));
        assert!(f3.computed.is_some());

        // minPassLength: Integer(6..128) = 8
        let f6 = &t.fields[6];
        assert_eq!(f6.name, "minPassLength");
        assert_eq!(f6.field_type, FieldType::IntegerRange(6, 128));

        // id: Id
        let f7 = &t.fields[7];
        assert_eq!(f7.name, "id");
        assert_eq!(f7.field_type, FieldType::Id);
    }

    #[test]
    fn test_syntax_symmetry_and_flexible_grammar() {
        let program = parse(
            r##"
            tablelogic VendorLogic for Vendor {
                validate(name) {
                    if (!val) throw new Error("Name required");
                }
                validate(email, customVal) {
                    if (!customVal.includes("@")) throw new Error("Invalid email");
                }
            }

            statemachineextension OrderWorkflowExt extends OrderWorkflow {
                states: [Shipped, Returned];
                state Delivered;
                transition ship from Ordered to Shipped;
            }

            permissionset FlexibleSecurity {
                permissions = {
                    Vendor = RIMD,
                    Order = RIMD;
                };
            }

            view OpenOrdersView {
                select { id, orderNo }
                from Order
                where { isClosed == false };
            }
            "##,
        );

        assert_eq!(program.items.len(), 4);
        let Item::TableLogic(tl) = &program.items[0] else { panic!("expected tablelogic") };
        assert_eq!(tl.field_validations.len(), 2);
        assert_eq!(tl.field_validations[0].field_name, "name");
        assert_eq!(tl.field_validations[1].field_name, "email");
        assert_eq!(tl.field_validations[1].param_name, "customVal");

        let Item::StateMachineExtension(sme) = &program.items[1] else { panic!("expected statemachineextension") };
        assert_eq!(sme.states.len(), 3);
        assert_eq!(sme.states[0].name, "Shipped");
        assert_eq!(sme.states[1].name, "Returned");
        assert_eq!(sme.states[2].name, "Delivered");

        let Item::PermissionSet(ps) = &program.items[2] else { panic!("expected permissionset") };
        assert_eq!(ps.permissions.len(), 2);

        let Item::View(v) = &program.items[3] else { panic!("expected view") };
        assert!(v.where_filter.is_some());
    }

    #[test]
    fn test_parse_report_v2_and_report_extension() {
        let program = parse(
            r##"
            report CustomerAgingReport for Customer {
                caption: "Customer Aged Accounts Receivable";
                usageCategory: ReportsAndAnalysis;
                defaultLayout: "StandardRDLC";
                processingOnly: false;

                parameters {
                    asOfDate: Date [caption: "Aged As Of Date", default: today(), required: true];
                    printDetails: Boolean [caption: "Print Line Details", default: false];
                }

                dataset {
                    datasource CompanyInfo from table CompanyInformation {
                        column(comp_name; name) {}
                        column(comp_logo; logo) {}
                    }

                    dataitem Customer from table Customer {
                        sorting: customer_no asc;
                        requestFilterFields: customer_no, customer_posting_group;
                        column(cust_no; customer_no) { includeCaption: true; }
                        column(cust_name; name) { includeCaption: true; }

                        dataitem Lines from table CustLedgerEntry {
                            link: customer_no = field(Customer.customer_no);
                            column(doc_no; document_no) {}
                            column(remaining_amt; remaining_amount) { aggregate: Sum; }
                        }
                    }
                }

                requestpage {
                    saveValues: true;
                    layout {
                        area(Content) {
                            group(Options) {
                                field(asOfDate; "As Of Date") {}
                                field(printDetails; "Print Line Details") {}
                            }
                        }
                    }
                }

                rendering {
                    layout(StandardRDLC) {
                        type: BosLayout;
                        caption: "Standard Detailed & Summary Layout";
                        bands {
                            pageHeader(height: "25mm") {}
                            transHeader(height: "7mm") {}
                            detail(dataItem: "Customer", height: "10mm") {}
                            transFooter(height: "7mm") {}
                            groupFooter(height: "15mm", printAtBottom: true) {}
                            pageFooter(height: "12mm") {}
                        }
                    }
                    layout(ExecutiveExcel) {
                        type: ExcelTemplate;
                        templatePath: "layouts/Aging.xlsx";
                    }
                }

                onPreReport(ctx) {
                    if (!ctx.report.params.asOfDate) {
                        throw new Error("Date required");
                    }
                }
            }

            reportextension CustomerAgingExt extends CustomerAgingReport {
                parameters {
                    minOverdue: Decimal [caption: "Minimum Overdue Amount", default: 0];
                }

                dataset {
                    datasource CustomAgingQuery from query CustomerOverdueQuery {
                        column(overdue_tier; tier) {}
                    }
                }

                rendering {
                    layout(WordExecutive) {
                        type: WordTemplate;
                        templatePath: "layouts/AgingWord.docx";
                    }
                }
            }
            "##,
        );

        assert_eq!(program.items.len(), 2);
        let Item::Report(r) = &program.items[0] else { panic!("expected report") };
        assert_eq!(r.name, "CustomerAgingReport");
        assert_eq!(r.parameters.len(), 2);
        assert_eq!(r.parameters[0].name, "asOfDate");
        assert_eq!(r.parameters[1].name, "printDetails");
        assert_eq!(r.data_sources.len(), 1);
        assert_eq!(r.data_sources[0].name, "CompanyInfo");
        assert_eq!(r.data_sources[0].columns.len(), 2);
        assert_eq!(r.data_items.len(), 1);
        assert_eq!(r.data_items[0].name, "Customer");
        assert_eq!(r.data_items[0].columns.len(), 2);
        assert_eq!(r.data_items[0].data_items.len(), 1);
        assert_eq!(r.data_items[0].data_items[0].name, "Lines");
        assert!(r.request_page.is_some());
        assert_eq!(r.layouts.len(), 2);
        assert_eq!(r.layouts[0].name, "StandardRDLC");
        assert_eq!(r.layouts[0].layout_type, "BosLayout");
        assert_eq!(r.layouts[0].bands.len(), 6);
        assert_eq!(r.layouts[1].name, "ExecutiveExcel");
        assert_eq!(r.layouts[1].layout_type, "ExcelTemplate");
        assert_eq!(r.triggers.len(), 1);

        let Item::ReportExtension(re) = &program.items[1] else { panic!("expected report extension") };
        assert_eq!(re.name, "CustomerAgingExt");
        assert_eq!(re.target_report, "CustomerAgingReport");
        assert_eq!(re.parameters.len(), 1);
        assert_eq!(re.parameters[0].name, "minOverdue");
        assert_eq!(re.data_sources.len(), 1);
        assert_eq!(re.data_sources[0].name, "CustomAgingQuery");
        assert_eq!(re.layouts.len(), 1);
        assert_eq!(re.layouts[0].name, "WordExecutive");
    }

    #[test]
    fn test_parse_declarative_job_and_wasm_plugin() {
        let source = r#"
            job InvoicePostingBatch {
                description = "Nightly batch invoice posting";
                cron = "0 2 * * *";
                codeunit = "SalesPostBatch";
                procedure = "PostAllReleasedInvoices";
                timeout = 600;
                enabled = true;
            }

            wasmplugin CurrencyRates {
                description = "High speed forex rates module in WASM";
                path = "plugins/rates.wasm";
                memoryLimit = 32;
                allowedHosts = "api.rates.internal";
                exports = "convert,getRate";
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        assert_eq!(program.items.len(), 2);
        if let Item::Job(job) = &program.items[0] {
            assert_eq!(job.name, "InvoicePostingBatch");
            assert_eq!(job.cron, "0 2 * * *");
            assert_eq!(job.codeunit, "SalesPostBatch");
            assert_eq!(job.procedure, "PostAllReleasedInvoices");
            assert_eq!(job.timeout_seconds, Some(600));
            assert!(job.enabled);
        } else {
            panic!("Expected Job item");
        }

        if let Item::WasmPlugin(plugin) = &program.items[1] {
            assert_eq!(plugin.name, "CurrencyRates");
            assert_eq!(plugin.path, "plugins/rates.wasm");
            assert_eq!(plugin.memory_limit_mb, Some(32));
            assert_eq!(plugin.allowed_hosts, vec!["api.rates.internal"]);
            assert_eq!(plugin.exports, vec!["convert", "getRate"]);
        } else {
            panic!("Expected WasmPlugin item");
        }
    }

    #[test]
    fn test_parse_conditional_table_relation() {
        let source = r#"
            table SalesLine {
                documentNo: String(20);
                lineType: String(20);
                no: Code(20) {
                    relation = [
                        when (lineType == "G/L Account") => GLAccount.no where (directPosting == true),
                        when (lineType == "Item") => Item.no where (blocked == false),
                        default => StandardText.code
                    ];
                };
            }
        "#;

        let mut lexer = Lexer::new(source);
        let tokens = lexer.tokenize().expect("Lexing failed");
        let mut parser = Parser::with_source(tokens, source.to_string());
        let program = parser.parse_program().expect("Parsing failed");

        let Item::Table(table) = &program.items[0] else {
            panic!("Expected Table item");
        };
        let field = table.fields.iter().find(|f| f.name == "no").expect("field 'no'");
        let Some(TableRelationAST::Conditional(branches)) = &field.relation else {
            panic!("Expected Conditional relation on field 'no', found: {:?}", field.relation);
        };
        assert_eq!(branches.len(), 3);

        assert_eq!(branches[0].condition.as_deref(), Some("lineType == \"G/L Account\""));
        assert_eq!(branches[0].target_table, "GLAccount");
        assert_eq!(branches[0].target_column, "no");
        assert_eq!(branches[0].table_filter.as_deref(), Some("directPosting == true"));

        assert_eq!(branches[1].condition.as_deref(), Some("lineType == \"Item\""));
        assert_eq!(branches[1].target_table, "Item");
        assert_eq!(branches[1].target_column, "no");
        assert_eq!(branches[1].table_filter.as_deref(), Some("blocked == false"));

        assert_eq!(branches[2].condition, None);
        assert_eq!(branches[2].target_table, "StandardText");
        assert_eq!(branches[2].target_column, "code");
        assert_eq!(branches[2].table_filter, None);
    }

    #[test]
    fn test_empty_token_stream_does_not_panic() {
        let mut parser_with_src = Parser::with_source(vec![], String::new());
        let program = parser_with_src
            .parse_program()
            .expect("Empty token stream with source should parse");
        assert!(program.items.is_empty());
    }

    #[test]
    fn test_parser_error_hints_and_contextual_keywords() {
        let err = ParserError::UnexpectedToken {
            expected: "Semicolon".to_string(),
            found: TokenKind::CloseBrace,
            line: 2,
            col: 5,
        };
        assert!(err.hint().unwrap_or_default().contains("semicolon"));
        assert_eq!(err.line(), 2);
        assert_eq!(err.column(), 5);

        let src = r#"
            table StatusLog {
                state: String(20);
                orderBy: Integer;
            }
        "#;
        let tokens = Lexer::new(src).tokenize().expect("lex");
        let prog = Parser::with_source(tokens, src)
            .parse_program()
            .expect("parse contextual keywords as field names");
        let Item::Table(t) = &prog.items[0] else { panic!("expected table") };
        assert_eq!(t.fields[0].name, "state");
        assert_eq!(t.fields[1].name, "orderBy");
    }

    #[test]
    fn test_lexer_edge_cases_comments_and_regex_vs_division() {
        // Unterminated block comment should lex cleanly to EOF without panicking
        let comment_tokens = Lexer::new("table Foo { /* unterminated").tokenize().expect("lex");
        assert!(matches!(comment_tokens.last().map(|t| &t.kind), Some(TokenKind::Eof)));

        // Regex after `return` vs division after identifier
        let regex_tokens = Lexer::new("return /abc/; a / b;").tokenize().expect("lex");
        assert!(regex_tokens.iter().any(|t| matches!(t.kind, TokenKind::Slash)));
    }

    #[test]
    fn test_parse_program_recovering_collects_multiple_items_and_errors() {
        let src = r#"
            table Broken { ??? }
            enum ValidStatus { Open, Closed }
            codeunit AlsoBroken { method( }
            table ValidTable {
                id: Integer;
                primaryKey(id);
            }
        "#;
        let tokens = Lexer::new(src).tokenize().expect("lex");
        let (prog, errors) = Parser::with_source(tokens, src.to_string()).parse_program_recovering();
        assert_eq!(errors.len(), 2, "expected 2 syntax errors, got {:?}", errors);
        assert_eq!(prog.items.len(), 2, "expected 2 valid recovered items");
        assert!(matches!(&prog.items[0], Item::Enum(e) if e.name == "ValidStatus"));
        assert!(matches!(&prog.items[1], Item::Table(t) if t.name == "ValidTable"));
    }

    #[test]
    fn test_tokenize_lossy_collects_multiple_errors_and_preserves_unicode_spans() {
        let src = "table naïve {\n    # label = \"₹100 cafés\";\n    ` name: String;\n}\n";
        let (tokens, lex_errors) = Lexer::new(src).tokenize_lossy();
        assert_eq!(lex_errors.len(), 2, "expected 2 lexical errors, got {:?}", lex_errors);
        assert_eq!(lex_errors[0].line(), 2);
        assert_eq!(lex_errors[1].line(), 3);
        assert!(tokens.iter().any(|t| matches!(&t.kind, TokenKind::Ident(s) if s == "naïve")));
        assert!(tokens.iter().any(|t| matches!(&t.kind, TokenKind::Error(s) if s == "#")));
        assert!(tokens.iter().any(|t| matches!(&t.kind, TokenKind::Error(_))));
        assert!(matches!(tokens.last().map(|t| &t.kind), Some(TokenKind::Eof)));

        // Verify Unicode ident span column & subsequent token column on same line
        let line_src = "table naïve { a: Integer; }";
        let line_toks = Lexer::new(line_src).tokenize().expect("lex");
        let ident_tok = line_toks
            .iter()
            .find(|t| matches!(&t.kind, TokenKind::Ident(s) if s == "naïve"))
            .expect("ident token");
        assert_eq!(ident_tok.span.line, 1);
        assert_eq!(ident_tok.span.column, 7);
        assert_eq!(&line_src[ident_tok.span.byte_range()], "naïve");
        let brace_tok = line_toks
            .iter()
            .find(|t| matches!(t.kind, TokenKind::OpenBrace))
            .expect("brace token");
        assert_eq!(brace_tok.span.column, 13);
    }

    #[test]
    fn test_parse_program_recovering_preserves_fields_after_broken_table_member() {
        let src = r#"
            table Customer {
                id: UUID;
                brokenField missingColon;
                badBlock { unknown = 1; }
                name: String(100);
                primaryKey(id);
            }
        "#;
        let tokens = Lexer::new(src).tokenize().expect("lex");
        let (prog, errors) = Parser::with_source(tokens, src.to_string()).parse_program_recovering();
        assert!(!errors.is_empty(), "expected member recovery errors");
        assert_eq!(prog.items.len(), 1, "table itself must still recover");
        let Item::Table(t) = &prog.items[0] else {
            panic!("expected Table item");
        };
        assert_eq!(t.name, "Customer");
        assert!(t.fields.iter().any(|f| f.name == "id"));
        assert!(t.fields.iter().any(|f| f.name == "name"), "valid field after broken lines must survive: {:?}", t.fields);
        assert_eq!(t.primary_key, vec!["id"]);
    }

    #[test]
    fn test_nested_template_literals_and_escapes() {
        let src = r#"
            codeunit Mailer {
                render() {
                    const s = `outer ${fmt(`inner ${1 + 2}`)} end`;
                    return s;
                }
            }
            table EscapeTest {
                sep: String(10) = "\0\x41\u2014";
                rate: Decimal(18, 6) = 12345678901234567890.123456;
                sci: Decimal(18, 6) = 2.5e-4;
                primaryKey(sep);
            }
        "#;
        let tokens = Lexer::new(src).tokenize().expect("lex");
        let prog = Parser::with_source(tokens, src.to_string()).parse_program().expect("parse");
        assert_eq!(prog.items.len(), 2);
        let Item::Codeunit(cu) = &prog.items[0] else { panic!("expected codeunit") };
        let body = cu.methods[0].body.raw_source.as_deref().expect("raw_source");
        assert!(body.contains("`outer ${fmt(`inner ${1 + 2}`)} end`"), "body: {body}");

        let Item::Table(t) = &prog.items[1] else { panic!("expected table") };
        let default_of = |idx: usize| -> Option<&Expr> {
            t.fields[idx].properties.iter().find(|p| p.name == "default").map(|p| &p.value)
        };
        assert_eq!(default_of(0), Some(&Expr::StringLit("\0A\u{2014}".to_string())));
        assert_eq!(default_of(1), Some(&Expr::DecimalLit("12345678901234567890.123456".to_string())));
        assert_eq!(default_of(2), Some(&Expr::DecimalLit("2.5e-4".to_string())));
    }

    #[test]
    fn test_numeric_overflow_returns_error() {
        let err = Lexer::new("table T { x: Integer = 99999999999999999999999; }")
            .tokenize()
            .expect_err("overflow must error");
        assert!(matches!(err, LexerError::NumericOverflow(1, _)), "got {err:?}");
    }

    #[test]
    fn test_unclosed_eof_never_hangs_in_parser() {
        let cases = [
            r#"statemachine OrderSM for Order { transition Post { from = ["Draft""#,
            r#"statemachine OrderSM for Order { transition Post { approvalMatrix { tier T1 { roles = ["Admin""#,
            r#"statemachine OrderSM for Order { state Draft { timeout(24h) { escalateTo = "Mgr""#,
            r#"table T { primaryKey(id"#,
            r#"tableextension TExt extends T { key(a"#,
        ];
        for src in cases {
            let tokens = Lexer::new(src).tokenize().expect("lex");
            let res = Parser::with_source(tokens, src.to_string()).parse_program();
            assert!(res.is_err(), "expected clean parse error on truncated input: {src}");
        }
    }

    #[test]
    fn test_block_preserves_multiline_indentation_and_body_coords() {
        let src = "codeunit Demo {\n    run() {\n        const html = `\n            <div>\n        `;\n    }\n}";
        let tokens = Lexer::new(src).tokenize().expect("lex");
        let prog = Parser::with_source(tokens, src.to_string()).parse_program().expect("parse");
        let Item::Codeunit(cu) = &prog.items[0] else { panic!("expected codeunit") };
        let body = &cu.methods[0].body;
        assert_eq!((body.body_line, body.body_column), (2, 12));
        assert!(body.raw_source.as_deref().unwrap_or("").contains("            <div>\n        `;"));
    }

    #[test]
    fn test_secondary_key_named_and_unique_syntax() {
        let src = r#"
            table Ledger {
                id: UUID;
                seriesCode: Code(20);
                docNo: Code(20);
                status: String(20);
                primaryKey(id);
                key(status);
                key idx_series_doc(seriesCode, docNo) unique;
                unique key(docNo);
            }
        "#;
        let tokens = Lexer::new(src).tokenize().expect("lex");
        let prog = Parser::with_source(tokens, src).parse_program().expect("parse");
        let Item::Table(t) = &prog.items[0] else { panic!("expected table") };
        assert_eq!(t.keys.len(), 3);
        assert_eq!(t.keys[0].name, None);
        assert!(!t.keys[0].unique);
        assert_eq!(t.keys[1].name.as_deref(), Some("idx_series_doc"));
        assert_eq!(t.keys[1].fields, vec!["seriesCode", "docNo"]);
        assert!(t.keys[1].unique);
        assert_eq!(t.keys[2].name, None);
        assert!(t.keys[2].unique);
    }

    #[test]
    fn test_tokenize_for_parser_skips_js_bodies_handles_hash_and_regex() {
        let src = r#"
            codeunit RegTools {
                public check(code: string): boolean {
                    const #secret = 1;
                    const s = `outer ${`inner`} /notregex/`;
                    // trailing comment }
                    return /^[A-Z]{2,4}$/.test(code);
                }
            }
        "#;
        let tokens = Lexer::new(src).tokenize_for_parser().expect("tokenize_for_parser");
        assert!(
            !tokens.iter().any(|t| matches!(&t.kind, TokenKind::StringLit(s) if s.contains("outer"))),
            "inner JS template literals must not allocate outer tokens"
        );
        let prog = Parser::with_source(tokens, src.to_string()).parse_program().expect("parse");
        let Item::Codeunit(cu) = &prog.items[0] else { panic!("expected codeunit") };
        let body = &cu.methods[0].body;
        let raw = body.raw_source.as_deref().expect("raw_source");
        assert!(raw.contains("#secret = 1;"), "{raw}");
        assert!(raw.contains("return /^[A-Z]{2,4}$/.test(code);"), "{raw}");

        let trunc = "codeunit Broken { run() { const x = { a: 1; ";
        let (toks, _lex_errs) = Lexer::new(trunc).tokenize_for_parser_lossy();
        let (_prog, parse_errs) = Parser::with_source(toks, trunc.to_string()).parse_program_recovering();
        assert!(!parse_errs.is_empty(), "expected clean parse error on truncated JS body");
    }

    #[test]
    fn test_tokenize_for_parser_scans_trigger_bodies_in_page_report_statemachine() {
        let src = r#"
            @deprecated
            page OrderCard for Order {
                pageType = Card;
                onOpenPage() {
                    const #hidden = /card-open/i;
                    return;
                }
                layout {
                    area(Content) {
                        field(code) {
                            onValidate() {
                                const #re = /^ORD-\d+$/;
                            }
                        }
                    }
                }
                actions {
                    action(Post) {
                        caption = "Post";
                        onAction() {
                            const #ok = /done/.test("done");
                        }
                    }
                }
            }

            statemachine OrderFlow for Order.status {
                state Draft;
                state Posted;
                transition post from Draft to Posted {
                    guard(rec) { const #g = /^Draft$/.test(rec.status); return #g; }
                    onTransition(rec) { const re = /ok/; }
                }
            }
        "#;
        let tokens = Lexer::new(src)
            .tokenize_for_parser()
            .expect("tokenize_for_parser on triggers");
        assert!(
            !tokens.iter().any(|t| matches!(&t.kind, TokenKind::Ident(s) if s == "card")),
            "JS regex tokens inside page triggers should not be allocated"
        );
        let prog = Parser::with_source(tokens, src)
            .parse_program()
            .expect("parse trigger blocks");
        assert_eq!(prog.items.len(), 2);
        assert_eq!(prog.items[0].annotations(), &["deprecated".to_string()]);
        let Item::Page(p) = &prog.items[0] else { panic!("expected page") };
        assert!(p.triggers[0].body.raw_source.as_deref().unwrap().contains("#hidden = /card-open/i"));
        assert!(p.controls[0].children[0].triggers[0].body.raw_source.as_deref().unwrap().contains("#re = /^ORD-\\d+$/"));
        assert!(p.actions[0].on_action.as_ref().unwrap().raw_source.as_deref().unwrap().contains("#ok = /done/"));
        let Item::StateMachine(sm) = &prog.items[1] else { panic!("expected statemachine") };
        assert!(sm.transitions[0].guard.as_ref().unwrap().raw_source.as_deref().unwrap().contains("#g"));
    }

    #[test]
    fn test_parse_program_recovering_preserves_partial_page_and_codeunit() {
        let src = r#"
            page PartialPage for Customer {
                pageType = Card;
                layout {
                    area(Content) {
                        field(goodBefore) { caption = "Good Before"; }
                        action(BadChild = )
                        field(goodAfter) { caption = "Good After"; }
                    }
                }
            }

            codeunit PartialCU {
                goodOne(): void { return; }
                broken(a: ) { return; }
                goodTwo(): number { return 1; }
            }

            table UnclosedHeader {
                id: UUID;
                bad { broken =
            codeunit AfterUnclosed {
                ok(): void { return; }
            }
        "#;
        let (toks, lex_errs) = Lexer::new(src).tokenize_for_parser_lossy();
        assert!(lex_errs.is_empty(), "unexpected lex_errs: {lex_errs:?}");
        let (prog, parse_errs) = Parser::with_source(toks, src).parse_program_recovering();
        assert!(parse_errs.len() >= 3, "expected multiple errors recovered: {parse_errs:?}");
        assert!(prog.items.len() >= 3, "expected PartialPage, PartialCU, and AfterUnclosed salvaged: {:?}", prog.items);
        let Item::Page(p) = &prog.items[0] else { panic!("expected page") };
        let area = &p.controls[0];
        assert!(area.children.iter().any(|c| c.name == "goodBefore"));
        assert!(area.children.iter().any(|c| c.name == "goodAfter"), "expected goodAfter salvaged: {:?}", area.children);
        let Item::Codeunit(cu) = &prog.items[1] else { panic!("expected codeunit") };
        assert!(cu.methods.iter().any(|m| m.name == "goodOne"));
        assert!(cu.methods.iter().any(|m| m.name == "goodTwo"));
        assert!(
            prog.items.iter().any(|it| matches!(it, Item::Codeunit(c) if c.name == "AfterUnclosed")),
            "expected AfterUnclosed codeunit salvaged after unclosed table brace: {:?}",
            prog.items
        );
    }
}
