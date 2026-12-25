use super::{Parser, ParserError};
use crate::ast::*;
use crate::token::{Span, TokenKind};

impl Parser {
    // ----------------------------------------------------
    // PARSE ENUM & ENUM EXTENSION
    // ----------------------------------------------------
    pub(super) fn parse_enum(&mut self) -> Result<EnumDef, ParserError> {
        let start_tok = self.expect(TokenKind::Enum)?;
        let (name, _) = self.expect_ident()?;

        let implements_interface = if self.peek_kind() == &TokenKind::Implements {
            self.advance();
            let (iface, _) = self.expect_ident()?;
            Some(iface)
        } else {
            None
        };

        self.expect(TokenKind::OpenBrace)?;
        let mut properties = Vec::new();
        let mut members = Vec::new();
        let mut extensible = true;

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                let (mem_name, mem_span) = self.expect_ident()?;
                if mem_name == "value" && self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    if matches!(self.peek_kind(), TokenKind::IntLit(_) | TokenKind::StringLit(_)) {
                        self.advance();
                        if self.peek_kind() == &TokenKind::Comma
                            || self.peek_kind() == &TokenKind::Semicolon
                        {
                            self.advance();
                        }
                    }
                    let val_name = match self.peek_kind().clone() {
                        TokenKind::StringLit(s) => {
                            self.advance();
                            s
                        }
                        _ => self.expect_ident()?.0,
                    };
                    self.expect(TokenKind::CloseParen)?;
                    let mut bound_codeunit = None;
                    if self.peek_kind() == &TokenKind::Assign
                        || self.peek_kind() == &TokenKind::Colon
                    {
                        self.advance();
                        if self.peek_kind() == &TokenKind::Codeunit {
                            self.advance();
                            self.expect(TokenKind::Dot)?;
                        }
                        bound_codeunit = Some(self.expect_ident()?.0);
                    }
                    members.push(EnumMemberDef {
                        name: val_name,
                        bound_codeunit,
                        span: mem_span,
                    });
                } else if self.peek_kind() == &TokenKind::Assign
                    || self.peek_kind() == &TokenKind::Colon
                {
                    self.advance();
                    if self.peek_kind() == &TokenKind::Codeunit {
                        self.advance();
                        self.expect(TokenKind::Dot)?;
                        let (cu, _) = self.expect_ident()?;
                        members.push(EnumMemberDef {
                            name: mem_name,
                            bound_codeunit: Some(cu),
                            span: mem_span,
                        });
                    } else if mem_name == "extensible" {
                        extensible = matches!(self.advance().kind, TokenKind::True);
                    } else if matches!(mem_name.as_str(), "caption" | "description") {
                        let val = self.parse_expr()?;
                        properties.push(Property {
                            name: mem_name,
                            value: val,
                            span: mem_span,
                        });
                    } else if let Some(cu) = self.peek_ident() {
                        self.advance();
                        members.push(EnumMemberDef {
                            name: mem_name,
                            bound_codeunit: Some(cu),
                            span: mem_span,
                        });
                    } else {
                        let val = self.parse_expr()?;
                        properties.push(Property {
                            name: mem_name,
                            value: val,
                            span: mem_span,
                        });
                    }
                } else {
                    members.push(EnumMemberDef {
                        name: mem_name,
                        bound_codeunit: None,
                        span: mem_span,
                    });
                }

                if self.peek_kind() == &TokenKind::Comma
                    || self.peek_kind() == &TokenKind::Semicolon
                {
                    self.advance();
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(EnumDef {
            name,
            annotations: Vec::new(),
            implements_interface,
            extensible,
            properties,
            members,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    pub(super) fn parse_enum_ext(&mut self) -> Result<EnumExtDef, ParserError> {
        let start_tok = self.expect(TokenKind::EnumExtension)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::Extends)?;
        let (target_enum, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut members = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                let (mem_name, mem_span) = self.expect_ident()?;
                if mem_name == "value" && self.peek_kind() == &TokenKind::OpenParen {
                    self.advance();
                    if matches!(self.peek_kind(), TokenKind::IntLit(_) | TokenKind::StringLit(_)) {
                        self.advance();
                        if self.peek_kind() == &TokenKind::Comma
                            || self.peek_kind() == &TokenKind::Semicolon
                        {
                            self.advance();
                        }
                    }
                    let val_name = match self.peek_kind().clone() {
                        TokenKind::StringLit(s) => {
                            self.advance();
                            s
                        }
                        _ => self.expect_ident()?.0,
                    };
                    self.expect(TokenKind::CloseParen)?;
                    members.push(EnumMemberDef {
                        name: val_name,
                        bound_codeunit: None,
                        span: mem_span,
                    });
                } else {
                    let bound_cu = if self.peek_kind() == &TokenKind::Assign
                        || self.peek_kind() == &TokenKind::Colon
                    {
                        self.advance();
                        if self.peek_kind() == &TokenKind::Codeunit {
                            self.advance();
                            self.expect(TokenKind::Dot)?;
                        }
                        let (cu, _) = self.expect_ident()?;
                        Some(cu)
                    } else {
                        None
                    };

                    members.push(EnumMemberDef {
                        name: mem_name,
                        bound_codeunit: bound_cu,
                        span: mem_span,
                    });
                }

                if self.peek_kind() == &TokenKind::Comma
                    || self.peek_kind() == &TokenKind::Semicolon
                {
                    self.advance();
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(EnumExtDef {
            name,
            annotations: Vec::new(),
            target_enum,
            members,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    // ----------------------------------------------------
    // PARSE PERMISSIONSET
    // ----------------------------------------------------
    pub(super) fn parse_permission_set(&mut self) -> Result<PermissionSetDef, ParserError> {
        let start_tok = self.expect(TokenKind::PermissionSet)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut permissions = Vec::new();
        let mut execute = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if let TokenKind::Ident(ref s) = self.peek_kind().clone() {
                    if s == "permissions" {
                        self.advance();
                        self.expect(TokenKind::Assign)?;
                        self.expect(TokenKind::OpenBrace)?;
                        while self.peek_kind() != &TokenKind::CloseBrace
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            let (table_name, perm_span) = self.expect_ident()?;
                            self.expect(TokenKind::Assign)?;
                            let (action_str, _) = self.expect_ident()?;
                            let mut actions = Vec::new();
                            for c in action_str.chars() {
                                match c.to_ascii_uppercase() {
                                    'R' => actions.push(PermissionAction::Read),
                                    'I' => actions.push(PermissionAction::Insert),
                                    'M' => actions.push(PermissionAction::Modify),
                                    'D' => actions.push(PermissionAction::Delete),
                                    _ => {}
                                }
                            }
                            let mut row_filter = None;
                            let mut exclude_fields = Vec::new();

                            if self.peek_kind() == &TokenKind::OpenBrace {
                                self.advance();
                                while self.peek_kind() != &TokenKind::CloseBrace
                                    && self.peek_kind() != &TokenKind::Eof
                                {
                                    if let TokenKind::Ident(ref p) = self.peek_kind().clone() {
                                        if p == "exclude" || p == "excludeFields" {
                                            self.advance();
                                            if self.peek_kind() == &TokenKind::Colon
                                                || self.peek_kind() == &TokenKind::Assign
                                            {
                                                self.advance();
                                            }
                                            self.expect(TokenKind::OpenBracket)?;
                                            while self.peek_kind() != &TokenKind::CloseBracket
                                                && self.peek_kind() != &TokenKind::Eof
                                            {
                                                let (f_name, _) = self.expect_ident()?;
                                                exclude_fields.push(f_name);
                                                if self.peek_kind() == &TokenKind::Comma
                                                    || self.peek_kind() == &TokenKind::Semicolon
                                                {
                                                    self.advance();
                                                }
                                            }
                                            self.expect(TokenKind::CloseBracket)?;
                                            if self.peek_kind() == &TokenKind::Semicolon {
                                                self.advance();
                                            }
                                        } else if p == "where" {
                                            self.advance();
                                            let has_inner =
                                                if self.peek_kind() == &TokenKind::OpenBrace {
                                                    self.advance();
                                                    true
                                                } else {
                                                    false
                                                };
                                            row_filter = Some(self.parse_expr()?);
                                            if has_inner {
                                                self.expect(TokenKind::CloseBrace)?;
                                            }
                                            if self.peek_kind() == &TokenKind::Semicolon {
                                                self.advance();
                                            }
                                        } else {
                                            self.advance();
                                        }
                                    } else if self.peek_kind() == &TokenKind::Where {
                                        self.advance();
                                        let has_inner =
                                            if self.peek_kind() == &TokenKind::OpenBrace {
                                                self.advance();
                                                true
                                            } else {
                                                false
                                            };
                                        row_filter = Some(self.parse_expr()?);
                                        if has_inner {
                                            self.expect(TokenKind::CloseBrace)?;
                                        }
                                        if self.peek_kind() == &TokenKind::Semicolon {
                                            self.advance();
                                        }
                                    } else {
                                        self.advance();
                                    }
                                }
                                self.expect(TokenKind::CloseBrace)?;
                            } else if self.peek_kind() == &TokenKind::Where {
                                self.advance();
                                let has_brace = if self.peek_kind() == &TokenKind::OpenBrace {
                                    self.advance();
                                    true
                                } else {
                                    false
                                };
                                row_filter = Some(self.parse_expr()?);
                                if has_brace {
                                    self.expect(TokenKind::CloseBrace)?;
                                }
                            }
                            if self.peek_kind() == &TokenKind::Comma
                                || self.peek_kind() == &TokenKind::Semicolon
                            {
                                self.advance();
                            }
                            permissions.push(TablePermissionDef {
                                table_name,
                                actions,
                                row_filter,
                                exclude_fields,
                                span: perm_span,
                            });
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    } else if s == "execute" {
                        self.advance();
                        self.expect(TokenKind::Assign)?;
                        self.expect(TokenKind::OpenBracket)?;
                        while self.peek_kind() != &TokenKind::CloseBracket
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            let (codeunit_name, _) = self.expect_ident()?;
                            execute.push(codeunit_name);
                            if self.peek_kind() == &TokenKind::Comma {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseBracket)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                    } else if s == "tabledata" {
                        let perm_span = self.advance().span;
                        let (table_name, _) = self.expect_ident()?;
                        if self.peek_kind() == &TokenKind::Colon {
                            self.advance();
                        } else {
                            self.expect(TokenKind::Assign)?;
                        }
                        let (perm_str, _) = self.expect_ident()?;
                        let mut actions = Vec::new();
                        for ch in perm_str.to_uppercase().chars() {
                            match ch {
                                'R' => actions.push(PermissionAction::Read),
                                'I' => actions.push(PermissionAction::Insert),
                                'M' => actions.push(PermissionAction::Modify),
                                'D' => actions.push(PermissionAction::Delete),
                                _ => {}
                            }
                        }
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                        permissions.push(TablePermissionDef {
                            table_name,
                            actions,
                            row_filter: None,
                            exclude_fields: Vec::new(),
                            span: perm_span,
                        });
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
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(PermissionSetDef {
            name,
            annotations: Vec::new(),
            properties,
            permissions,
            execute,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    // ----------------------------------------------------
    // PARSE CUSTOM METADATA, JOB & WASM PLUGIN
    // ----------------------------------------------------
    pub(super) fn parse_custom_metadata(&mut self) -> Result<CustomMetadataDef, ParserError> {
        let start_tok = self.expect(TokenKind::CustomMetadata)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut fields = Vec::new();
        let mut records = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if let TokenKind::Ident(s) = self.peek_kind().clone() {
                    if s == "record" {
                        self.advance();
                        if self.peek_kind() == &TokenKind::OpenParen {
                            self.advance();
                            while self.peek_kind() != &TokenKind::CloseParen
                                && self.peek_kind() != &TokenKind::Eof
                            {
                                self.advance();
                            }
                            self.expect(TokenKind::CloseParen)?;
                        }
                        self.expect(TokenKind::OpenBrace)?;
                        let mut rec_props = Vec::new();
                        while self.peek_kind() != &TokenKind::CloseBrace
                            && self.peek_kind() != &TokenKind::Eof
                        {
                            if self.peek_second_kind() == Some(&TokenKind::Assign) {
                                rec_props.push(self.parse_property()?);
                            } else {
                                self.advance();
                            }
                        }
                        self.expect(TokenKind::CloseBrace)?;
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                        records.push(rec_props);
                    } else if self.peek_second_kind() == Some(&TokenKind::Colon) {
                        fields.push(self.parse_field()?);
                    } else if self.peek_second_kind() == Some(&TokenKind::Assign) {
                        properties.push(self.parse_property()?);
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

        Ok(CustomMetadataDef {
            name,
            annotations: Vec::new(),
            properties,
            fields,
            records,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    pub(super) fn parse_job(&mut self) -> Result<JobDef, ParserError> {
        let start_tok = self.expect(TokenKind::Job)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut description = None;
        let mut cron = String::new();
        let mut codeunit = String::new();
        let mut procedure = String::new();
        let mut timeout_seconds = None;
        let mut enabled = true;
        let mut parameters = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if self.peek_second_kind() == Some(&TokenKind::Assign) {
                    let prop = self.parse_property()?;
                    let val_str = self.expr_str_val(&prop.value);
                    match prop.name.as_str() {
                        "description" | "caption" => description = Some(val_str),
                        "cron" | "schedule" => cron = val_str,
                        "codeunit" => codeunit = val_str,
                        "procedure" | "action" => procedure = val_str,
                        "timeout" | "timeoutSeconds" => timeout_seconds = val_str.parse().ok(),
                        "enabled" | "active" => enabled = val_str != "false",
                        _ => parameters.push(prop),
                    }
                } else {
                    self.advance();
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(JobDef {
            name,
            annotations: Vec::new(),
            description,
            cron,
            codeunit,
            procedure,
            timeout_seconds,
            enabled,
            parameters,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    pub(super) fn parse_wasm_plugin(&mut self) -> Result<WasmPluginDef, ParserError> {
        let start_tok = self.expect(TokenKind::WasmPlugin)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut description = None;
        let mut path = String::new();
        let mut memory_limit_mb = None;
        let mut allowed_hosts = Vec::new();
        let mut exports = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if self.peek_second_kind() == Some(&TokenKind::Assign) {
                    let prop = self.parse_property()?;
                    let val_str = self.expr_str_val(&prop.value);
                    match prop.name.as_str() {
                        "description" | "caption" => description = Some(val_str),
                        "path" | "file" => path = val_str,
                        "memoryLimit" | "memoryLimitMb" => memory_limit_mb = val_str.parse().ok(),
                        "allowedHosts" => {
                            allowed_hosts = val_str
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                        }
                        "exports" => {
                            exports = val_str
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                        }
                        _ => {}
                    }
                } else {
                    self.advance();
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(WasmPluginDef {
            name,
            annotations: Vec::new(),
            description,
            path,
            memory_limit_mb,
            allowed_hosts,
            exports,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }
}
