use crate::ast::*;
use crate::token::{Span, TokenKind};
use super::{Parser, ParserError};

impl Parser {
    // ----------------------------------------------------
    // PARSE PAGE, PAGE EXTENSION, MENU, REPORT & CUSTOM METADATA
    // ----------------------------------------------------
    pub(super) fn parse_page(&mut self) -> Result<PageDef, ParserError> {
        let start_tok = self.expect(TokenKind::Page)?;
        let (name, _) = self.expect_ident()?;
        let mut source_table = if self.peek_kind() == &TokenKind::For {
            self.advance();
            Some(self.expect_ident()?.0)
        } else {
            None
        };
        self.expect(TokenKind::OpenBrace)?;

        let mut page_type = "Card".to_string();
        let mut properties = Vec::new();
        let mut views = Vec::new();
        let mut controls = Vec::new();
        let mut actions = Vec::new();
        let mut triggers = Vec::new();
        let mut variables = Vec::new();
        let mut style = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if let Some(s) = self.peek_ident() {
                    if s == "layout" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                        self.advance();
                        self.expect(TokenKind::OpenBrace)?;
                        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                            let c_start = self.cursor;
                            let parsed = self.parse_page_control();
                            if let Some(ctrl) = self.recover_member(c_start, parsed)? {
                                controls.push(ctrl);
                            }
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
                            let a_start = self.cursor;
                            let parsed = self.parse_page_action();
                            if let Some(act) = self.recover_member(a_start, parsed)? {
                                actions.push(act);
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    } else if s == "views" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                        self.advance();
                        self.expect(TokenKind::OpenBrace)?;
                        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                            let v_start = self.cursor;
                            let parsed = self.parse_page_view();
                            if let Some(v) = self.recover_member(v_start, parsed)? {
                                views.push(v);
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    } else if s == "filters" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                        let (_, f_span) = self.expect_ident()?;
                        self.expect(TokenKind::OpenBrace)?;
                        let mut filter_items = Vec::new();
                        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                            if let Some(f_ident) = self.peek_ident() {
                                self.advance();
                                filter_items.push(Expr::Ident(f_ident));
                                if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma {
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
                        properties.push(Property {
                            name: "filters".to_string(),
                            value: Expr::ArrayLit(filter_items),
                            span: f_span,
                        });
                    } else if s == "triggers" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                        self.advance();
                        self.expect(TokenKind::OpenBrace)?;
                        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                            let t_start = self.cursor;
                            let parsed = self.parse_trigger();
                            if let Some(trg) = self.recover_member(t_start, parsed)? {
                                triggers.push(trg);
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    } else if matches!(s.as_str(), "variables" | "vars" | "var")
                        && self.peek_second_kind() == Some(&TokenKind::OpenBrace)
                    {
                        variables.extend(self.parse_page_variables()?);
                    } else if s == "style" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                        style = self.parse_property_block()?;
                    } else if s.starts_with("on")
                        && (self.peek_second_kind() == Some(&TokenKind::OpenParen)
                            || self.peek_second_kind() == Some(&TokenKind::OpenBrace))
                    {
                        triggers.push(self.parse_trigger()?);
                    } else if matches!(s.as_str(), "action" | "command")
                        && (self.peek_second_kind() == Some(&TokenKind::OpenParen)
                            || self.peek_second_kind() == Some(&TokenKind::OpenBrace))
                    {
                        actions.push(self.parse_page_action()?);
                    } else if self.peek_second_kind() == Some(&TokenKind::Assign)
                        || self.peek_second_kind() == Some(&TokenKind::Colon)
                    {
                        let prop = self.parse_property()?;
                        if matches!(prop.name.as_str(), "sourceTable" | "source_table" | "source") {
                            match &prop.value {
                                Expr::Ident(tbl) | Expr::StringLit(tbl) => {
                                    source_table = Some(tbl.clone());
                                }
                                Expr::MemberAccess { member, .. } => {
                                    source_table = Some(member.clone());
                                }
                                _ => {}
                            }
                        } else if matches!(prop.name.as_str(), "pageType" | "page_type" | "layout")
                            && let Expr::Ident(ref pt) | Expr::StringLit(ref pt) = prop.value
                        {
                            page_type = pt.clone();
                        }
                        properties.push(prop);
                    } else {
                        controls.push(self.parse_page_control()?);
                    }
                } else {
                    self.advance();
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(PageDef {
            name,
            annotations: Vec::new(),
            source_table,
            page_type,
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

    pub(super) fn parse_page_view(&mut self) -> Result<PageViewDef, ParserError> {
        let (first, start_span) = self.expect_ident()?;
        let name = if first == "view" && self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let n = match self.peek_kind().clone() {
                TokenKind::StringLit(s) => {
                    self.advance();
                    s
                }
                _ => self.expect_ident()?.0,
            };
            self.expect(TokenKind::CloseParen)?;
            n
        } else if first == "view" && matches!(self.peek_kind(), TokenKind::StringLit(_)) {
            if let TokenKind::StringLit(s) = self.advance().kind {
                s
            } else {
                first
            }
        } else if first == "view" && self.peek_ident_str().is_some() && self.peek_kind() != &TokenKind::OpenBrace {
            self.expect_ident()?.0
        } else {
            first
        };

        let mut properties = Vec::new();
        if self.peek_kind() == &TokenKind::OpenBrace {
            self.advance();
            while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                if let Some(s) = self.peek_ident() {
                    if self.peek_second_kind() == Some(&TokenKind::Assign)
                        || self.peek_second_kind() == Some(&TokenKind::Colon)
                    {
                        properties.push(self.parse_property()?);
                    } else if self.peek_second_kind() == Some(&TokenKind::Semicolon) {
                        let (_, sp) = self.expect_ident()?;
                        if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                        properties.push(Property {
                            name: s,
                            value: Expr::BoolLit(true),
                            span: sp,
                        });
                    } else {
                        self.advance();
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
        Ok(PageViewDef {
            name,
            properties,
            span: start_span,
        })
    }

    /// Parses `ident { key = value; flag; ... }` (used by `style` and `responsive` blocks).
    /// The leading identifier has not been consumed yet.
    pub(super) fn parse_property_block(&mut self) -> Result<Vec<Property>, ParserError> {
        self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;
        let mut properties = Vec::new();
        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let Some(s) = self.peek_ident() else {
                let tok = self.peek().clone();
                return Err(ParserError::UnexpectedToken {
                    expected: "property name".to_string(),
                    found: tok.kind,
                    line: tok.span.line as usize,
                    col: tok.span.column as usize,
                });
            };
            if self.peek_second_kind() == Some(&TokenKind::Assign) || self.peek_second_kind() == Some(&TokenKind::Colon) {
                properties.push(self.parse_property()?);
            } else {
                let (_, sp) = self.expect_ident()?;
                if self.peek_kind() == &TokenKind::Semicolon {
                    self.advance();
                }
                properties.push(Property {
                    name: s,
                    value: Expr::BoolLit(true),
                    span: sp,
                });
            }
        }
        self.expect(TokenKind::CloseBrace)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(properties)
    }

    /// Parses `link { documentNo = rec.no; lineType = "Item"; }` (part `subPageLink` / action `runPageLink`).
    /// Each entry becomes a property named `link.<targetField>`.
    pub(super) fn parse_link_block(&mut self) -> Result<Vec<Property>, ParserError> {
        Ok(self
            .parse_property_block()?
            .into_iter()
            .map(|p| Property {
                name: format!("link.{}", p.name),
                value: p.value,
                span: p.span,
            })
            .collect())
    }

    /// Parses `variables { password: String(128) { caption = "Password"; }; rememberMe: Boolean; }`.
    pub(super) fn parse_page_variables(&mut self) -> Result<Vec<PageVariableDef>, ParserError> {
        self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;
        let mut vars = Vec::new();
        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let (name, span) = self.expect_ident()?;
            self.expect(TokenKind::Colon)?;
            let field_type = self.parse_field_type()?;
            let mut properties = Vec::new();
            if self.peek_kind() == &TokenKind::OpenBrace {
                self.advance();
                while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                    properties.push(self.parse_property()?);
                }
                self.expect(TokenKind::CloseBrace)?;
            } else if self.peek_kind() == &TokenKind::Assign {
                // `rememberMe: Boolean = true;` shorthand for a default value.
                self.advance();
                let value = self.parse_expr()?;
                properties.push(Property {
                    name: "default".to_string(),
                    value,
                    span: span.clone(),
                });
            }
            if self.peek_kind() == &TokenKind::Semicolon {
                self.advance();
            }
            vars.push(PageVariableDef {
                name,
                field_type,
                properties,
                span,
            });
        }
        self.expect(TokenKind::CloseBrace)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(vars)
    }

    pub(super) fn parse_page_ext(&mut self) -> Result<PageExtDef, ParserError> {
        let start_tok = self.expect(TokenKind::PageExtension)?;
        let (name, _) = self.expect_ident()?;
        let target_page = if self.peek_kind() == &TokenKind::Extends || self.peek_kind() == &TokenKind::For {
            self.advance();
            self.expect_ident()?.0
        } else {
            name.clone()
        };
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut controls = Vec::new();
        let mut actions = Vec::new();
        let mut triggers = Vec::new();
        let mut variables = Vec::new();
        let mut style = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if let Some(s) = self.peek_ident() {
                    if s == "layout" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                        self.advance();
                        self.expect(TokenKind::OpenBrace)?;
                        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                            let c_start = self.cursor;
                            let parsed = self.parse_page_control();
                            if let Some(ctrl) = self.recover_member(c_start, parsed)? {
                                controls.push(ctrl);
                            }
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
                            let a_start = self.cursor;
                            let parsed = self.parse_page_action();
                            if let Some(act) = self.recover_member(a_start, parsed)? {
                                actions.push(act);
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    } else if matches!(s.as_str(), "variables" | "vars" | "var")
                        && self.peek_second_kind() == Some(&TokenKind::OpenBrace)
                    {
                        variables.extend(self.parse_page_variables()?);
                    } else if s == "style" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                        style = self.parse_property_block()?;
                    } else if s.starts_with("on")
                        && (self.peek_second_kind() == Some(&TokenKind::OpenParen)
                            || self.peek_second_kind() == Some(&TokenKind::OpenBrace))
                    {
                        triggers.push(self.parse_trigger()?);
                    } else if matches!(s.as_str(), "action" | "command")
                        && (self.peek_second_kind() == Some(&TokenKind::OpenParen)
                            || self.peek_second_kind() == Some(&TokenKind::OpenBrace))
                    {
                        actions.push(self.parse_page_action()?);
                    } else if self.peek_second_kind() == Some(&TokenKind::Assign)
                        || self.peek_second_kind() == Some(&TokenKind::Colon)
                    {
                        properties.push(self.parse_property()?);
                    } else {
                        controls.push(self.parse_page_control()?);
                    }
                } else {
                    self.advance();
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(PageExtDef {
            name,
            annotations: Vec::new(),
            target_page,
            properties,
            controls,
            actions,
            triggers,
            variables,
            style,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }

    pub(super) fn parse_page_control(&mut self) -> Result<PageControlDef, ParserError> {
        let (raw_kind, start_span) = self.expect_ident()?;
        let is_container_keyword = matches!(
            raw_kind.as_str(),
            "area"
                | "group"
                | "section"
                | "repeater"
                | "lines"
                | "part"
                | "factbox"
                | "tabs"
                | "tab"
                | "columns"
                | "column"
                | "card"
                | "step"
                | "steps"
                | "tile"
                | "tiles"
                | "region"
                | "regions"
                | "main"
                | "side"
                | "header"
                | "footer"
                | "content"
                | "split"
                | "grid"
                | "flex"
                | "bento"
                | "kanban"
                | "accordion"
                | "panel"
                | "drawer"
                | "modal"
                | "stepper"
                | "fixed"
                | "cuegroup"
                | "cue"
                | "headline"
                | "wizardstep"
                | "container"
                | "systempart"
                | "usercontrol"
                | "label"
                | "image"
                | "spacer"
                | "divider"
                | "action"
                | "button"
                | "cta"
                | "wrap"
                | "replace"
                | "addAfter"
                | "addBefore"
                | "addFirst"
                | "addLast"
                | "modify"
                | "moveAfter"
                | "moveBefore"
                | "moveFirst"
                | "moveLast"
                | "hide"
        );

        let mut kind = raw_kind.clone();
        let mut name = raw_kind.clone();
        let mut source_expr = None;
        let mut properties = Vec::new();

        if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
                if self.peek_ident_str().is_some()
                    && (self.peek_second_kind() == Some(&TokenKind::Assign)
                        || self.peek_second_kind() == Some(&TokenKind::Colon))
                {
                    // Named parameter in parens, e.g. cols = 4 or gap = 3
                    let prop = self.parse_property()?;
                    properties.push(prop);
                    if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                    continue;
                }

                // Positional target name or expression
                let first = match self.peek_kind().clone() {
                    TokenKind::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => self.expect_ident()?.0,
                };
                name = first.clone();
                if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma {
                    self.advance();
                    // Could be second positional (source_expr) or start of named properties
                    if self.peek_ident_str().is_some()
                        && (self.peek_second_kind() == Some(&TokenKind::Assign)
                            || self.peek_second_kind() == Some(&TokenKind::Colon))
                    {
                        continue;
                    }
                    if self.peek_kind() != &TokenKind::CloseParen {
                        let second = match self.peek_kind().clone() {
                            TokenKind::StringLit(s) => {
                                self.advance();
                                s
                            }
                            _ => self.expect_ident()?.0,
                        };
                        source_expr = Some(second);
                        if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    }
                } else if kind == "field" {
                    source_expr = Some(first);
                }
            }
            self.expect(TokenKind::CloseParen)?;
        } else if is_container_keyword {
            if let TokenKind::StringLit(label) = self.peek_kind().clone() {
                let sp = self.advance().span;
                name = label.clone();
                properties.push(Property {
                    name: "caption".to_string(),
                    value: Expr::StringLit(label),
                    span: sp,
                });
            } else if self.peek_ident_str().is_some()
                && self.peek_kind() != &TokenKind::OpenBrace
                && self.peek_kind() != &TokenKind::Semicolon
            {
                let (lbl, _) = self.expect_ident()?;
                name = lbl;
            }
        } else if raw_kind != "field" {
            // Compact delta-only field: `fieldName;` or `fieldName { readonly; label: "..."; }`
            kind = "field".to_string();
            name = raw_kind.clone();
            source_expr = Some(raw_kind);
        }

        let mut children = Vec::new();
        let mut triggers = Vec::new();
        let mut style = Vec::new();
        let mut responsive = Vec::new();

        if self.peek_kind() == &TokenKind::OpenBrace {
            self.advance();
            let is_field_like = matches!(kind.as_str(), "field" | "modify" | "tile" | "cue" | "part" | "factbox");
            while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                let c_start = self.cursor;
                let res = (|| -> Result<(), ParserError> {
                    if let Some(s) = self.peek_ident() {
                        if s == "style" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                            style = self.parse_property_block()?;
                        } else if s == "responsive" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                            responsive = self.parse_property_block()?;
                        } else if matches!(s.as_str(), "link" | "subPageLink")
                            && self.peek_second_kind() == Some(&TokenKind::OpenBrace)
                        {
                            properties.extend(self.parse_link_block()?);
                        } else if s.starts_with("on")
                            && (self.peek_second_kind() == Some(&TokenKind::OpenParen)
                                || self.peek_second_kind() == Some(&TokenKind::OpenBrace))
                        {
                            triggers.push(self.parse_trigger()?);
                        } else if self.peek_second_kind() == Some(&TokenKind::Assign)
                            || self.peek_second_kind() == Some(&TokenKind::Colon)
                        {
                            properties.push(self.parse_property()?);
                        } else if self.peek_second_kind() == Some(&TokenKind::Semicolon)
                            && (is_field_like
                                || matches!(
                                    s.as_str(),
                                    "readonly"
                                        | "required"
                                        | "hidden"
                                        | "promoted"
                                        | "multiline"
                                        | "drillDown"
                                        | "editable"
                                        | "visible"
                                ))
                        {
                            let (_, sp) = self.expect_ident()?;
                            if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                                self.advance();
                            }
                            properties.push(Property {
                                name: s,
                                value: Expr::BoolLit(true),
                                span: sp,
                            });
                        } else {
                            children.push(self.parse_page_control()?);
                        }
                    } else {
                        self.advance();
                    }
                    Ok(())
                })();
                self.recover_member(c_start, res)?;
            }
            self.expect(TokenKind::CloseBrace)?;
        }
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }

        Ok(PageControlDef {
            kind,
            name,
            source_expr,
            properties,
            children,
            triggers,
            style,
            responsive,
            span: start_span,
        })
    }

    pub(super) fn is_page_action_entry(&self, s: &str) -> bool {
        let keyword = matches!(
            s,
            "action"
                | "command"
                | "area"
                | "group"
                | "actionref"
                | "separator"
                | "addFirst"
                | "addLast"
                | "addBefore"
                | "addAfter"
                | "modify"
                | "hide"
                | "moveBefore"
                | "moveAfter"
        );
        keyword
            && matches!(
                self.peek_second_kind(),
                Some(TokenKind::OpenParen) | Some(TokenKind::OpenBrace) | Some(TokenKind::Semicolon)
            )
    }

    pub(super) fn parse_page_action(&mut self) -> Result<PageActionDef, ParserError> {
        let (first_ident, start_span) = self.expect_ident()?;
        let kind = match first_ident.as_str() {
            "action" | "command" => "action".to_string(),
            "area" | "group" | "actionref" | "separator" | "addFirst" | "addLast" | "addBefore" | "addAfter"
            | "modify" | "hide" | "moveBefore" | "moveAfter" => first_ident.clone(),
            // Legacy compact form: `Post { ... }` declares an action named `Post`.
            _ => "action".to_string(),
        };
        let mut name = if kind == "action" && !matches!(first_ident.as_str(), "action" | "command") {
            first_ident.clone()
        } else if kind == "action" {
            "Action".to_string()
        } else {
            first_ident.clone()
        };
        let mut target = None;
        if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            if self.peek_kind() != &TokenKind::CloseParen {
                name = match self.peek_kind().clone() {
                    TokenKind::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => self.expect_ident()?.0,
                };
                if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma {
                    self.advance();
                    target = Some(match self.peek_kind().clone() {
                        TokenKind::StringLit(s) => {
                            self.advance();
                            s
                        }
                        _ => self.expect_ident()?.0,
                    });
                }
            }
            self.expect(TokenKind::CloseParen)?;
        } else if kind == "action" && matches!(first_ident.as_str(), "action" | "command") {
            if let TokenKind::StringLit(s) = self.peek_kind().clone() {
                self.advance();
                name = s;
            } else if self.peek_ident_str().is_some()
                && self.peek_kind() != &TokenKind::OpenBrace
                && self.peek_kind() != &TokenKind::Semicolon
            {
                name = self.expect_ident()?.0;
            }
        }

        let mut properties = Vec::new();
        let mut on_action = None;
        let mut children = Vec::new();
        let mut style = Vec::new();

        if self.peek_kind() == &TokenKind::OpenBrace {
            self.advance();
            while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                let a_start = self.cursor;
                let res = (|| -> Result<(), ParserError> {
                    if let Some(s) = self.peek_ident() {
                        if (s == "onAction" || s == "onClick" || s == "run")
                            && (self.peek_second_kind() == Some(&TokenKind::OpenParen)
                                || self.peek_second_kind() == Some(&TokenKind::OpenBrace))
                        {
                            self.advance();
                            if self.peek_kind() == &TokenKind::OpenParen {
                                self.advance();
                                while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
                                    self.advance();
                                }
                                self.expect(TokenKind::CloseParen)?;
                            }
                            on_action = Some(self.parse_block()?);
                        } else if s == "style" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                            style = self.parse_property_block()?;
                        } else if matches!(s.as_str(), "link" | "runPageLink")
                            && self.peek_second_kind() == Some(&TokenKind::OpenBrace)
                        {
                            properties.extend(self.parse_link_block()?);
                        } else if self.is_page_action_entry(&s) {
                            children.push(self.parse_page_action()?);
                        } else if self.peek_second_kind() == Some(&TokenKind::Assign)
                            || self.peek_second_kind() == Some(&TokenKind::Colon)
                        {
                            properties.push(self.parse_property()?);
                        } else if self.peek_second_kind() == Some(&TokenKind::Semicolon) {
                            let (_, sp) = self.expect_ident()?;
                            if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                                self.advance();
                            }
                            properties.push(Property {
                                name: s,
                                value: Expr::BoolLit(true),
                                span: sp,
                            });
                        } else if kind != "action" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                            // Compact action inside an area/group: `Post { caption = "Post"; }`.
                            children.push(self.parse_page_action()?);
                        } else {
                            let tok = self.peek().clone();
                            return Err(ParserError::UnexpectedToken {
                                expected: "action, group, property or onAction block".to_string(),
                                found: tok.kind,
                                line: tok.span.line as usize,
                                col: tok.span.column as usize,
                            });
                        }
                    } else {
                        let tok = self.peek().clone();
                        return Err(ParserError::UnexpectedToken {
                            expected: "action, group, property or onAction block".to_string(),
                            found: tok.kind,
                            line: tok.span.line as usize,
                            col: tok.span.column as usize,
                        });
                    }
                    Ok(())
                })();
                self.recover_member(a_start, res)?;
            }
            self.expect(TokenKind::CloseBrace)?;
        }
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }

        Ok(PageActionDef {
            kind,
            name,
            target,
            properties,
            on_action,
            children,
            style,
            span: start_span,
        })
    }

    pub(super) fn parse_menu(&mut self) -> Result<MenuDef, ParserError> {
        let (_, start_span) = self.expect_ident()?; // "menu"
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut items = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if self.peek_ident_str().is_some() {
                if self.peek_second_kind() == Some(&TokenKind::Assign)
                    || self.peek_second_kind() == Some(&TokenKind::Colon)
                {
                    properties.push(self.parse_property()?);
                } else {
                    items.push(self.parse_menu_item()?);
                }
            } else {
                self.advance();
            }
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(MenuDef {
            name,
            annotations: Vec::new(),
            properties,
            items,
            span: Span::new(start_span.start, end_tok.span.end, start_span.line, start_span.column),
        })
    }

    pub(super) fn parse_menu_item(&mut self) -> Result<MenuItemDef, ParserError> {
        let (first, start_span) = self.expect_ident()?;
        let mut name = first.clone();
        let mut properties = Vec::new();

        if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            if self.peek_kind() != &TokenKind::CloseParen {
                name = match self.peek_kind().clone() {
                    TokenKind::StringLit(s) => {
                        self.advance();
                        s
                    }
                    _ => self.expect_ident()?.0,
                };
            }
            self.expect(TokenKind::CloseParen)?;
        } else if matches!(first.as_str(), "group" | "item" | "section") {
            if let TokenKind::StringLit(s) = self.peek_kind().clone() {
                let sp = self.advance().span;
                name = s.clone();
                properties.push(Property {
                    name: "label".to_string(),
                    value: Expr::StringLit(s),
                    span: sp,
                });
            } else if self.peek_ident_str().is_some()
                && self.peek_kind() != &TokenKind::OpenBrace
                && self.peek_kind() != &TokenKind::Semicolon
            {
                name = self.expect_ident()?.0;
            }
        }

        let mut items = Vec::new();
        if self.peek_kind() == &TokenKind::OpenBrace {
            self.advance();
            while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                if self.peek_ident_str().is_some() {
                    if self.peek_second_kind() == Some(&TokenKind::Assign)
                        || self.peek_second_kind() == Some(&TokenKind::Colon)
                    {
                        properties.push(self.parse_property()?);
                    } else {
                        items.push(self.parse_menu_item()?);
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

        Ok(MenuItemDef {
            name,
            properties,
            items,
            span: start_span,
        })
    }


}
