use super::{Parser, ParserError};
use crate::ast::*;
use crate::token::{Span, TokenKind};

impl Parser {
    // ----------------------------------------------------
    // PARSE CODEUNIT, INTERFACE, ANNOTATIONS & METHODS
    // ----------------------------------------------------
    #[allow(dead_code)]
    pub(super) fn parse_codeunit(&mut self) -> Result<CodeunitDef, ParserError> {
        self.parse_codeunit_with_annotations(Vec::new())
    }

    pub(super) fn parse_codeunit_with_annotations(
        &mut self,
        mut annotations: Vec<String>,
    ) -> Result<CodeunitDef, ParserError> {
        let start_tok = self.expect(TokenKind::Codeunit)?;
        let (name, _) = self.expect_ident()?;
        let mut bound_table = None;
        while self.peek_kind() != &TokenKind::OpenBrace && self.peek_kind() != &TokenKind::Eof {
            if self.peek_kind() == &TokenKind::For {
                self.advance();
                let (tbl, _) = self.expect_ident()?;
                bound_table = Some(tbl);
            } else if self.peek_kind() == &TokenKind::Implements {
                self.advance();
                let (iface, _) = self.expect_ident()?;
                annotations.push(format!("implements:{}", iface));
            } else {
                break;
            }
        }
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut methods = Vec::new();
        let err_before = self.recovered_errors.len();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if self.peek_kind() == &TokenKind::At {
                    let mut method_annots = Vec::new();
                    while self.peek_kind() == &TokenKind::At {
                        method_annots.push(self.parse_annotation()?);
                    }
                    let method = self.parse_method(method_annots)?;
                    methods.push(method);
                } else if self.peek_kind() == &TokenKind::Public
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
                    } else if s == "tableNo" {
                        self.advance();
                        self.expect(TokenKind::Assign)?;
                        if self.peek_kind() == &TokenKind::Table {
                            self.advance();
                            if self.peek_kind() == &TokenKind::Dot {
                                self.advance();
                            }
                        }
                        let (tbl, _) = self.expect_ident()?;
                        bound_table = Some(tbl);
                        self.expect(TokenKind::Semicolon)?;
                    } else if self.peek_second_kind() == Some(&TokenKind::OpenParen) {
                        let method = self.parse_method(Vec::new())?;
                        methods.push(method);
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
        if self.recovering
            && properties.is_empty()
            && methods.is_empty()
            && self.recovered_errors.len() > err_before
        {
            return Err(self.recovered_errors.remove(err_before));
        }

        Ok(CodeunitDef {
            name,
            bound_table,
            annotations,
            properties,
            methods,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }

    pub(super) fn parse_annotation(&mut self) -> Result<String, ParserError> {
        self.expect(TokenKind::At)?;
        let (mut name, _) = self.expect_ident()?;
        if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let mut depth = 1;
            let mut args = Vec::new();
            while depth > 0 && self.peek_kind() != &TokenKind::Eof {
                match self.peek_kind() {
                    TokenKind::OpenParen => depth += 1,
                    TokenKind::CloseParen => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    TokenKind::Ident(s) | TokenKind::StringLit(s) => args.push(s.clone()),
                    _ => {}
                }
                self.advance();
            }
            self.expect(TokenKind::CloseParen)?;
            if !args.is_empty() {
                name = format!("{}({})", name, args.join(","));
            }
        }
        Ok(name)
    }

    pub(super) fn parse_type_annotation_str(&mut self) -> Result<String, ParserError> {
        let (mut base, _) = self.expect_ident()?;
        if self.peek_kind() == &TokenKind::Lt {
            self.advance();
            let mut inner = Vec::new();
            while self.peek_kind() != &TokenKind::Gt && self.peek_kind() != &TokenKind::Eof {
                if self.peek_kind() == &TokenKind::Comma {
                    self.advance();
                    continue;
                }
                let sub = self.parse_type_annotation_str()?;
                inner.push(sub);
            }
            self.expect(TokenKind::Gt)?;
            base = format!("{}<{}>", base, inner.join(", "));
        } else if self.peek_kind() == &TokenKind::OpenParen {
            self.advance();
            let mut depth = 1;
            while depth > 0 && self.peek_kind() != &TokenKind::Eof {
                match self.peek_kind() {
                    TokenKind::OpenParen => depth += 1,
                    TokenKind::CloseParen => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                self.advance();
            }
            self.expect(TokenKind::CloseParen)?;
        }
        while self.peek_kind() == &TokenKind::OpenBracket
            && self.peek_second_kind() == Some(&TokenKind::CloseBracket)
        {
            self.advance();
            self.advance();
            base.push_str("[]");
        }
        while self.peek_kind() == &TokenKind::Pipe {
            self.advance();
            let rhs = self.parse_type_annotation_str()?;
            base = format!("{} | {}", base, rhs);
        }
        Ok(base)
    }

    pub(super) fn parse_method(&mut self, annotations: Vec<String>) -> Result<MethodDef, ParserError> {
        let mut is_public = true;
        let mut is_static = false;

        loop {
            if self.peek_kind() == &TokenKind::Public {
                self.advance();
                is_public = true;
            } else if self.peek_kind() == &TokenKind::Private {
                self.advance();
                is_public = false;
            } else if self.peek_kind() == &TokenKind::Static {
                self.advance();
                is_static = true;
            } else if self.peek_kind() == &TokenKind::Function {
                self.advance();
            } else if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "async") {
                self.advance();
            } else {
                break;
            }
        }

        let (name, start_span) = self.expect_ident()?;
        self.expect(TokenKind::OpenParen)?;
        let mut params = Vec::new();
        while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
            let (p_name, _) = self.expect_ident()?;
            if self.peek_kind() == &TokenKind::Question {
                self.advance();
            }
            let p_type = if self.peek_kind() == &TokenKind::Colon {
                self.advance();
                self.parse_type_annotation_str()?
            } else {
                "any".to_string()
            };
            if self.peek_kind() == &TokenKind::Assign {
                self.advance();
                let _ = self.parse_expr()?;
            }
            params.push(ParamDef {
                name: p_name,
                param_type: p_type,
            });
            if self.peek_kind() == &TokenKind::Comma {
                self.advance();
            }
        }
        self.expect(TokenKind::CloseParen)?;

        let return_type = if self.peek_kind() == &TokenKind::Colon {
            self.advance();
            Some(self.parse_type_annotation_str()?)
        } else {
            None
        };

        let body = self.parse_block()?;

        Ok(MethodDef {
            name,
            is_public,
            is_static,
            annotations,
            params,
            return_type,
            body,
            span: start_span,
        })
    }

    pub(super) fn parse_interface(&mut self) -> Result<InterfaceDef, ParserError> {
        let start_tok = self.expect(TokenKind::Interface)?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::OpenBrace)?;

        let mut properties = Vec::new();
        let mut methods = Vec::new();

        while self.peek_kind() != &TokenKind::CloseBrace && self.peek_kind() != &TokenKind::Eof {
            let member_start = self.cursor;
            let res = (|| -> Result<(), ParserError> {
                if self.peek_second_kind() == Some(&TokenKind::Assign)
                    || self.peek_second_kind() == Some(&TokenKind::Colon)
                {
                    properties.push(self.parse_property()?);
                } else {
                    if let TokenKind::Ident(s) = self.peek_kind().clone() {
                        if s == "procedure" || s == "function" {
                            self.advance();
                        }
                    }
                    let (m_name, m_span) = self.expect_ident()?;
                    self.expect(TokenKind::OpenParen)?;
                    let mut params = Vec::new();
                    while self.peek_kind() != &TokenKind::CloseParen
                        && self.peek_kind() != &TokenKind::Eof
                    {
                        let (p_name, _) = self.expect_ident()?;
                        self.expect(TokenKind::Colon)?;
                        let p_type = self.parse_type_annotation_str()?;
                        params.push(ParamDef {
                            name: p_name,
                            param_type: p_type,
                        });
                        if self.peek_kind() == &TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::CloseParen)?;
                    let return_type = if self.peek_kind() == &TokenKind::Colon {
                        self.advance();
                        Some(self.parse_type_annotation_str()?)
                    } else {
                        None
                    };
                    if self.peek_kind() == &TokenKind::Semicolon {
                        self.advance();
                    }

                    methods.push(InterfaceMethodDef {
                        name: m_name,
                        params,
                        return_type,
                        span: m_span,
                    });
                }
                Ok(())
            })();
            self.recover_member(member_start, res)?;
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;

        Ok(InterfaceDef {
            name,
            annotations: Vec::new(),
            properties,
            methods,
            span: Span::new(
                start_tok.span.start,
                end_tok.span.end,
                start_tok.span.line,
                start_tok.span.column,
            ),
        })
    }
}
