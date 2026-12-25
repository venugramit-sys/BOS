use crate::ast::*;
use crate::token::{Span, TokenKind};
use super::{Parser, ParserError};

impl Parser {
    // ----------------------------------------------------
    // PARSE BLOCKS (RAW JS/TS SOURCE SLICES)
    // ----------------------------------------------------
    pub(super) fn parse_block(&mut self) -> Result<Block, ParserError> {
        let start_tok = self.expect(TokenKind::OpenBrace)?;
        let start_offset = start_tok.span.end as usize;
        let body_line = start_tok.span.line;
        let body_column = start_tok.span.column.saturating_add(1);

        let mut depth = 1;
        let mut end_offset = start_offset;
        while depth > 0 && self.peek_kind() != &TokenKind::Eof {
            match self.peek_kind() {
                TokenKind::OpenBrace => depth += 1,
                TokenKind::CloseBrace => {
                    depth -= 1;
                    if depth == 0 {
                        end_offset = self.peek().span.start as usize;
                        break;
                    }
                }
                _ => {}
            }
            self.advance();
        }
        let end_tok = self.expect(TokenKind::CloseBrace)?;
        let raw_source = self.source.get(start_offset..end_offset).map(str::to_string);
        Ok(Block {
            raw_source,
            body_line,
            body_column,
            span: Span::new(start_tok.span.start, end_tok.span.end, start_tok.span.line, start_tok.span.column),
        })
    }

    // ----------------------------------------------------
    // PARSE EXPRESSIONS
    // ----------------------------------------------------
    pub fn parse_expr(&mut self) -> Result<Expr, ParserError> {
        self.parse_logical_or()
    }

    pub(super) fn parse_logical_or(&mut self) -> Result<Expr, ParserError> {
        let mut left = self.parse_logical_and()?;
        while self.peek_kind() == &TokenKind::Or {
            self.advance();
            let right = self.parse_logical_and()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinaryOp::Or,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    pub(super) fn parse_logical_and(&mut self) -> Result<Expr, ParserError> {
        let mut left = self.parse_equality()?;
        while self.peek_kind() == &TokenKind::And {
            self.advance();
            let right = self.parse_equality()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinaryOp::And,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    pub(super) fn parse_equality(&mut self) -> Result<Expr, ParserError> {
        let mut left = self.parse_comparison()?;
        while let TokenKind::Eq | TokenKind::NotEq = self.peek_kind() {
            let op = match self.advance().kind {
                TokenKind::Eq => BinaryOp::Eq,
                TokenKind::NotEq => BinaryOp::NotEq,
                _ => unreachable!(),
            };
            let right = self.parse_comparison()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    pub(super) fn parse_comparison(&mut self) -> Result<Expr, ParserError> {
        let mut left = self.parse_additive()?;
        while let TokenKind::Lt | TokenKind::Lte | TokenKind::Gt | TokenKind::Gte | TokenKind::In = self.peek_kind() {
            let op = match self.advance().kind {
                TokenKind::Lt => BinaryOp::Lt,
                TokenKind::Lte => BinaryOp::Lte,
                TokenKind::Gt => BinaryOp::Gt,
                TokenKind::Gte => BinaryOp::Gte,
                TokenKind::In => BinaryOp::In,
                _ => unreachable!(),
            };
            let right = self.parse_additive()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    pub(super) fn parse_additive(&mut self) -> Result<Expr, ParserError> {
        let mut left = self.parse_multiplicative()?;
        while let TokenKind::Plus | TokenKind::Minus = self.peek_kind() {
            let op = match self.advance().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => unreachable!(),
            };
            let right = self.parse_multiplicative()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    pub(super) fn parse_multiplicative(&mut self) -> Result<Expr, ParserError> {
        let mut left = self.parse_unary()?;
        while let TokenKind::Star | TokenKind::Slash = self.peek_kind() {
            let op = match self.advance().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                _ => unreachable!(),
            };
            let right = self.parse_unary()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    pub(super) fn parse_unary(&mut self) -> Result<Expr, ParserError> {
        if self.peek_kind() == &TokenKind::Not {
            self.advance();
            let operand = self.parse_unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Not,
                operand: Box::new(operand),
            });
        } else if self.peek_kind() == &TokenKind::Minus {
            self.advance();
            let operand = self.parse_unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Neg,
                operand: Box::new(operand),
            });
        }
        self.parse_postfix()
    }

    pub(super) fn parse_postfix(&mut self) -> Result<Expr, ParserError> {
        let mut expr = self.parse_primary()?;

        loop {
            match self.peek_kind() {
                TokenKind::Dot => {
                    self.advance();
                    let (member, _) = self.expect_ident()?;
                    expr = Expr::MemberAccess {
                        object: Box::new(expr),
                        member,
                    };
                }
                TokenKind::OpenParen => {
                    self.advance();
                    let mut args = Vec::new();
                    while self.peek_kind() != &TokenKind::CloseParen && self.peek_kind() != &TokenKind::Eof {
                        args.push(self.parse_expr()?);
                        if self.peek_kind() == &TokenKind::Comma {
                            self.advance();
                        }
                    }
                    self.expect(TokenKind::CloseParen)?;
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                    };
                }
                _ => break,
            }
        }

        Ok(expr)
    }

    pub(super) fn parse_primary(&mut self) -> Result<Expr, ParserError> {
        match self.peek_kind() {
            TokenKind::Ident(_) => {
                let TokenKind::Ident(s) = self.advance().kind else {
                    unreachable!()
                };
                Ok(Expr::Ident(s))
            }
            TokenKind::StringLit(_) => {
                let TokenKind::StringLit(s) = self.advance().kind else {
                    unreachable!()
                };
                Ok(Expr::StringLit(s))
            }
            TokenKind::IntLit(n) => {
                let n = *n;
                self.advance();
                Ok(Expr::IntLit(n))
            }
            TokenKind::DecimalLit(_) => {
                let TokenKind::DecimalLit(s) = self.advance().kind else {
                    unreachable!()
                };
                Ok(Expr::DecimalLit(s))
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr::BoolLit(true))
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr::BoolLit(false))
            }
            TokenKind::Null => {
                self.advance();
                Ok(Expr::NullLit)
            }
            TokenKind::OpenBracket => {
                self.advance();
                let mut elements = Vec::new();
                while self.peek_kind() != &TokenKind::CloseBracket && self.peek_kind() != &TokenKind::Eof {
                    elements.push(self.parse_expr()?);
                    if self.peek_kind() == &TokenKind::Comma {
                        self.advance();
                    }
                }
                self.expect(TokenKind::CloseBracket)?;
                Ok(Expr::ArrayLit(elements))
            }
            TokenKind::OpenParen => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect(TokenKind::CloseParen)?;
                Ok(expr)
            }
            other => {
                if let Some(kw) = Self::keyword_str(other) {
                    self.advance();
                    Ok(Expr::Ident(kw.to_string()))
                } else {
                    Err(ParserError::UnexpectedToken {
                        expected: "expression".to_string(),
                        found: self.peek_kind().clone(),
                        line: self.peek().span.line as usize,
                        col: self.peek().span.column as usize,
                    })
                }
            }
        }
    }

    


    pub(super) fn expr_str_val(&self, expr: &Expr) -> String {
        match expr {
            Expr::StringLit(s) | Expr::Ident(s) => s.clone(),
            Expr::IntLit(i) => i.to_string(),
            Expr::DecimalLit(d) => d.clone(),
            Expr::BoolLit(b) => b.to_string(),
            _ => String::new(),
        }
    }


}
