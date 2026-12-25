use bosc_ir::{diag_codes, *};
use bosc_syntax::{Lexer, Parser};

use crate::page_resolver::ModelCatalog;
use crate::report_merger::merge_report_with_extensions;
use crate::report_resolver::ReportResolver;
use crate::SemanticAnalyzer;

#[test]
fn test_report_semantic_lowering_and_extension_merging() {
    let source = r#"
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
    "#;

    let tokens = Lexer::new(source).tokenize().expect("Lexing failed");
    let program = Parser::with_source(tokens, source.to_string())
        .parse_program()
        .expect("Parsing failed");

    let analyzer = SemanticAnalyzer::new("bos.sales");
    let model = analyzer.analyze_and_lower(&program).expect("Lowering failed");

    assert_eq!(model.reports.len(), 1);
    assert_eq!(model.report_extensions.len(), 1);

    let base_rep = &model.reports[0];
    let rep_ext = &model.report_extensions[0];

    assert_eq!(base_rep.name, "CustomerAgingReport");
    assert_eq!(base_rep.parameters.len(), 2);
    assert_eq!(base_rep.data_sources.len(), 1);
    assert_eq!(base_rep.data_items.len(), 1);
    assert_eq!(base_rep.data_items[0].columns.len(), 2);
    assert_eq!(base_rep.data_items[0].data_items.len(), 1);
    assert_eq!(base_rep.rendering.len(), 1);
    assert_eq!(base_rep.rendering[0].bands.len(), 6);
    assert_eq!(base_rep.rendering[0].bands[2].data_item.as_deref(), Some("Customer"));
    assert!(base_rep.request_page.is_some());
    assert_eq!(base_rep.request_page.as_ref().unwrap().controls.len(), 1);

    // Merge report extension
    let merged = merge_report_with_extensions(base_rep, &[rep_ext.clone()]);

    assert_eq!(merged.parameters.len(), 3);
    assert_eq!(merged.parameters[2].name, "minOverdue");
    assert_eq!(merged.data_sources.len(), 2);
    assert_eq!(merged.data_sources[1].name, "CustomAgingQuery");
    assert_eq!(merged.rendering.len(), 2);
    assert_eq!(merged.rendering[1].name, "WordExecutive");
    assert_eq!(merged.rendering[1].layout_type, ReportLayoutType::WordTemplate);
}

#[test]
fn test_report_resolver_auto_synthesizes_default_layout_and_request_page() {
    let source = r#"
        table Customer {
            id: String(50) { notNull = true; };
            customer_no: String(20) { notNull = true; unique = true; };
            name: String(100) { caption = "Customer Name"; };
            credit_limit: Decimal(18, 2) { caption = "Credit Limit"; };
            primaryKey(id);
        }

        report MinimalCustomerList {
            caption: "Customer Directory";

            parameters {
                activeOnly: Boolean [caption: "Active Only", default: true];
            }

            dataset {
                dataitem Customer from table Customer {
                    requestFilterFields: customer_no, name;
                    column(cust_no; customer_no) {}
                    column(cust_name; name) {}
                    column(credit; credit_limit) { aggregate: Sum; }
                }
            }
        }
    "#;

    let tokens = Lexer::new(source).tokenize().expect("Lexing failed");
    let program = Parser::with_source(tokens, source.to_string())
        .parse_program()
        .expect("Parsing failed");

    let analyzer = SemanticAnalyzer::new("bos.crm");
    let model = analyzer.analyze_and_lower(&program).expect("Lowering failed");

    let catalog = ModelCatalog::new(vec![&model]);
    let resolver = ReportResolver::new(&catalog, "bos.crm");

    let base_rep = &model.reports[0];
    let outcome = resolver.resolve_and_compile(base_rep, &[]);

    let compiled = &outcome.compiled_report;
    assert_eq!(compiled.name, "MinimalCustomerList");
    assert_eq!(compiled.caption, "Customer Directory");

    // 1. Verify Auto-Synthesized Request Page
    assert_eq!(compiled.request_page.controls.len(), 1); // Content area
    let area = &compiled.request_page.controls[0];
    assert_eq!(area.name, "Content");
    assert_eq!(area.children.len(), 2); // Options FastTab + Filter: Customer FastTab

    let options_tab = &area.children[0];
    assert_eq!(options_tab.name, "Options");
    assert_eq!(options_tab.children.len(), 1);
    assert_eq!(options_tab.children[0].name, "activeOnly");

    let filter_tab = &area.children[1];
    assert_eq!(filter_tab.name, "Filter: Customer");
    assert_eq!(filter_tab.children.len(), 2);
    assert_eq!(filter_tab.children[0].name, "customer_no");
    assert_eq!(filter_tab.children[1].name, "name");

    // 2. Verify Auto-Synthesized Default Corporate Layout
    assert_eq!(compiled.layouts.len(), 1);
    let auto_layout = &compiled.layouts[0];
    assert_eq!(auto_layout.name, "AutoLayout");
    assert_eq!(auto_layout.layout_type, ReportLayoutType::AutoLayout);
    assert!(auto_layout.is_default);

    // Verify Bands: PageHeader, TransHeader, Detail (Tablix), TransFooter, ReportSummary, PageFooter
    assert_eq!(auto_layout.bands.len(), 6);
    assert_eq!(auto_layout.bands[0].band_type, ReportBandType::PageHeader);
    assert_eq!(auto_layout.bands[1].band_type, ReportBandType::TransHeader);
    assert_eq!(auto_layout.bands[2].band_type, ReportBandType::Detail);
    assert_eq!(auto_layout.bands[3].band_type, ReportBandType::TransFooter);
    assert_eq!(auto_layout.bands[4].band_type, ReportBandType::ReportSummary);
    assert_eq!(auto_layout.bands[5].band_type, ReportBandType::PageFooter);

    // Verify Tablix detail grid inside Detail band
    let detail_band = &auto_layout.bands[2];
    assert_eq!(detail_band.controls.len(), 1);
    let tablix_ctrl = &detail_band.controls[0];
    assert_eq!(tablix_ctrl.kind, ReportControlKind::Tablix);

    let tablix = tablix_ctrl.tablix.as_ref().expect("Tablix must exist");
    assert_eq!(tablix.body_rows.len(), 1);
    let cells = &tablix.body_rows[0].cells;
    assert_eq!(cells.len(), 3); // cust_no, cust_name, credit
    assert_eq!(cells[0].controls[0].name, "cust_no");
    assert_eq!(cells[1].controls[0].name, "cust_name");
    assert_eq!(cells[2].controls[0].name, "credit");
}

#[test]
fn dataset_shorthand_becomes_one_data_item() {
    let source = r#"
        table Vendor {
            no: String(20) { notNull = true; };
            name: String(80);
            primaryKey(no);
        }
        report VendorTrialBalance {
            caption = "Vendor Trial Balance";
            dataset: Vendor;
            columns {
                column(no, no);
                column(name, name);
            }
        }
    "#;
    let tokens = Lexer::new(source).tokenize().expect("lex");
    let program = Parser::with_source(tokens, source.to_string()).parse_program().expect("parse");
    let model = SemanticAnalyzer::new("test.procurement").analyze_and_lower(&program).expect("lower");
    assert_eq!(model.reports[0].data_items.len(), 1);
    assert_eq!(model.reports[0].data_items[0].source_name, "Vendor");
    assert_eq!(model.reports[0].data_items[0].columns.len(), 2);
    assert_eq!(model.reports[0].data_items[0].columns[0].source_expr, "no");
}

#[test]
fn unsupported_report_controls_emit_bos3503() {
    let source = r#"
        table Item {
            no: String(20) { notNull = true; };
            primaryKey(no);
        }
        report BadSubreport {
            caption = "Bad Subreport";
            dataset: Item;
            columns {
                column(no, no);
            }
            rendering {
                layout(Main) {
                    type: BosLayout;
                    bands {
                        detail(height: "10mm") {
                            subreport(NestedMissing) {
                                x: "10mm";
                                y: "2mm";
                                width: "40mm";
                                height: "8mm";
                            }
                        }
                    }
                }
            }
        }
    "#;
    let tokens = Lexer::new(source).tokenize().expect("lex");
    let program = Parser::with_source(tokens, source.to_string())
        .parse_program()
        .expect("parse");
    let model = SemanticAnalyzer::new("bos.report_samples")
        .analyze_and_lower(&program)
        .expect("lower");
    let catalog = ModelCatalog::new(vec![&model]);
    let resolver = ReportResolver::new(&catalog, "bos.report_samples");
    let outcome = resolver.resolve_and_compile(&model.reports[0], &[]);
    let has = outcome
        .diagnostics
        .iter()
        .any(|d| d.code == diag_codes::REPORT_CONTROL_UNSUPPORTED);
    assert!(
        has,
        "expected BOS3503 for subreport without reportName, got {:?}",
        outcome.diagnostics
    );
}
