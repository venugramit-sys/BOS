//! Strict, whole-input entry points.
//!
//! Each function lexes and parses the complete input and fails unless the input is exactly one
//! construct of the requested kind: one expression, one page control, one page action, one property,
//! or a whole program without any syntax error. Publish paths and the designer use these so that a
//! partial AST, a trailing statement, or text that closes the surrounding object is never accepted.

use super::{Parser, ParserError};
use crate::ast::*;
use crate::lexer::{Lexer, LexerError};
use crate::token::{Token, TokenKind};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StrictParseError {
    #[error("{0}")]
    Lex(#[from] LexerError),
    #[error("{0}")]
    Parse(#[from] ParserError),
    #[error("{what} is empty")]
    Empty { what: &'static str },
    #[error("expected exactly one {what}, found more input at line {line}, col {column}")]
    TrailingInput { what: &'static str, line: usize, column: usize },
}

impl StrictParseError {
    pub fn line(&self) -> usize {
        match self {
            Self::Lex(e) => e.line(),
            Self::Parse(e) => e.line(),
            Self::Empty { .. } => 1,
            Self::TrailingInput { line, .. } => *line,
        }
    }

    pub fn column(&self) -> usize {
        match self {
            Self::Lex(e) => e.column(),
            Self::Parse(e) => e.column(),
            Self::Empty { .. } => 1,
            Self::TrailingInput { column, .. } => *column,
        }
    }
}

fn parser_for(source: &str, raw_bodies: bool) -> Result<Parser, StrictParseError> {
    let mut lexer = Lexer::new(source);
    let tokens = if raw_bodies { lexer.tokenize_for_parser()? } else { lexer.tokenize()? };
    Ok(Parser::with_source(tokens, source))
}

fn only_eof(tokens_left: &Token) -> bool {
    matches!(tokens_left.kind, TokenKind::Eof)
}

impl Parser {
    fn finish_single(&mut self, what: &'static str, allow_semicolon: bool) -> Result<(), StrictParseError> {
        if allow_semicolon && self.peek_kind() == &TokenKind::Semicolon {
            self.advance();
        }
        let next = self.peek();
        if only_eof(next) {
            Ok(())
        } else {
            Err(StrictParseError::TrailingInput {
                what,
                line: next.span.line as usize,
                column: next.span.column as usize,
            })
        }
    }
}

/// Parses `source` as exactly one BOS expression (`quantity * unitPrice`, `amount >= 0 && !blocked`).
/// Statements, `;`, and any trailing token are rejected.
pub fn parse_single_expression(source: &str) -> Result<Expr, StrictParseError> {
    if source.trim().is_empty() {
        return Err(StrictParseError::Empty { what: "expression" });
    }
    let mut p = parser_for(source, false)?;
    let expr = p.parse_expr()?;
    p.finish_single("expression", false)?;
    Ok(expr)
}

/// Parses `source` as exactly one page layout control (`field(email) { caption = "Mail"; }`,
/// `group(Notes) { field(note); }`). An optional trailing `;` is accepted.
pub fn parse_page_control_snippet(source: &str) -> Result<PageControlDef, StrictParseError> {
    if source.trim().is_empty() {
        return Err(StrictParseError::Empty { what: "page control" });
    }
    let mut p = parser_for(source, true)?;
    if !matches!(p.peek_kind(), TokenKind::Ident(_)) {
        let t = p.peek();
        return Err(StrictParseError::Parse(ParserError::UnexpectedToken {
            expected: "a page control such as field(name)".to_string(),
            found: t.kind.clone(),
            line: t.span.line as usize,
            col: t.span.column as usize,
        }));
    }
    let ctrl = p.parse_page_control()?;
    p.finish_single("page control", true)?;
    Ok(ctrl)
}

/// Parses `source` as exactly one page action (`action(Post) { ... }`, `group(Process) { ... }`).
pub fn parse_page_action_snippet(source: &str) -> Result<PageActionDef, StrictParseError> {
    if source.trim().is_empty() {
        return Err(StrictParseError::Empty { what: "page action" });
    }
    let mut p = parser_for(source, true)?;
    if !matches!(p.peek_kind(), TokenKind::Ident(_)) {
        let t = p.peek();
        return Err(StrictParseError::Parse(ParserError::UnexpectedToken {
            expected: "a page action such as action(Post)".to_string(),
            found: t.kind.clone(),
            line: t.span.line as usize,
            col: t.span.column as usize,
        }));
    }
    let act = p.parse_page_action()?;
    p.finish_single("page action", true)?;
    Ok(act)
}

/// Parses `source` as exactly one property (`caption = "Customer";` or `caption: "Customer"`).
pub fn parse_property_snippet(source: &str) -> Result<Property, StrictParseError> {
    if source.trim().is_empty() {
        return Err(StrictParseError::Empty { what: "property" });
    }
    let mut p = parser_for(source, false)?;
    let prop = p.parse_property()?;
    p.finish_single("property", true)?;
    Ok(prop)
}

/// Lexes and parses a whole source file with the strict (non-recovering) parser. Any lexer or parser
/// error fails the call, so a publish path built on it can never lower a partial AST.
pub fn parse_program_strict(source: &str) -> Result<Program, StrictParseError> {
    let mut p = parser_for(source, true)?;
    Ok(p.parse_program()?)
}
