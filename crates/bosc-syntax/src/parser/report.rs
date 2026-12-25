use crate::ast::*;
use crate::token::{Span, TokenKind};
use super::{Parser, ParserError};

impl Parser {
    pub(super) fn parse_report_parameters(&mut self) -> Result<Vec<ReportParameterDef>, ParserError> {
        self.expect(TokenKind::OpenBrace)?;
        let mut params = Vec::new();
        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let (p_name, p_span) = self.expect_ident()?;
            self.expect(TokenKind::Colon)?;
            let p_type = self.parse_type_annotation_str()?;
            let mut properties = Vec::new();
            if self.peek_kind() == &TokenKind::OpenBracket {
                self.advance();
                while self.peek_kind() != &TokenKind::CloseBracket && self.peek_kind() != &TokenKind::Eof {
                    properties.push(self.parse_property()?);
                    if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                }
                self.expect(TokenKind::CloseBracket)?;
            } else if self.peek_kind() == &TokenKind::OpenBrace {
                self.advance();
                while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                    properties.push(self.parse_property()?);
                    if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                }
                self.expect(TokenKind::CloseBrace)?;
            }
            if self.peek_kind() == &TokenKind::Semicolon {
                self.advance();
            }
            params.push(ReportParameterDef {
                name: p_name,
                data_type: p_type,
                properties,
                span: p_span,
            });
        }
        self.expect(TokenKind::CloseBrace)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(params)
    }

    pub(super) fn parse_report_column(&mut self) -> Result<ReportColumnDef, ParserError> {
        let start_span = self.peek().span.clone();
        self.advance(); // consume "column"
        let (name, source_expr, properties) = if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let (col_name, _) = self.expect_ident()?;
            let mut src_expr = col_name.clone();
            if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Colon {
                self.advance();
                let expr = self.parse_expr()?;
                src_expr = match expr {
                    Expr::Ident(id) => id,
                    Expr::StringLit(s) => s,
                    _ => format!("{:?}", expr),
                };
            }
            self.expect(TokenKind::CloseParen)?;
            let mut props = Vec::new();
            if self.peek_kind() == &TokenKind::OpenBrace {
                self.advance();
                while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                    props.push(self.parse_property()?);
                }
                self.expect(TokenKind::CloseBrace)?;
            }
            (col_name, src_expr, props)
        } else {
            let (col_name, _) = self.expect_ident()?;
            let mut src_expr = col_name.clone();
            if self.peek_kind() == &TokenKind::Colon || self.peek_kind() == &TokenKind::Assign {
                self.advance();
                let expr = self.parse_expr()?;
                src_expr = match expr {
                    Expr::Ident(id) => id,
                    Expr::StringLit(s) => s,
                    _ => format!("{:?}", expr),
                };
            }
            let mut props = Vec::new();
            if self.peek_kind() == &TokenKind::OpenBracket {
                self.advance();
                while self.peek_kind() != &TokenKind::CloseBracket && self.peek_kind() != &TokenKind::Eof {
                    props.push(self.parse_property()?);
                    if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                }
                self.expect(TokenKind::CloseBracket)?;
            }
            (col_name, src_expr, props)
        };
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(ReportColumnDef {
            name,
            source_expr,
            properties,
            span: start_span,
        })
    }

    pub(super) fn parse_report_data_source(&mut self) -> Result<ReportDataSourceDef, ParserError> {
        let start_span = self.peek().span.clone();
        self.advance(); // consume "datasource"
        let (ds_name, _) = self.expect_ident()?;
        let mut s_type = "table".to_string();
        if let Some(s) = self.peek_ident() {
            if s == "from" {
                self.advance();
                if let Some(type_ident) = self.peek_ident() {
                    if matches!(type_ident.to_lowercase().as_str(), "table" | "query" | "view" | "codeunit" | "virtual") {
                        s_type = type_ident.to_lowercase();
                        self.advance();
                    }
                }
            }
        }
        let s_name = self.expect_ident()?.0;
        self.expect(TokenKind::OpenBrace)?;
        let mut properties = Vec::new();
        let mut columns = Vec::new();
        let mut triggers = Vec::new();
        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if let Some(s) = self.peek_ident() {
                if s == "column" {
                    columns.push(self.parse_report_column()?);
                } else if s.starts_with("on") && self.peek_second_kind() == Some(&TokenKind::OpenParen) {
                    triggers.push(self.parse_trigger()?);
                } else if s == "requestFilterFields" || s == "request_filter_fields" {
                    let prop_span = self.peek().span.clone();
                    self.advance();
                    if self.peek_kind() == &TokenKind::Colon || self.peek_kind() == &TokenKind::Assign {
                        self.advance();
                    }
                    let mut fields = Vec::new();
                    while self.peek_kind() != &TokenKind::Semicolon && self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                        if let Some(f_name) = self.peek_ident() {
                            self.advance();
                            fields.push(Expr::Ident(f_name));
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        } else {
                            break;
                        }
                    }
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                    properties.push(Property {
                        name: "requestFilterFields".to_string(),
                        value: Expr::ArrayLit(fields),
                        span: prop_span,
                    });
                } else if self.peek_second_kind() == Some(&TokenKind::Assign) || self.peek_second_kind() == Some(&TokenKind::Colon) {
                    properties.push(self.parse_property()?);
                } else {
                    self.advance();
                }
            } else {
                self.advance();
            }
        }
        self.expect(TokenKind::CloseBrace)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(ReportDataSourceDef {
            name: ds_name,
            source_type: s_type,
            source_name: s_name,
            properties,
            columns,
            triggers,
            span: start_span,
        })
    }

    pub(super) fn parse_report_data_item_v2(&mut self) -> Result<ReportDataItemDef, ParserError> {
        let start_span = self.peek().span.clone();
        self.advance(); // consume "dataitem"
        let (name, source_type, source_name) = if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let (di_name, _) = self.expect_ident()?;
            let s_type = "table".to_string();
            let mut s_name = di_name.clone();
            if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma {
                self.advance();
                s_name = self.expect_ident()?.0;
            }
            self.expect(TokenKind::CloseParen)?;
            (di_name, s_type, s_name)
        } else {
            let (di_name, _) = self.expect_ident()?;
            let mut s_type = "table".to_string();
            if let Some(s) = self.peek_ident() {
                if s == "from" {
                    self.advance();
                    if let Some(type_ident) = self.peek_ident() {
                        if matches!(type_ident.to_lowercase().as_str(), "table" | "query" | "view" | "codeunit" | "virtual") {
                            s_type = type_ident.to_lowercase();
                            self.advance();
                        }
                    }
                }
            }
            let s_name = self.expect_ident()?.0;
            (di_name, s_type, s_name)
        };

        self.expect(TokenKind::OpenBrace)?;
        let mut properties = Vec::new();
        let mut columns = Vec::new();
        let mut data_items = Vec::new();
        let mut triggers = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if self.peek_kind() == &TokenKind::Dataitem {
                data_items.push(self.parse_report_data_item_v2()?);
            } else if let Some(s) = self.peek_ident() {
                if s == "column" {
                    columns.push(self.parse_report_column()?);
                } else if s == "dataitem" {
                    data_items.push(self.parse_report_data_item_v2()?);
                } else if s.starts_with("on") && self.peek_second_kind() == Some(&TokenKind::OpenParen) {
                    triggers.push(self.parse_trigger()?);
                } else if s == "requestFilterFields" || s == "request_filter_fields" {
                    let prop_span = self.peek().span.clone();
                    self.advance();
                    if self.peek_kind() == &TokenKind::Colon || self.peek_kind() == &TokenKind::Assign {
                        self.advance();
                    }
                    let mut fields = Vec::new();
                    while self.peek_kind() != &TokenKind::Semicolon && self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                        if let Some(f_name) = self.peek_ident() {
                            self.advance();
                            fields.push(Expr::Ident(f_name));
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        } else {
                            break;
                        }
                    }
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                    properties.push(Property {
                        name: "requestFilterFields".to_string(),
                        value: Expr::ArrayLit(fields),
                        span: prop_span,
                    });
                } else if self.peek_second_kind() == Some(&TokenKind::Assign) || self.peek_second_kind() == Some(&TokenKind::Colon) {
                    properties.push(self.parse_property()?);
                } else {
                    self.advance();
                }
            } else {
                self.advance();
            }
        }
        self.expect(TokenKind::CloseBrace)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }

        Ok(ReportDataItemDef {
            name,
            source_type,
            source_name,
            properties,
            columns,
            data_items,
            triggers,
            span: start_span,
        })
    }

    pub(super) fn parse_report_control(&mut self) -> Result<ReportControlDef, ParserError> {
        let (kind, start_span) = self.expect_ident()?;
        let name = if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let (n, _) = self.expect_ident()?;
            self.expect(TokenKind::CloseParen)?;
            n
        } else {
            kind.clone()
        };
        let mut properties = Vec::new();
        if self.peek_kind() == &TokenKind::OpenBrace {
            self.advance();
            while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                if self.peek_second_kind() == Some(&TokenKind::Assign) || self.peek_second_kind() == Some(&TokenKind::Colon) {
                    properties.push(self.parse_property()?);
                } else {
                    self.advance();
                }
            }
            self.expect(TokenKind::CloseBrace)?;
        }
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(ReportControlDef {
            name,
            kind,
            properties,
            span: start_span,
        })
    }

    pub(super) fn parse_report_band(&mut self) -> Result<ReportBandDef, ParserError> {
        let (mut band_type, start_span) = self.expect_ident()?;
        let mut properties = Vec::new();
        if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            if band_type.eq_ignore_ascii_case("band") {
                let (actual_bt, _) = self.expect_ident()?;
                band_type = actual_bt;
                if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma {
                    self.advance();
                    if self.peek_ident_str().is_some() && self.peek_second_kind() != Some(&TokenKind::Assign) && self.peek_second_kind() != Some(&TokenKind::Colon) {
                        let (name, _) = self.expect_ident()?;
                        properties.push(Property {
                            name: "name".to_string(),
                            value: Expr::Ident(name),
                            span: start_span.clone(),
                        });
                        if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma {
                            self.advance();
                        }
                    }
                }
            } else if self.peek_ident_str().is_some() && self.peek_second_kind() != Some(&TokenKind::Assign) && self.peek_second_kind() != Some(&TokenKind::Colon) {
                let (name, _) = self.expect_ident()?;
                properties.push(Property {
                    name: "name".to_string(),
                    value: Expr::Ident(name),
                    span: start_span.clone(),
                });
                if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma {
                    self.advance();
                }
            }
            while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
                properties.push(self.parse_property()?);
                if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                    self.advance();
                }
            }
            self.expect(TokenKind::CloseParen)?;
        }
        let mut controls = Vec::new();
        if self.peek_kind() == &TokenKind::OpenBrace {
            self.advance();
            while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                if self.peek_ident_str().is_some() {
                    if self.peek_second_kind() == Some(&TokenKind::Assign) || self.peek_second_kind() == Some(&TokenKind::Colon) {
                        properties.push(self.parse_property()?);
                    } else {
                        controls.push(self.parse_report_control()?);
                    }
                } else {
                    self.advance();
                }
            }
            self.expect(TokenKind::CloseBrace)?;
        }
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(ReportBandDef {
            band_type,
            properties,
            controls,
            span: start_span,
        })
    }

    pub(super) fn parse_report_layout(&mut self) -> Result<ReportLayoutDef, ParserError> {
        let start_span = self.peek().span.clone();
        self.advance(); // consume "layout"
        let mut layout_type = "BosLayout".to_string();
        let name = if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let (n, _) = self.expect_ident()?;
            if self.peek_kind() == &TokenKind::Semicolon {
                self.advance();
                layout_type = self.expect_ident()?.0;
            }
            self.expect(TokenKind::CloseParen)?;
            n
        } else {
            self.expect_ident()?.0
        };
        self.expect(TokenKind::OpenBrace)?;
        let mut properties = Vec::new();
        let mut bands = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if let Some(s) = self.peek_ident() {
                if s == "type" && (self.peek_second_kind() == Some(&TokenKind::Colon) || self.peek_second_kind() == Some(&TokenKind::Assign)) {
                    let prop = self.parse_property()?;
                    if let Expr::Ident(ref t) | Expr::StringLit(ref t) = prop.value {
                        layout_type = t.clone();
                    }
                    properties.push(prop);
                } else if s == "bands" || s == "sections" {
                    self.advance();
                    self.expect(TokenKind::OpenBrace)?;
                    while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                        bands.push(self.parse_report_band()?);
                    }
                    self.expect(TokenKind::CloseBrace)?;
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                } else if s == "band" || matches!(s.to_lowercase().as_str(), "reportheader" | "pageheader" | "transheader" | "groupheader" | "detail" | "childband" | "groupfooter" | "transfooter" | "reportsummary" | "pagefooter" | "watermark") {
                    bands.push(self.parse_report_band()?);
                } else if self.peek_second_kind() == Some(&TokenKind::Assign) || self.peek_second_kind() == Some(&TokenKind::Colon) {
                    properties.push(self.parse_property()?);
                } else {
                    self.advance();
                }
            } else {
                self.advance();
            }
        }
        self.expect(TokenKind::CloseBrace)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(ReportLayoutDef {
            name,
            layout_type,
            properties,
            bands,
            span: start_span,
        })
    }

    pub(super) fn parse_report_rendering(&mut self) -> Result<Vec<ReportLayoutDef>, ParserError> {
        self.advance(); // consume "rendering" or "layouts"
        self.expect(TokenKind::OpenBrace)?;
        let mut layouts = Vec::new();
        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if self.peek_ident_str() == Some("layout") {
                layouts.push(self.parse_report_layout()?);
            } else {
                self.advance();
            }
        }
        self.expect(TokenKind::CloseBrace)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(layouts)
    }

    pub(super) fn parse_request_page_def(&mut self, report_name: &str, source_table: Option<String>) -> Result<PageDef, ParserError> {
        let start_tok = self.peek().clone();
        self.advance(); // consume "requestpage"
        self.expect(TokenKind::OpenBrace)?;
        let mut properties = Vec::new();
        let mut controls = Vec::new();
        let mut actions = Vec::new();
        let mut triggers = Vec::new();
        let variables = Vec::new();
        let style = Vec::new();
        let views = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if let Some(s) = self.peek_ident() {
                if s == "layout" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                    self.advance();
                    self.expect(TokenKind::OpenBrace)?;
                    while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                        controls.push(self.parse_page_control()?);
                    }
                    self.expect(TokenKind::CloseBrace)?;
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                } else if matches!(s.as_str(), "actions" | "commands")
                    && self.peek_second_kind() == Some(&TokenKind::OpenBrace)
                {
                    self.advance();
                    self.expect(TokenKind::OpenBrace)?;
                    while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                        actions.push(self.parse_page_action()?);
                    }
                    self.expect(TokenKind::CloseBrace)?;
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                } else if s.starts_with("on") && self.peek_second_kind() == Some(&TokenKind::OpenParen) {
                    triggers.push(self.parse_trigger()?);
                } else if self.peek_second_kind() == Some(&TokenKind::Assign)
                    || self.peek_second_kind() == Some(&TokenKind::Colon)
                {
                    properties.push(self.parse_property()?);
                } else {
                    self.advance();
                }
            } else {
                self.advance();
            }
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(PageDef {
            name: format!("{}RequestPage", report_name),
            annotations: Vec::new(),
            page_type: "StandardDialog".to_string(),
            source_table,
            properties,
            views,
            controls,
            actions,
            triggers,
            variables,
            style,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }

    pub(super) fn parse_report(&mut self) -> Result<ReportDef, ParserError> {
        let start_tok = self.expect(TokenKind::Report)?;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(s) | TokenKind::StringLit(s) => {
                self.advance();
                s
            }
            _ => {
                let tok = self.peek();
                return Err(ParserError::UnexpectedToken {
                    expected: "identifier or string".to_string(),
                    found: tok.kind.clone(),
                    line: tok.span.line as usize,
                    col: tok.span.column as usize,
                });
            }
        };
        let mut source_table = if self.peek_kind() == &TokenKind::For {
            self.advance();
            Some(self.expect_ident()?.0)
        } else {
            None
        };
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut parameters = Vec::new();
        let mut data_sources = Vec::new();
        let mut data_items = Vec::new();
        let mut request_page = None;
        let mut layouts = Vec::new();
        let mut elements = Vec::new();
        let mut triggers = Vec::new();
        let mut columns = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                match self.peek_kind().clone() {
                    TokenKind::Elements => {
                        self.advance();
                        self.expect(TokenKind::OpenBrace)?;
                        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                            if self.peek_kind() == &TokenKind::Dataitem {
                                let d_start = self.cursor;
                                let parsed = self.parse_dataitem();
                                if let Some(di) = self.recover_member(d_start, parsed)? {
                                    elements.push(di);
                                }
                            } else {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::Dataitem => {
                        data_items.push(self.parse_report_data_item_v2()?);
                    }
                    TokenKind::Ident(s) if s == "parameters" || s == "params" => {
                        self.advance();
                        parameters = self.parse_report_parameters()?;
                    }
                    TokenKind::Ident(s) if s == "dataset" => {
                        self.advance();
                        if self.peek_kind() == &TokenKind::Colon || self.peek_kind() == &TokenKind::Assign {
                            self.advance();
                            let (tbl_name, _) = self.expect_ident()?;
                            source_table = Some(tbl_name);
                            if self.peek_kind() == &TokenKind::Semicolon {
                                self.advance();
                            }
                        } else {
                            self.expect(TokenKind::OpenBrace)?;
                            while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                                let d_start = self.cursor;
                                let d_res = (|| -> Result<(), ParserError> {
                                    if self.peek_kind() == &TokenKind::Dataitem {
                                        data_items.push(self.parse_report_data_item_v2()?);
                                    } else if let Some(sub_s) = self.peek_ident() {
                                        if sub_s == "datasource" {
                                            data_sources.push(self.parse_report_data_source()?);
                                        } else if sub_s == "dataitem" {
                                            data_items.push(self.parse_report_data_item_v2()?);
                                        } else {
                                            self.advance();
                                        }
                                    } else {
                                        self.advance();
                                    }
                                    Ok(())
                                })();
                                self.recover_member(d_start, d_res)?;
                            }
                            self.expect(TokenKind::CloseBrace)?;
                            if self.peek_kind() == &TokenKind::Semicolon {
                                self.advance();
                            }
                        }
                    }
                    TokenKind::Ident(s) if s == "datasource" => {
                        data_sources.push(self.parse_report_data_source()?);
                    }
                    TokenKind::Ident(s) if s == "requestpage" || s == "requestPage" => {
                        request_page = Some(self.parse_request_page_def(&name, source_table.clone())?);
                    }
                    TokenKind::Ident(s) if s == "rendering" || s == "layouts" => {
                        layouts = self.parse_report_rendering()?;
                    }
                    TokenKind::Ident(s) if s == "columns" => {
                        self.advance();
                        self.expect(TokenKind::OpenBrace)?;
                        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                            if self.peek_ident_str() == Some("column") {
                                columns.push(self.parse_report_column()?);
                            } else {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                    TokenKind::Ident(s) if s.starts_with("on") && self.peek_second_kind() == Some(&TokenKind::OpenParen) => {
                        triggers.push(self.parse_trigger()?);
                    }
                    TokenKind::Ident(_)
                        if self.peek_second_kind() == Some(&TokenKind::Assign)
                            || self.peek_second_kind() == Some(&TokenKind::Colon) =>
                    {
                        let prop = self.parse_property()?;
                        if prop.name == "sourceTable" || prop.name == "source_table" {
                            if let Expr::Ident(ref tbl) | Expr::StringLit(ref tbl) = prop.value {
                                source_table = Some(tbl.clone());
                            }
                        }
                        properties.push(prop);
                    }
                    TokenKind::OpenBrace => {
                        let blk = self.parse_block()?;
                        triggers.push(TriggerDef {
                            name: "onRun".to_string(),
                            params: Vec::new(),
                            body: blk.clone(),
                            span: blk.span,
                        });
                    }
                    _ => {
                        self.advance();
                    }
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(ReportDef {
            name,
            annotations: Vec::new(),
            source_table,
            properties,
            parameters,
            data_sources,
            data_items,
            columns,
            request_page,
            layouts,
            elements,
            triggers,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }

    pub(super) fn parse_report_ext(&mut self) -> Result<ReportExtDef, ParserError> {
        let start_tok = self.expect(TokenKind::ReportExtension)?;
        let name = match self.peek_kind().clone() {
            TokenKind::Ident(s) | TokenKind::StringLit(s) => {
                self.advance();
                s
            }
            _ => {
                let tok = self.peek();
                return Err(ParserError::UnexpectedToken {
                    expected: "identifier or string".to_string(),
                    found: tok.kind.clone(),
                    line: tok.span.line as usize,
                    col: tok.span.column as usize,
                });
            }
        };
        let target_report = if self.peek_kind() == &TokenKind::Extends || self.peek_kind() == &TokenKind::For {
            self.advance();
            match self.peek_kind().clone() {
                TokenKind::Ident(s) | TokenKind::StringLit(s) => {
                    self.advance();
                    s
                }
                _ => {
                    let tok = self.peek();
                    return Err(ParserError::UnexpectedToken {
                        expected: "target report name (identifier or string)".to_string(),
                        found: tok.kind.clone(),
                        line: tok.span.line as usize,
                        col: tok.span.column as usize,
                    });
                }
            }
        } else {
            name.clone()
        };
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut parameters = Vec::new();
        let mut data_sources = Vec::new();
        let mut data_items = Vec::new();
        let mut request_page = None;
        let mut layouts = Vec::new();
        let mut triggers = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            match self.peek_kind().clone() {
                TokenKind::Dataitem => {
                    data_items.push(self.parse_report_data_item_v2()?);
                }
                TokenKind::Ident(s) if s == "parameters" || s == "params" => {
                    self.advance();
                    parameters = self.parse_report_parameters()?;
                }
                TokenKind::Ident(s) if s == "dataset" => {
                    self.advance();
                    self.expect(TokenKind::OpenBrace)?;
                    while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                        if self.peek_kind() == &TokenKind::Dataitem {
                            data_items.push(self.parse_report_data_item_v2()?);
                        } else if let Some(sub_s) = self.peek_ident() {
                            if sub_s == "datasource" {
                                data_sources.push(self.parse_report_data_source()?);
                            } else if sub_s == "dataitem" {
                                data_items.push(self.parse_report_data_item_v2()?);
                            } else {
                                self.advance();
                            }
                        } else {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::CloseBrace)?;
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                }
                TokenKind::Ident(s) if s == "datasource" => {
                    data_sources.push(self.parse_report_data_source()?);
                }
                TokenKind::Ident(s) if s == "requestpage" || s == "requestPage" => {
                    request_page = Some(self.parse_request_page_def(&name, None)?);
                }
                TokenKind::Ident(s) if s == "rendering" || s == "layouts" => {
                    layouts = self.parse_report_rendering()?;
                }
                TokenKind::Ident(s) if s.starts_with("on") && self.peek_second_kind() == Some(&TokenKind::OpenParen) => {
                    triggers.push(self.parse_trigger()?);
                }
                TokenKind::Ident(_)
                    if self.peek_second_kind() == Some(&TokenKind::Assign)
                        || self.peek_second_kind() == Some(&TokenKind::Colon) =>
                {
                    properties.push(self.parse_property()?);
                }
                _ => {
                    self.advance();
                }
            }
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(ReportExtDef {
            name,
            annotations: Vec::new(),
            target_report,
            properties,
            parameters,
            data_sources,
            data_items,
            request_page,
            layouts,
            triggers,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }


}
