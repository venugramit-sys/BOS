use crate::ast::*;
use crate::token::{Span, Token, TokenKind};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ParserError {
    #[error("Expected {expected}, found {found:?} at line {line}, col {col}")]
    UnexpectedToken {
        expected: String,
        found: TokenKind,
        line: usize,
        col: usize,
    },
    #[error("Unexpected end of file")]
    UnexpectedEof,
}

impl ParserError {
    pub fn format_with_source(&self, source: &str, file_name: &str) -> String {
        match self {
            ParserError::UnexpectedToken { expected, found, line, col } => {
                let lines: Vec<&str> = source.lines().collect();
                let line_idx = if *line > 0 { line - 1 } else { 0 };
                let mut out = format!("error: expected {}, found {:?}\n  --> {}:{}:{}\n", expected, found, file_name, line, col);
                if line_idx < lines.len() {
                    let source_line = lines[line_idx];
                    out.push_str(&format!("{:>5} | {}\n", line, source_line));
                    let indent = " ".repeat(col.saturating_sub(1));
                    out.push_str(&format!("      | {}^ expected {}\n", indent, expected));
                }
                out
            }
            ParserError::UnexpectedEof => {
                format!("error: unexpected end of file\n  --> {}:EOF\n", file_name)
            }
        }
    }
}

impl ParserError {
    pub fn line(&self) -> usize {
        match self {
            Self::UnexpectedToken { line, .. } => *line,
            Self::UnexpectedEof => 1,
        }
    }

    pub fn column(&self) -> usize {
        match self {
            Self::UnexpectedToken { col, .. } => *col,
            Self::UnexpectedEof => 1,
        }
    }

    pub fn hint(&self) -> Option<String> {
        match self {
            Self::UnexpectedToken { expected, found, .. } => {
                if expected.contains("Semicolon") {
                    Some("Add a semicolon ';' at the end of the declaration or statement.".to_string())
                } else if expected.contains("CloseBrace") || matches!(found, TokenKind::Eof) {
                    Some("Check for an unclosed '{' block.".to_string())
                } else if expected.contains("OpenBrace") {
                    Some("Open the declaration body with '{'.".to_string())
                } else {
                    Some(format!("Expected {} here.", expected))
                }
            }
            Self::UnexpectedEof => Some("Ensure all '{' blocks and parentheses are closed.".to_string()),
        }
    }
}

pub struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
    source: String,
    pub(super) recovering: bool,
    pub(super) recovered_errors: Vec<ParserError>,
}

fn ensure_eof(mut tokens: Vec<Token>) -> Vec<Token> {
    if !matches!(tokens.last().map(|t| &t.kind), Some(TokenKind::Eof)) {
        let span = tokens
            .last()
            .map(|t| Span::new(t.span.end, t.span.end, t.span.line, t.span.column))
            .unwrap_or_else(|| Span::new(0, 0, 1, 1));
        tokens.push(Token::new(TokenKind::Eof, span));
    }
    tokens
}

impl Parser {
    pub fn with_source(tokens: Vec<Token>, source: impl Into<String>) -> Self {
        Self {
            tokens: ensure_eof(tokens),
            cursor: 0,
            source: source.into(),
            recovering: false,
            recovered_errors: Vec::new(),
        }
    }

    pub(super) fn peek(&self) -> &Token {
        self.tokens
            .get(self.cursor)
            .unwrap_or(&self.tokens[self.tokens.len() - 1])
    }

    pub(super) fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    pub(super) fn advance(&mut self) -> Token {
        if self.cursor < self.tokens.len() {
            let idx = self.cursor;
            self.cursor += 1;
            let span = self.tokens[idx].span;
            let kind = match &mut self.tokens[idx].kind {
                TokenKind::Ident(s) => TokenKind::Ident(std::mem::take(s)),
                TokenKind::StringLit(s) => TokenKind::StringLit(std::mem::take(s)),
                TokenKind::DecimalLit(s) => TokenKind::DecimalLit(std::mem::take(s)),
                TokenKind::Error(s) => TokenKind::Error(std::mem::take(s)),
                other => other.clone(),
            };
            Token::new(kind, span)
        } else {
            self.tokens[self.tokens.len() - 1].clone()
        }
    }

    pub(super) fn recover_member<T>(
        &mut self,
        member_start: usize,
        res: Result<T, ParserError>,
    ) -> Result<Option<T>, ParserError> {
        match res {
            Ok(val) => Ok(Some(val)),
            Err(err) => {
                if self.recovering {
                    self.recovered_errors.push(err);
                    self.synchronize_in_block(member_start);
                    Ok(None)
                } else {
                    Err(err)
                }
            }
        }
    }

    pub(super) fn expect(&mut self, expected_kind: TokenKind) -> Result<Token, ParserError> {
        let current = self.peek();
        if std::mem::discriminant(&current.kind) == std::mem::discriminant(&expected_kind) {
            Ok(self.advance())
        } else {
            Err(ParserError::UnexpectedToken {
                expected: format!("{:?}", expected_kind),
                found: current.kind.clone(),
                line: current.span.line as usize,
                col: current.span.column as usize,
            })
        }
    }

    pub(super) fn keyword_str(kind: &TokenKind) -> Option<&'static str> {
        match kind {
            TokenKind::State => Some("state"),
            TokenKind::From => Some("from"),
            TokenKind::Select => Some("select"),
            TokenKind::Elements => Some("elements"),
            TokenKind::Dataitem => Some("dataitem"),
            TokenKind::Guard => Some("guard"),
            TokenKind::Tier => Some("tier"),
            TokenKind::Params => Some("params"),
            TokenKind::Timeout => Some("timeout"),
            TokenKind::EscalateTo => Some("escalateTo"),
            TokenKind::Where => Some("where"),
            TokenKind::Relation => Some("relation"),
            TokenKind::Computed => Some("computed"),
            TokenKind::Key => Some("key"),
            TokenKind::In => Some("in"),
            TokenKind::Table => Some("table"),
            TokenKind::Page => Some("page"),
            TokenKind::View => Some("view"),
            TokenKind::Query => Some("query"),
            TokenKind::Report => Some("report"),
            TokenKind::ReportExtension => Some("reportextension"),
            TokenKind::Enum => Some("enum"),
            TokenKind::OrderBy => Some("orderBy"),
            TokenKind::GroupBy => Some("groupBy"),
            TokenKind::Having => Some("having"),
            TokenKind::Transition => Some("transition"),
            TokenKind::Codeunit => Some("codeunit"),
            TokenKind::Interface => Some("interface"),
            TokenKind::For => Some("for"),
            TokenKind::PrimaryKey => Some("primaryKey"),
            TokenKind::FlowFilter => Some("flowFilter"),
            TokenKind::ApprovalMatrix => Some("approvalMatrix"),
            TokenKind::Extends => Some("extends"),
            TokenKind::Implements => Some("implements"),
            TokenKind::Public => Some("public"),
            TokenKind::Private => Some("private"),
            TokenKind::Static => Some("static"),
            TokenKind::Function => Some("function"),
            TokenKind::Null => Some("null"),
            TokenKind::True => Some("true"),
            TokenKind::False => Some("false"),
            _ => None,
        }
    }

    pub(super) fn peek_ident_str(&self) -> Option<&str> {
        match &self.peek().kind {
            TokenKind::Ident(s) => Some(s.as_str()),
            other => Self::keyword_str(other),
        }
    }

    pub(super) fn peek_ident(&self) -> Option<String> {
        self.peek_ident_str().map(str::to_string)
    }

    pub(super) fn expect_ident(&mut self) -> Result<(String, Span), ParserError> {
        if let Some(kw) = Self::keyword_str(self.peek_kind()) {
            let tok = self.advance();
            Ok((kw.to_string(), tok.span))
        } else if matches!(self.peek_kind(), TokenKind::Ident(_)) {
            let tok = self.advance();
            let ident = match tok.kind {
                TokenKind::Ident(s) => s,
                _ => unreachable!(),
            };
            Ok((ident, tok.span))
        } else {
            let tok = self.peek().clone();
            Err(ParserError::UnexpectedToken {
                expected: "identifier".to_string(),
                found: tok.kind,
                line: tok.span.line as usize,
                col: tok.span.column as usize,
            })
        }
    }

    fn is_top_level_starter(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::At
                | TokenKind::Table
                | TokenKind::TableLogic
                | TokenKind::TableExtension
                | TokenKind::TableLogicExtension
                | TokenKind::StateMachine
                | TokenKind::StateMachineExtension
                | TokenKind::Codeunit
                | TokenKind::Interface
                | TokenKind::Enum
                | TokenKind::EnumExtension
                | TokenKind::PermissionSet
                | TokenKind::View
                | TokenKind::Query
                | TokenKind::Page
                | TokenKind::PageExtension
                | TokenKind::Report
                | TokenKind::ReportExtension
                | TokenKind::CustomMetadata
                | TokenKind::Job
                | TokenKind::WasmPlugin
        ) || matches!(kind, TokenKind::Ident(s) if s == "menu" || s == "navmenu")
    }

    pub(super) fn is_unambiguous_top_level_keyword(kind: &TokenKind) -> bool {
        matches!(
            kind,
            TokenKind::Codeunit
                | TokenKind::TableLogic
                | TokenKind::TableExtension
                | TokenKind::TableLogicExtension
                | TokenKind::PageExtension
                | TokenKind::StateMachine
                | TokenKind::StateMachineExtension
                | TokenKind::EnumExtension
                | TokenKind::PermissionSet
                | TokenKind::ReportExtension
                | TokenKind::CustomMetadata
                | TokenKind::WasmPlugin
        )
    }

    fn synchronize_top_level(&mut self, item_start_cursor: usize) {
        let mut brace_depth: isize = 0;
        let mut last_line = self.tokens.get(item_start_cursor).map(|t| t.span.line).unwrap_or(1);
        for tok in &self.tokens[item_start_cursor..self.cursor] {
            match tok.kind {
                TokenKind::OpenBrace => brace_depth += 1,
                TokenKind::CloseBrace => brace_depth -= 1,
                _ => {}
            }
            last_line = tok.span.line;
        }
        if self.cursor == item_start_cursor && self.peek_kind() != &TokenKind::Eof {
            let tok = self.advance();
            match tok.kind {
                TokenKind::OpenBrace => brace_depth += 1,
                TokenKind::CloseBrace => brace_depth -= 1,
                _ => {}
            }
            last_line = tok.span.line;
        }
        while self.peek_kind() != &TokenKind::Eof {
            if brace_depth <= 0 && Self::is_top_level_starter(self.peek_kind()) {
                break;
            }
            if Self::is_unambiguous_top_level_keyword(self.peek_kind())
                && self.peek().span.line >= last_line
            {
                break;
            }
            let tok = self.advance();
            last_line = tok.span.line;
            match tok.kind {
                TokenKind::OpenBrace => brace_depth += 1,
                TokenKind::CloseBrace => {
                    brace_depth -= 1;
                    if brace_depth <= 0 {
                        brace_depth = 0;
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn synchronize_in_block(&mut self, member_start_cursor: usize) {
        let mut brace_depth: isize = 0;
        let mut paren_depth: isize = 0;
        let mut last_line = self.peek().span.line;
        for tok in &self.tokens[member_start_cursor..self.cursor] {
            match tok.kind {
                TokenKind::OpenBrace => brace_depth += 1,
                TokenKind::CloseBrace => brace_depth -= 1,
                TokenKind::OpenParen => paren_depth += 1,
                TokenKind::CloseParen => paren_depth = (paren_depth - 1).max(0),
                _ => {}
            }
            last_line = tok.span.line;
        }
        // If we haven't consumed anything yet and we're at the enclosing block's closing brace
        // without opening a brace, let the outer loop handle CloseBrace; otherwise advance 1 token.
        if self.cursor == member_start_cursor
            && !matches!(self.peek_kind(), TokenKind::CloseBrace | TokenKind::Eof)
        {
            let tok = self.advance();
            last_line = tok.span.line;
            match tok.kind {
                TokenKind::OpenBrace => brace_depth += 1,
                TokenKind::CloseBrace => brace_depth -= 1,
                TokenKind::OpenParen => paren_depth += 1,
                TokenKind::CloseParen => paren_depth = (paren_depth - 1).max(0),
                TokenKind::Semicolon if brace_depth <= 0 => return,
                _ => {}
            }
        }
        while self.peek_kind() != &TokenKind::Eof {
            // Enclosing `}` always terminates recovery for the current member even if `(` wasn't closed.
            if brace_depth <= 0 && self.peek_kind() == &TokenKind::CloseBrace {
                break;
            }
            if Self::is_unambiguous_top_level_keyword(self.peek_kind())
                && self.peek().span.line > last_line
            {
                break;
            }
            if brace_depth <= 0
                && paren_depth <= 0
                && self.cursor > member_start_cursor
                && self.peek().span.line > last_line
                && self.peek_kind() != &TokenKind::OpenBrace
            {
                break;
            }
            let tok = self.advance();
            last_line = tok.span.line;
            match tok.kind {
                TokenKind::OpenParen => paren_depth += 1,
                TokenKind::CloseParen => paren_depth = (paren_depth - 1).max(0),
                TokenKind::OpenBrace => brace_depth += 1,
                TokenKind::CloseBrace => {
                    brace_depth -= 1;
                    if brace_depth <= 0 {
                        // Closed a nested brace block (e.g. a malformed field/trigger body); stop here
                        if self.peek_kind() == &TokenKind::Semicolon {
                            self.advance();
                        }
                        break;
                    }
                }
                TokenKind::Semicolon if brace_depth <= 0 && paren_depth <= 0 => break,
                _ => {}
            }
        }
    }

    pub fn parse_program(&mut self) -> Result<Program, ParserError> {
        let start_span = self.peek().span.clone();
        let mut items = Vec::new();

        while self.peek_kind() != &TokenKind::Eof {
            items.push(self.parse_item()?);
        }

        let end_span = self.peek().span.clone();
        Ok(Program {
            items,
            span: Span::new(start_span.start, end_span.end, start_span.line, start_span.column),
        })
    }

    /// Parse a full program collecting syntax errors and recovering to the next
    /// member inside tables or next top-level meta-object declaration so IDEs/LSPs
    /// get partial ASTs and multi-errors.
    pub fn parse_program_recovering(&mut self) -> (Program, Vec<ParserError>) {
        let start_span = self.peek().span.clone();
        let mut items = Vec::new();
        let mut errors = Vec::new();
        self.recovering = true;
        self.recovered_errors.clear();

        while self.peek_kind() != &TokenKind::Eof {
            let item_start = self.cursor;
            let err_before = self.recovered_errors.len();
            match self.parse_item() {
                Ok(item) => {
                    if self.recovered_errors.len() > err_before {
                        errors.extend(self.recovered_errors.drain(err_before..));
                    }
                    items.push(item);
                }
                Err(err) => {
                    if self.recovered_errors.len() > err_before {
                        errors.extend(self.recovered_errors.drain(err_before..));
                    }
                    errors.push(err);
                    self.synchronize_top_level(item_start);
                }
            }
        }
        if !self.recovered_errors.is_empty() {
            errors.append(&mut self.recovered_errors);
        }
        self.recovering = false;

        let end_span = self.peek().span.clone();
        (
            Program {
                items,
                span: Span::new(start_span.start, end_span.end, start_span.line, start_span.column),
            },
            errors,
        )
    }

    pub(super) fn parse_item(&mut self) -> Result<Item, ParserError> {
        let mut annotations = Vec::new();
        while self.peek_kind() == &TokenKind::At {
            annotations.push(self.parse_annotation()?);
        }

        match self.peek_kind() {
            TokenKind::Table => {
                let mut d = self.parse_table()?;
                d.annotations = annotations;
                Ok(Item::Table(d))
            }
            TokenKind::TableLogic => {
                let mut d = self.parse_table_logic()?;
                d.annotations = annotations;
                Ok(Item::TableLogic(d))
            }
            TokenKind::TableExtension => {
                let mut d = self.parse_table_ext()?;
                d.annotations = annotations;
                Ok(Item::TableExtension(d))
            }
            TokenKind::TableLogicExtension => {
                let mut d = self.parse_table_logic_ext()?;
                d.annotations = annotations;
                Ok(Item::TableLogicExtension(d))
            }
            TokenKind::StateMachine => {
                let mut d = self.parse_state_machine()?;
                d.annotations = annotations;
                Ok(Item::StateMachine(d))
            }
            TokenKind::StateMachineExtension => {
                let mut d = self.parse_state_machine_ext()?;
                d.annotations = annotations;
                Ok(Item::StateMachineExtension(d))
            }
            TokenKind::Codeunit => Ok(Item::Codeunit(self.parse_codeunit_with_annotations(annotations)?)),
            TokenKind::Interface => {
                let mut d = self.parse_interface()?;
                d.annotations = annotations;
                Ok(Item::Interface(d))
            }
            TokenKind::Enum => {
                let mut d = self.parse_enum()?;
                d.annotations = annotations;
                Ok(Item::Enum(d))
            }
            TokenKind::EnumExtension => {
                let mut d = self.parse_enum_ext()?;
                d.annotations = annotations;
                Ok(Item::EnumExtension(d))
            }
            TokenKind::PermissionSet => {
                let mut d = self.parse_permission_set()?;
                d.annotations = annotations;
                Ok(Item::PermissionSet(d))
            }
            TokenKind::View => {
                let mut d = self.parse_view()?;
                d.annotations = annotations;
                Ok(Item::View(d))
            }
            TokenKind::Query => {
                let mut d = self.parse_query()?;
                d.annotations = annotations;
                Ok(Item::Query(d))
            }
            TokenKind::Page => {
                let mut d = self.parse_page()?;
                d.annotations = annotations;
                Ok(Item::Page(d))
            }
            TokenKind::PageExtension => {
                let mut d = self.parse_page_ext()?;
                d.annotations = annotations;
                Ok(Item::PageExtension(d))
            }
            TokenKind::Ident(s) if s == "menu" || s == "navmenu" => {
                let mut d = self.parse_menu()?;
                d.annotations = annotations;
                Ok(Item::Menu(d))
            }
            TokenKind::Report => {
                let mut d = self.parse_report()?;
                d.annotations = annotations;
                Ok(Item::Report(d))
            }
            TokenKind::ReportExtension => {
                let mut d = self.parse_report_ext()?;
                d.annotations = annotations;
                Ok(Item::ReportExtension(d))
            }
            TokenKind::CustomMetadata => {
                let mut d = self.parse_custom_metadata()?;
                d.annotations = annotations;
                Ok(Item::CustomMetadata(d))
            }
            TokenKind::Job => {
                let mut d = self.parse_job()?;
                d.annotations = annotations;
                Ok(Item::Job(d))
            }
            TokenKind::WasmPlugin => {
                let mut d = self.parse_wasm_plugin()?;
                d.annotations = annotations;
                Ok(Item::WasmPlugin(d))
            }
            _ => Err(ParserError::UnexpectedToken {
                expected: "meta-object declaration (table, tablelogic, tableextension, tablelogicextension, statemachine, statemachineextension, codeunit, interface, enum, enumextension, page, pageextension, navmenu, permissionset, view, query, report, or custommetadata)".to_string(),
                found: self.peek_kind().clone(),
                line: self.peek().span.line as usize,
                col: self.peek().span.column as usize,
            }),
        }
    }


}

mod table;
mod codeunit;
mod state_machine;
mod query_view;
mod security_meta;
mod page;
mod report;
mod expr;
mod strict;

pub use strict::{
    parse_page_action_snippet, parse_page_control_snippet, parse_program_strict, parse_property_snippet,
    parse_single_expression, StrictParseError,
};
