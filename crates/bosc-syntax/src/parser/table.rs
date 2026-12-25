use crate::ast::*;
use crate::token::{Span, TokenKind};
use super::{Parser, ParserError};

impl Parser {
    // ----------------------------------------------------
    // PARSE TABLE
    // ----------------------------------------------------
    pub(super) fn parse_field_group(&mut self) -> Result<FieldGroupDef, ParserError> {
        let (_, fg_span) = self.expect_ident()?;
        let group_name = if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let (gn, _) = self.expect_ident()?;
            if self.peek_kind() == &TokenKind::Semicolon || self.peek_kind() == &TokenKind::Comma {
                self.advance();
            }
            gn
        } else {
            let (gn, _) = self.expect_ident()?;
            self.expect(TokenKind::OpenParen)?;
            gn
        };
        let mut fg_fields = Vec::new();
        while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
            let (f_name, _) = self.expect_ident()?;
            fg_fields.push(f_name);
            if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                self.advance();
            }
        }
        let end_tok = self.expect(TokenKind::CloseParen)?;
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(FieldGroupDef {
            name: group_name,
            fields: fg_fields,
            span: Span::new(fg_span.start, end_tok.span.end, fg_span.line, fg_span.column),
        })
    }

    pub(super) fn parse_table(&mut self) -> Result<TableDef, ParserError> {
        let start_tok = self.expect(TokenKind::Table)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut fields = Vec::new();
        let mut primary_key = Vec::new();
        let mut keys = Vec::new();
        let mut field_groups = Vec::new();
        let mut triggers = Vec::new();

        let err_before = self.recovered_errors.len();
        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if self.recovering
                && self.recovered_errors.len() > err_before
                && Self::is_unambiguous_top_level_keyword(self.peek_kind())
            {
                break;
            }
            let member_start = self.cursor;
            if let Err(err) = self.parse_table_member(
                &mut properties,
                &mut fields,
                &mut primary_key,
                &mut keys,
                &mut field_groups,
                &mut triggers,
            ) {
                if self.recovering {
                    self.recovered_errors.push(err);
                    self.synchronize_in_block(member_start);
                } else {
                    return Err(err);
                }
            }
        }

        let end_tok = self.expect(TokenKind::CloseBrace)?;
        let salvaged_any = !properties.is_empty()
            || !fields.is_empty()
            || !primary_key.is_empty()
            || !keys.is_empty()
            || !field_groups.is_empty()
            || !triggers.is_empty();
        if self.recovering && !salvaged_any && self.recovered_errors.len() > err_before {
            let first_err = self.recovered_errors.remove(err_before);
            return Err(first_err);
        }
        Ok(TableDef {
            name,
            annotations: Vec::new(),
            properties,
            fields,
            primary_key,
            keys,
            field_groups,
            triggers,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }

    fn parse_secondary_key(&mut self, mut unique: bool) -> Result<KeyDef, ParserError> {
        let key_span = self.expect(TokenKind::Key)?.span;
        let name = if self.peek_kind() != &TokenKind::OpenParen {
            Some(self.expect_ident()?.0)
        } else {
            None
        };
        self.expect(TokenKind::OpenParen)?;
        let mut key_cols = Vec::new();
        while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
            let (k_col, _) = self.expect_ident()?;
            key_cols.push(k_col);
            if self.peek_kind() == &TokenKind::Comma {
                self.advance();
            }
        }
        self.expect(TokenKind::CloseParen)?;
        if self.peek_ident_str() == Some("unique") {
            self.advance();
            unique = true;
        }
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(KeyDef {
            name,
            fields: key_cols,
            unique,
            span: key_span,
        })
    }

    fn parse_table_member(
        &mut self,
        properties: &mut Vec<Property>,
        fields: &mut Vec<FieldDef>,
        primary_key: &mut Vec<String>,
        keys: &mut Vec<KeyDef>,
        field_groups: &mut Vec<FieldGroupDef>,
        triggers: &mut Vec<TriggerDef>,
    ) -> Result<(), ParserError> {
        match self.peek_kind() {
            TokenKind::PrimaryKey => {
                self.advance();
                self.expect(TokenKind::OpenParen)?;
                while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
                    let (pk_col, _) = self.expect_ident()?;
                    primary_key.push(pk_col);
                    if self.peek_kind() == &TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::CloseParen)?;
                self.expect(TokenKind::Semicolon)?;
            }
            TokenKind::Key => {
                keys.push(self.parse_secondary_key(false)?);
            }
            _ => {
                let Some(s) = self.peek_ident_str() else {
                    return Err(ParserError::UnexpectedToken {
                        expected: "field, property, key, fieldgroup, or trigger".to_string(),
                        found: self.peek_kind().clone(),
                        line: self.peek().span.line as usize,
                        col: self.peek().span.column as usize,
                    });
                };
                if s == "unique" && self.peek_second_kind() == Some(&TokenKind::Key) {
                    self.advance();
                    keys.push(self.parse_secondary_key(true)?);
                } else if s == "fieldgroup"
                    && self.peek_second_kind() != Some(&TokenKind::Colon)
                    && self.peek_second_kind() != Some(&TokenKind::Assign)
                {
                    field_groups.push(self.parse_field_group()?);
                } else if s == "fieldgroups" && self.peek_second_kind() == Some(&TokenKind::OpenBrace) {
                    self.advance();
                    self.expect(TokenKind::OpenBrace)?;
                    while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                        if self.peek_ident_str() == Some("fieldgroup") {
                            field_groups.push(self.parse_field_group()?);
                            continue;
                        }
                        self.advance();
                    }
                    self.expect(TokenKind::CloseBrace)?;
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                } else if (s.starts_with("on") || s.starts_with("before") || s.starts_with("after"))
                    && self.peek_second_kind() == Some(&TokenKind::OpenParen)
                {
                    // Trigger
                    triggers.push(self.parse_trigger()?);
                } else {
                    let is_table_prop = matches!(
                        s,
                        "tableType"
                            | "table_type"
                            | "extensible"
                            | "dataPerCompany"
                            | "data_per_company"
                            | "dataClassification"
                            | "data_classification"
                            | "auditTrail"
                            | "audit_trail"
                            | "ledger"
                    );
                    if self.peek_second_kind() == Some(&TokenKind::Assign)
                        || (is_table_prop && self.peek_second_kind() == Some(&TokenKind::Colon))
                    {
                        properties.push(self.parse_property()?);
                    } else if self.peek_second_kind() == Some(&TokenKind::Colon) {
                        fields.push(self.parse_field()?);
                    } else {
                        return Err(ParserError::UnexpectedToken {
                            expected: "= for property or : for field".to_string(),
                            found: self.peek_kind().clone(),
                            line: self.peek().span.line as usize,
                            col: self.peek().span.column as usize,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn peek_second_kind(&self) -> Option<&TokenKind> {
        self.tokens.get(self.cursor + 1).map(|t| &t.kind)
    }

    pub(super) fn parse_table_ext(&mut self) -> Result<TableExtDef, ParserError> {
        let start_tok = self.expect(TokenKind::TableExtension)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::Extends)?;
        let (target_table, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut fields = Vec::new();
        let mut keys = Vec::new();
        let mut triggers = Vec::new();
        let err_before = self.recovered_errors.len();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if self.recovering
                && self.recovered_errors.len() > err_before
                && Self::is_unambiguous_top_level_keyword(self.peek_kind())
            {
                break;
            }
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                match self.peek_kind() {
                    TokenKind::Key => {
                        keys.push(self.parse_secondary_key(false)?);
                    }
                    _ if self.peek_ident_str().is_some() => {
                        let Some(s) = self.peek_ident() else {
                            return Ok(());
                        };
                        if s == "unique" && self.peek_second_kind() == Some(&TokenKind::Key) {
                            self.advance();
                            keys.push(self.parse_secondary_key(true)?);
                        } else if s.starts_with("on") && self.peek_second_kind() == Some(&TokenKind::OpenParen) {
                            triggers.push(self.parse_trigger()?);
                        } else {
                            fields.push(self.parse_field()?);
                        }
                    }
                    _ => {
                        return Err(ParserError::UnexpectedToken {
                            expected: "field, key, or trigger in table extension".to_string(),
                            found: self.peek_kind().clone(),
                            line: self.peek().span.line as usize,
                            col: self.peek().span.column as usize,
                        });
                    }
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }

        let end_tok = self.expect(TokenKind::CloseBrace)?;
        Ok(TableExtDef {
            name,
            annotations: Vec::new(),
            target_table,
            fields,
            keys,
            triggers,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }

    // ----------------------------------------------------
    // PARSE TABLE LOGIC & TABLE LOGIC EXTENSION
    // ----------------------------------------------------
    pub(super) fn parse_table_logic(&mut self) -> Result<TableLogicDef, ParserError> {
        let start_tok = self.expect(TokenKind::TableLogic)?;
        let (name, _) = self.expect_ident()?;
        let target_table = if self.peek_kind() == &TokenKind::For {
            self.advance();
            let (target, _) = self.expect_ident()?;
            target
        } else {
            name.clone()
        };
        self.expect(TokenKind::OpenBrace)?;

        let mut field_validations = Vec::new();
        let mut triggers = Vec::new();
        let mut methods = Vec::new();
        let err_before = self.recovered_errors.len();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if self.recovering
                && self.recovered_errors.len() > err_before
                && Self::is_unambiguous_top_level_keyword(self.peek_kind())
            {
                break;
            }
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if let TokenKind::Ident(s) = self.peek_kind().clone() {
                    if s == "validate" {
                        self.advance();
                        let (field_name, val_span, param_name, old_param_name) = if self.peek_kind() == &TokenKind::OpenParen {
                            self.advance();
                            let (f_name, f_span) = self.expect_ident()?;
                            let (p_name, o_name) = if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                                let (p, _) = self.expect_ident()?;
                                let o = if self.peek_kind() == &TokenKind::Comma {
                                    self.advance();
                                    Some(self.expect_ident()?.0)
                                } else {
                                    None
                                };
                                (p, o)
                            } else {
                                ("rec".to_string(), None)
                            };
                            self.expect(TokenKind::CloseParen)?;
                            (f_name, f_span, p_name, o_name)
                        } else {
                            let (f_name, f_span) = self.expect_ident()?;
                            self.expect(TokenKind::OpenParen)?;
                            let (param, _) = self.expect_ident()?;
                            if self.peek_kind() == &TokenKind::Colon {
                                self.advance();
                                self.parse_type_annotation_str()?;
                            }
                            let old_param = if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                                let (old_p, _) = self.expect_ident()?;
                                if self.peek_kind() == &TokenKind::Colon {
                                    self.advance();
                                    self.parse_type_annotation_str()?;
                                }
                                Some(old_p)
                            } else {
                                None
                            };
                            self.expect(TokenKind::CloseParen)?;
                            (f_name, f_span, param, old_param)
                        };
                        let body = self.parse_block()?;
                        field_validations.push(FieldValidationDef {
                            field_name,
                            param_name,
                            old_param_name,
                            body,
                            span: val_span,
                        });
                        return Ok(());
                    }
                }

                if self.peek_kind() == &TokenKind::Public
                    || self.peek_kind() == &TokenKind::Private
                    || self.peek_kind() == &TokenKind::Static
                    || self.peek_kind() == &TokenKind::Function
                {
                    let method = self.parse_method(Vec::new())?;
                    methods.push(method);
                } else if let TokenKind::Ident(s) = self.peek_kind().clone() {
                    if s == "async" {
                        let method = self.parse_method(Vec::new())?;
                        methods.push(method);
                    } else if s.starts_with("on") || s.starts_with("before") || s.starts_with("after") {
                        triggers.push(self.parse_trigger()?);
                    } else if self.peek_second_kind() == Some(&TokenKind::OpenParen) {
                        let method = self.parse_method(Vec::new())?;
                        methods.push(method);
                    } else {
                        self.advance();
                    }
                } else {
                    self.advance();
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }

        let end_tok = self.expect(TokenKind::CloseBrace)?;
        Ok(TableLogicDef {
            name,
            annotations: Vec::new(),
            target_table,
            field_validations,
            triggers,
            methods,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }

    pub(super) fn parse_table_logic_ext(&mut self) -> Result<TableLogicExtDef, ParserError> {
        let start_tok = self.expect(TokenKind::TableLogicExtension)?;
        let (name, _) = self.expect_ident()?;
        if self.peek_kind() == &TokenKind::Extends {
            self.advance();
        } else {
            self.expect(TokenKind::For)?;
        }
        let (target_table, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut field_validations = Vec::new();
        let mut triggers = Vec::new();
        let mut methods = Vec::new();
        let err_before = self.recovered_errors.len();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            if self.recovering
                && self.recovered_errors.len() > err_before
                && Self::is_unambiguous_top_level_keyword(self.peek_kind())
            {
                break;
            }
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if let TokenKind::Ident(s) = self.peek_kind().clone() {
                    if s == "validate" {
                        self.advance();
                        let (field_name, val_span, param_name, old_param_name) = if self.peek_kind() == &TokenKind::OpenParen {
                            self.advance();
                            let (f_name, f_span) = self.expect_ident()?;
                            let (p_name, o_name) = if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                                let (p, _) = self.expect_ident()?;
                                let o = if self.peek_kind() == &TokenKind::Comma {
                                    self.advance();
                                    Some(self.expect_ident()?.0)
                                } else {
                                    None
                                };
                                (p, o)
                            } else {
                                ("rec".to_string(), None)
                            };
                            self.expect(TokenKind::CloseParen)?;
                            (f_name, f_span, p_name, o_name)
                        } else {
                            let (f_name, f_span) = self.expect_ident()?;
                            self.expect(TokenKind::OpenParen)?;
                            let (param, _) = self.expect_ident()?;
                            if self.peek_kind() == &TokenKind::Colon {
                                self.advance();
                                self.parse_type_annotation_str()?;
                            }
                            let old_param = if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                                let (old_p, _) = self.expect_ident()?;
                                if self.peek_kind() == &TokenKind::Colon {
                                    self.advance();
                                    self.parse_type_annotation_str()?;
                                }
                                Some(old_p)
                            } else {
                                None
                            };
                            self.expect(TokenKind::CloseParen)?;
                            (f_name, f_span, param, old_param)
                        };
                        let body = self.parse_block()?;
                        field_validations.push(FieldValidationDef {
                            field_name,
                            param_name,
                            old_param_name,
                            body,
                            span: val_span,
                        });
                        return Ok(());
                    }
                }

                if self.peek_kind() == &TokenKind::Public
                    || self.peek_kind() == &TokenKind::Private
                    || self.peek_kind() == &TokenKind::Static
                    || self.peek_kind() == &TokenKind::Function
                {
                    let method = self.parse_method(Vec::new())?;
                    methods.push(method);
                } else if let TokenKind::Ident(s) = self.peek_kind().clone() {
                    if s == "async" {
                        let method = self.parse_method(Vec::new())?;
                        methods.push(method);
                    } else if s.starts_with("on") || s.starts_with("before") || s.starts_with("after") {
                        triggers.push(self.parse_trigger()?);
                    } else if self.peek_second_kind() == Some(&TokenKind::OpenParen) {
                        let method = self.parse_method(Vec::new())?;
                        methods.push(method);
                    } else {
                        self.advance();
                    }
                } else {
                    self.advance();
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }

        let end_tok = self.expect(TokenKind::CloseBrace)?;
        Ok(TableLogicExtDef {
            name,
            annotations: Vec::new(),
            target_table,
            field_validations,
            triggers,
            methods,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }

    pub(super) fn parse_property(&mut self) -> Result<Property, ParserError> {
        let (name, start_span) = self.expect_ident()?;
        if self.peek_kind() == &TokenKind::Colon {
            self.advance();
        } else {
            self.expect(TokenKind::Assign)?;
        }
        let mut value = self.parse_expr()?;
        if matches!(self.peek_kind(), TokenKind::Ident(s) if s.eq_ignore_ascii_case("asc") || s.eq_ignore_ascii_case("desc")) {
            let dir = match &self.advance().kind {
                TokenKind::Ident(s) if s.eq_ignore_ascii_case("asc") => "asc",
                _ => "desc",
            };
            let base = match &value {
                Expr::Ident(s) | Expr::StringLit(s) => s.clone(),
                Expr::MemberAccess { object, member } => match &**object {
                    Expr::Ident(o) => format!("{}.{}", o, member),
                    _ => member.clone(),
                },
                _ => String::new(),
            };
            value = Expr::StringLit(format!("{} {}", base, dir));
        }
        if self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        Ok(Property {
            name,
            value,
            span: start_span,
        })
    }

    pub(super) fn parse_field(&mut self) -> Result<FieldDef, ParserError> {
        let (name, start_span) = self.expect_ident()?;
        self.expect(TokenKind::Colon)?;
        let field_type = self.parse_field_type()?;

        let mut properties = Vec::new();
        let mut computed = None;
        let mut relation = None;
        let mut validate_block = None;

        // Parse punctuation modifiers: `!` (notNull), `*` (unique)
        while matches!(self.peek_kind(), TokenKind::Not | TokenKind::Star) {
            match self.peek_kind() {
                TokenKind::Not => {
                    let sp = self.advance().span;
                    properties.push(Property {
                        name: "notNull".to_string(),
                        value: Expr::BoolLit(true),
                        span: sp,
                    });
                }
                TokenKind::Star => {
                    let sp = self.advance().span;
                    properties.push(Property {
                        name: "unique".to_string(),
                        value: Expr::BoolLit(true),
                        span: sp,
                    });
                }
                _ => break,
            }
        }

        // Parse optional inline modifiers before `{`, `=`, or `;` (e.g. `notNull`, `unique`, `default("x")`, `flowField(...)`)
        loop {
            match self.peek_kind().clone() {
                TokenKind::Computed => {
                    self.advance();
                    if self.peek_kind() == &TokenKind::OpenParen {
                        self.advance();
                        computed = Some(self.parse_computed_formula()?);
                        self.expect(TokenKind::CloseParen)?;
                    } else if self.peek_kind() == &TokenKind::Assign || self.peek_kind() == &TokenKind::Colon {
                        self.advance();
                        computed = Some(self.parse_computed_formula()?);
                    }
                }
                TokenKind::Ident(mod_name) => {
                    match mod_name.as_str() {
                        "notNull" | "not_null" => {
                            let sp = self.advance().span;
                            properties.push(Property {
                                name: "notNull".to_string(),
                                value: Expr::BoolLit(true),
                                span: sp,
                            });
                        }
                        "unique" => {
                            let sp = self.advance().span;
                            properties.push(Property {
                                name: "unique".to_string(),
                                value: Expr::BoolLit(true),
                                span: sp,
                            });
                        }
                        "relation" => {
                            self.advance();
                            relation = Some(self.parse_table_relation()?);
                        }
                        "default" | "caption" | "editable" | "visible" | "check" | "formula" | "dataClassification" | "data_classification" => {
                            let sp = self.advance().span;
                            let val = if self.peek_kind() == &TokenKind::OpenParen {
                                self.advance();
                                let v = self.parse_expr()?;
                                self.expect(TokenKind::CloseParen)?;
                                v
                            } else if self.peek_kind() == &TokenKind::Assign || self.peek_kind() == &TokenKind::Colon {
                                self.advance();
                                self.parse_expr()?
                            } else {
                                Expr::BoolLit(true)
                            };
                            properties.push(Property {
                                name: mod_name,
                                value: val,
                                span: sp,
                            });
                        }
                        "flowField" | "flow_field" | "computed" => {
                            self.advance();
                            if self.peek_kind() == &TokenKind::OpenParen {
                                self.advance();
                                computed = Some(self.parse_computed_formula()?);
                                self.expect(TokenKind::CloseParen)?;
                            } else if self.peek_kind() == &TokenKind::Assign || self.peek_kind() == &TokenKind::Colon {
                                self.advance();
                                computed = Some(self.parse_computed_formula()?);
                            }
                        }
                        _ => break,
                    }
                }
                _ => break,
            }
        }

        // Check if field has body block or default assignment
        if self.peek_kind() == &TokenKind::Assign {
            self.advance();
            let is_computed_call = if let TokenKind::Ident(fn_name) = self.peek_kind() {
                matches!(
                    fn_name.to_lowercase().as_str(),
                    "sum" | "avg" | "average" | "count" | "min" | "max" | "lookup" | "exist"
                )
            } else {
                false
            };
            if is_computed_call {
                computed = Some(self.parse_computed_formula()?);
            } else {
                let default_val = self.parse_expr()?;
                properties.push(Property {
                    name: "default".to_string(),
                    value: default_val,
                    span: start_span.clone(),
                });
            }
            // Parse optional trailing caption string literal after default: = false "Blocked";
            if let TokenKind::StringLit(caption) = self.peek_kind().clone() {
                let sp = self.advance().span;
                properties.push(Property {
                    name: "caption".to_string(),
                    value: Expr::StringLit(caption),
                    span: sp,
                });
            }
            if self.peek_kind() == &TokenKind::Semicolon {
                self.advance();
            }
        } else if self.peek_kind() == &TokenKind::OpenBrace {
            self.advance();
            while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
                if self.peek_kind() == &TokenKind::Computed {
                    self.advance();
                    if self.peek_kind() == &TokenKind::Colon {
                        self.advance();
                    } else {
                        self.expect(TokenKind::Assign)?;
                    }
                    computed = Some(self.parse_computed_formula()?);
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                } else if let TokenKind::Ident(prop_name) = self.peek_kind().clone() {
                    if prop_name == "computed" || prop_name == "flowField" {
                        self.advance();
                        if self.peek_kind() == &TokenKind::OpenParen {
                            self.advance();
                            computed = Some(self.parse_computed_formula()?);
                            self.expect(TokenKind::CloseParen)?;
                        } else {
                            if self.peek_kind() == &TokenKind::Colon {
                                self.advance();
                            } else {
                                self.expect(TokenKind::Assign)?;
                            }
                            computed = Some(self.parse_computed_formula()?);
                        }
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    } else if prop_name == "validate" {
                        if self.peek_second_kind() == Some(&TokenKind::Colon) || self.peek_second_kind() == Some(&TokenKind::Assign) {
                            properties.push(self.parse_property()?);
                        } else {
                            self.advance();
                            self.expect(TokenKind::OpenParen)?;
                            let _param = self.expect_ident()?;
                            self.expect(TokenKind::CloseParen)?;
                            validate_block = Some(self.parse_block()?);
                        }
                    } else if prop_name == "relation" {
                        self.advance();
                        relation = Some(self.parse_table_relation()?);
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    } else {
                        properties.push(self.parse_property()?);
                    }
                } else if self.peek_kind() == &TokenKind::Relation {
                    self.advance();
                    relation = Some(self.parse_table_relation()?);
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }
                } else {
                    return Err(ParserError::UnexpectedToken {
                        expected: "field property".to_string(),
                        found: self.peek_kind().clone(),
                        line: self.peek().span.line as usize,
                        col: self.peek().span.column as usize,
                    });
                }
            }
            self.expect(TokenKind::CloseBrace)?;
            if self.peek_kind() == &TokenKind::Semicolon {
                self.advance();
            }
        } else {
            // Check for optional trailing caption string literal e.g. `code: Code!* "Dimension Code";`
            if let TokenKind::StringLit(caption) = self.peek_kind().clone() {
                let sp = self.advance().span;
                properties.push(Property {
                    name: "caption".to_string(),
                    value: Expr::StringLit(caption),
                    span: sp,
                });
            }
            self.expect(TokenKind::Semicolon)?;
        }

        Ok(FieldDef {
            name,
            field_type,
            properties,
            computed,
            relation,
            validate_block,
            span: start_span,
        })
    }

    pub(super) fn parse_field_type(&mut self) -> Result<FieldType, ParserError> {
        if self.peek_kind() == &TokenKind::FlowFilter {
            self.advance();
            self.expect(TokenKind::Lt)?;
            let (inner_type, _) = self.expect_ident()?;
            self.expect(TokenKind::Gt)?;
            return Ok(FieldType::FlowFilter(inner_type));
        }

        let (type_name, _) = self.expect_ident()?;
        match type_name.as_str() {
            "UUID" | "Guid" => Ok(FieldType::UUID),
            "Id" => Ok(FieldType::Id),
            "String" | "Varchar" => {
                let length = if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    let len = match self.advance().kind {
                        TokenKind::IntLit(n) => Some(n as usize),
                        _ => None,
                    };
                    self.expect(TokenKind::CloseParen)?;
                    len
                } else {
                    None
                };
                Ok(FieldType::String(length))
            }
            "Code" => {
                let length = if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    let len = match self.advance().kind {
                        TokenKind::IntLit(n) => Some(n as usize),
                        _ => None,
                    };
                    self.expect(TokenKind::CloseParen)?;
                    len
                } else {
                    None
                };
                Ok(FieldType::Code(length))
            }
            "Name" => {
                let length = if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    let len = match self.advance().kind {
                        TokenKind::IntLit(n) => Some(n as usize),
                        _ => None,
                    };
                    self.expect(TokenKind::CloseParen)?;
                    len
                } else {
                    None
                };
                Ok(FieldType::Name(length))
            }
            "Description" => {
                let length = if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    let len = match self.advance().kind {
                        TokenKind::IntLit(n) => Some(n as usize),
                        _ => None,
                    };
                    self.expect(TokenKind::CloseParen)?;
                    len
                } else {
                    None
                };
                Ok(FieldType::Description(length))
            }
            "Text" => Ok(FieldType::String(None)),
            "Integer" | "Int" => {
                if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    if let TokenKind::IntLit(min) = self.advance().kind {
                        if self.peek_kind() == &TokenKind::DotDot {
                            self.advance();
                            if let TokenKind::IntLit(max) = self.advance().kind {
                                self.expect(TokenKind::CloseParen)?;
                                return Ok(FieldType::IntegerRange(min, max));
                            }
                        }
                    }
                    if self.peek_kind() == &TokenKind::CloseParen {
                        self.advance();
                    }
                }
                Ok(FieldType::Integer)
            }
            "BigInt" | "BigInteger" => Ok(FieldType::BigInt),
            "Decimal" => {
                let mut p = 18;
                let mut s = 2;
                if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    if let TokenKind::IntLit(precision) = self.advance().kind {
                        p = precision as usize;
                    }
                    self.expect(TokenKind::Comma)?;
                    if let TokenKind::IntLit(scale) = self.advance().kind {
                        s = scale as usize;
                    }
                    self.expect(TokenKind::CloseParen)?;
                }
                Ok(FieldType::Decimal(p, s))
            }
            "Money" => {
                let mut ccy = None;
                if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    match self.advance().kind {
                        TokenKind::StringLit(s) | TokenKind::Ident(s) => ccy = Some(s),
                        _ => {}
                    }
                    self.expect(TokenKind::CloseParen)?;
                }
                Ok(FieldType::Money(ccy))
            }
            "Amount" => {
                let mut ccy_field = None;
                if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    match self.advance().kind {
                        TokenKind::StringLit(s) | TokenKind::Ident(s) => ccy_field = Some(s),
                        _ => {}
                    }
                    self.expect(TokenKind::CloseParen)?;
                }
                Ok(FieldType::Amount(ccy_field))
            }
            "UnitPrice" => Ok(FieldType::UnitPrice),
            "Quantity" => {
                let mut uom = None;
                if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    match self.advance().kind {
                        TokenKind::StringLit(s) | TokenKind::Ident(s) => uom = Some(s),
                        _ => {}
                    }
                    self.expect(TokenKind::CloseParen)?;
                }
                Ok(FieldType::Quantity(uom))
            }
            "Percent" | "Percentage" => Ok(FieldType::Percent),
            "Email" => Ok(FieldType::Email),
            "Phone" | "PhoneNumber" => Ok(FieldType::Phone),
            "Url" | "Uri" | "URI" => Ok(FieldType::Url),
            "Secret" => Ok(FieldType::Secret),
            "PasswordHash" | "Password" => Ok(FieldType::PasswordHash),
            "IpAddress" | "IP" => Ok(FieldType::IpAddress),
            "Hash256" | "Sha256" => Ok(FieldType::Hash256),
            "PostingDate" => Ok(FieldType::PostingDate),
            "CreatedAt" => Ok(FieldType::CreatedAt),
            "UpdatedAt" => Ok(FieldType::UpdatedAt),
            "DurationMinutes" => Ok(FieldType::DurationMinutes),
            "Rating" => {
                let mut max = None;
                if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    if let TokenKind::IntLit(n) = self.advance().kind {
                        max = Some(n);
                    }
                    self.expect(TokenKind::CloseParen)?;
                }
                Ok(FieldType::Rating(max))
            }
            "Boolean" | "Bool" => Ok(FieldType::Boolean),
            "Date" => Ok(FieldType::Date),
            "DateTime" => Ok(FieldType::DateTime),
            "Enum" => {
                let mut enum_type = "DefaultEnum".to_string();
                if self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    match self.advance().kind {
                        TokenKind::StringLit(s) | TokenKind::Ident(s) => {
                            enum_type = s;
                        }
                        _ => {}
                    }
                    self.expect(TokenKind::CloseParen)?;
                }
                Ok(FieldType::Enum(enum_type))
            }
            "Json" => Ok(FieldType::Json),
            "Blob" => Ok(FieldType::Blob),
            other => Ok(FieldType::Custom(other.to_string())),
        }
    }

    pub(super) fn parse_computed_formula(&mut self) -> Result<ComputedFormula, ParserError> {
        let (func_name, start_span) = self.expect_ident()?;
        let func = match func_name.to_lowercase().as_str() {
            "sum" => AggregationFunc::Sum,
            "avg" | "average" => AggregationFunc::Average,
            "count" => AggregationFunc::Count,
            "min" => AggregationFunc::Min,
            "max" => AggregationFunc::Max,
            "lookup" => AggregationFunc::Lookup,
            "exist" => AggregationFunc::Exist,
            _ => return Err(ParserError::UnexpectedToken {
                expected: "sum, avg, count, min, max, lookup, or exist".to_string(),
                found: TokenKind::Ident(func_name),
                line: start_span.line as usize,
                col: start_span.column as usize,
            }),
        };

        self.expect(TokenKind::OpenParen)?;
        let (target_table, _) = self.expect_ident()?;
        let target_field = if self.peek_kind() == &TokenKind::Dot {
            self.advance();
            let (f, _) = self.expect_ident()?;
            Some(f)
        } else {
            None
        };

        self.expect(TokenKind::Where)?;
        let filter = if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let expr = self.parse_expr()?;
            self.expect(TokenKind::CloseParen)?;
            expr
        } else {
            self.expect(TokenKind::OpenBrace)?;
            let expr = self.parse_expr()?;
            self.expect(TokenKind::CloseBrace)?;
            expr
        };
        self.expect(TokenKind::CloseParen)?;

        Ok(ComputedFormula {
            func,
            target_table,
            target_field,
            filter,
            span: start_span,
        })
    }

    pub(super) fn consume_paren_content(&mut self) -> Result<String, ParserError> {
        let mut depth = 1usize;
        let mut parts = Vec::new();
        while self.peek_kind() != &TokenKind::Eof && depth > 0 {
            if self.peek_kind() == &TokenKind::OpenParen {
                depth += 1;
                self.advance();
                parts.push("(".to_string());
            } else if self.peek_kind() == &TokenKind::CloseParen {
                depth -= 1;
                self.advance();
                if depth > 0 {
                    parts.push(")".to_string());
                }
            } else {
                let tok = self.advance();
                let s = Self::token_to_string(&tok.kind);
                if !s.is_empty() {
                    parts.push(s);
                }
            }
        }
        Ok(parts.join(" ").trim().to_string())
    }

    pub(super) fn consume_brace_content(&mut self) -> Result<String, ParserError> {
        let mut depth = 1usize;
        let mut parts = Vec::new();
        while self.peek_kind() != &TokenKind::Eof && depth > 0 {
            if self.peek_kind() == &TokenKind::OpenBrace {
                depth += 1;
                self.advance();
                parts.push("{".to_string());
            } else if self.peek_kind() == &TokenKind::CloseBrace {
                depth -= 1;
                self.advance();
                if depth > 0 {
                    parts.push("}".to_string());
                }
            } else {
                let tok = self.advance();
                let s = Self::token_to_string(&tok.kind);
                if !s.is_empty() {
                    parts.push(s);
                }
            }
        }
        Ok(parts.join(" ").trim().to_string())
    }

    pub(super) fn token_to_string(tok: &TokenKind) -> String {
        match tok {
            TokenKind::Ident(s) => s.clone(),
            TokenKind::StringLit(s) => format!("\"{}\"", s),
            TokenKind::IntLit(i) => i.to_string(),
            TokenKind::DecimalLit(d) => d.clone(),
            TokenKind::OpenBrace => "{".to_string(),
            TokenKind::CloseBrace => "}".to_string(),
            TokenKind::OpenParen => "(".to_string(),
            TokenKind::CloseParen => ")".to_string(),
            TokenKind::OpenBracket => "[".to_string(),
            TokenKind::CloseBracket => "]".to_string(),
            TokenKind::Colon => ":".to_string(),
            TokenKind::Semicolon => ";".to_string(),
            TokenKind::Comma => ",".to_string(),
            TokenKind::Dot => ".".to_string(),
            TokenKind::DotDot => "..".to_string(),
            TokenKind::Assign => "=".to_string(),
            TokenKind::Eq => "==".to_string(),
            TokenKind::NotEq => "!=".to_string(),
            TokenKind::Lt => "<".to_string(),
            TokenKind::Lte => "<=".to_string(),
            TokenKind::Gt => ">".to_string(),
            TokenKind::Gte => ">=".to_string(),
            TokenKind::And => "&&".to_string(),
            TokenKind::Or => "||".to_string(),
            TokenKind::Not => "!".to_string(),
            TokenKind::Plus => "+".to_string(),
            TokenKind::Minus => "-".to_string(),
            TokenKind::Star => "*".to_string(),
            TokenKind::Slash => "/".to_string(),
            TokenKind::Arrow => "=>".to_string(),
            TokenKind::At => "@".to_string(),
            TokenKind::Question => "?".to_string(),
            TokenKind::Dollar => "$".to_string(),
            TokenKind::Percent => "%".to_string(),
            TokenKind::Pipe => "|".to_string(),
            TokenKind::Ampersand => "&".to_string(),
            TokenKind::Caret => "^".to_string(),
            TokenKind::Tilde => "~".to_string(),
            TokenKind::If => "if".to_string(),
            TokenKind::Else => "else".to_string(),
            other => Self::keyword_str(other).unwrap_or("").to_string(),
        }
    }

    pub(super) fn parse_table_relation(&mut self) -> Result<TableRelationAST, ParserError> {
        if self.peek_kind() == &TokenKind::Colon || self.peek_kind() == &TokenKind::Assign {
            self.advance();
        }

        if self.peek_kind() == &TokenKind::OpenBracket {
            self.advance(); // consume `[`
            let mut branches = Vec::new();
            while self.peek_kind() != &TokenKind::CloseBracket && self.peek_kind() != &TokenKind::Eof {
                // Skip stray commas or semicolons
                if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                    self.advance();
                    continue;
                }
                let branch_start = self.peek().span.clone();
                let is_when = match self.peek_kind() {
                    TokenKind::Ident(s) if s.eq_ignore_ascii_case("when") => true,
                    _ => false,
                };
                let is_default = match self.peek_kind() {
                    TokenKind::Ident(s) if s.eq_ignore_ascii_case("default") || s.eq_ignore_ascii_case("else") => true,
                    TokenKind::Else => true,
                    _ => false,
                };

                if is_when {
                    self.advance(); // consume `when`
                    self.expect(TokenKind::OpenParen)?;
                    let condition_str = self.consume_paren_content()?;
                    self.expect(TokenKind::Arrow)?;
                    let (target_table, _) = self.expect_ident()?;
                    self.expect(TokenKind::Dot)?;
                    let (target_column, _) = self.expect_ident()?;
                    let mut table_filter = None;
                    if self.peek_kind() == &TokenKind::Where || matches!(self.peek_kind(), TokenKind::Ident(s) if s.eq_ignore_ascii_case("where")) {
                        self.advance();
                        if self.peek_kind() == &TokenKind::OpenParen {
                            self.advance();
                            table_filter = Some(self.consume_paren_content()?);
                        } else if self.peek_kind() == &TokenKind::OpenBrace {
                            self.advance();
                            table_filter = Some(self.consume_brace_content()?);
                        }
                    }
                    let branch_end = self.peek().span.clone();
                    branches.push(ConditionalRelationBranchAST {
                        condition: Some(condition_str),
                        target_table,
                        target_column,
                        table_filter,
                        span: Span::new(branch_start.start, branch_end.end, branch_start.line, branch_start.column),
                    });
                } else if is_default {
                    self.advance(); // consume `default` or `else`
                    if self.peek_kind() == &TokenKind::Arrow || self.peek_kind() == &TokenKind::Colon {
                        self.advance();
                    }
                    let (target_table, _) = self.expect_ident()?;
                    self.expect(TokenKind::Dot)?;
                    let (target_column, _) = self.expect_ident()?;
                    let mut table_filter = None;
                    if self.peek_kind() == &TokenKind::Where || matches!(self.peek_kind(), TokenKind::Ident(s) if s.eq_ignore_ascii_case("where")) {
                        self.advance();
                        if self.peek_kind() == &TokenKind::OpenParen {
                            self.advance();
                            table_filter = Some(self.consume_paren_content()?);
                        } else if self.peek_kind() == &TokenKind::OpenBrace {
                            self.advance();
                            table_filter = Some(self.consume_brace_content()?);
                        }
                    }
                    let branch_end = self.peek().span.clone();
                    branches.push(ConditionalRelationBranchAST {
                        condition: None,
                        target_table,
                        target_column,
                        table_filter,
                        span: Span::new(branch_start.start, branch_end.end, branch_start.line, branch_start.column),
                    });
                } else {
                    return Err(ParserError::UnexpectedToken {
                        expected: "'when (condition) => Target.col' or 'default => Target.col'".to_string(),
                        found: self.peek_kind().clone(),
                        line: branch_start.line as usize,
                        col: branch_start.column as usize,
                    });
                }

                if self.peek_kind() == &TokenKind::Comma || self.peek_kind() == &TokenKind::Semicolon {
                    self.advance();
                }
            }
            self.expect(TokenKind::CloseBracket)?;
            Ok(TableRelationAST::Conditional(branches))
        } else {
            // Simple relation: Table.column or just Table
            let (target_table, _) = self.expect_ident()?;
            let target_column = if self.peek_kind() == &TokenKind::Dot {
                self.advance();
                let (col, _) = self.expect_ident()?;
                col
            } else {
                "id".to_string()
            };
            Ok(TableRelationAST::Simple {
                target_table,
                target_column,
            })
        }
    }

    pub(super) fn parse_trigger(&mut self) -> Result<TriggerDef, ParserError> {
        let (name, start_span) = self.expect_ident()?;
        let mut params = Vec::new();
        if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
                let (p, _) = self.expect_ident()?;
                params.push(p);
                if self.peek_kind() == &TokenKind::Colon {
                    self.advance();
                    self.parse_type_annotation_str()?;
                }
                if self.peek_kind() == &TokenKind::Comma {
                    self.advance();
                }
            }
            self.expect(TokenKind::CloseParen)?;
        }
        if self.peek_kind() == &TokenKind::Colon {
            self.advance();
            self.parse_type_annotation_str()?;
        }
        let when_field = if let TokenKind::Ident(word) = self.peek_kind().clone() {
            if word == "when" {
                self.advance();
                Some(self.expect_ident()?.0)
            } else {
                None
            }
        } else {
            None
        };
        let mut body = self.parse_block()?;
        if let Some(field) = when_field {
            if !field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(ParserError::UnexpectedToken {
                    expected: "field name after when".to_string(),
                    found: TokenKind::Ident(field),
                    line: start_span.line as usize,
                    col: start_span.column as usize,
                });
            }
            if let Some(raw) = body.raw_source.as_mut() {
                *raw = format!(
                    "if (String(rec.{field}) !== String(xRec == null ? rec.{field} : xRec.{field})) {{ {raw} }}"
                );
            }
        }

        Ok(TriggerDef {
            name,
            params,
            body,
            span: start_span,
        })
    }


}
