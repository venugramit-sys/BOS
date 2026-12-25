use crate::token::{Span, Token, TokenKind};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LexerError {
    #[error("Unexpected character '{0}' at line {1}, col {2}")]
    UnexpectedChar(char, usize, usize),
    #[error("Unterminated string literal at line {0}, col {1}")]
    UnterminatedString(usize, usize),
    #[error("Invalid escape sequence '{0}' at line {1}, col {2}")]
    InvalidEscape(String, usize, usize),
    #[error("Integer literal out of 64-bit range at line {0}, col {1}")]
    NumericOverflow(usize, usize),
}

impl LexerError {
    pub fn line(&self) -> usize {
        match self {
            Self::UnexpectedChar(_, line, _)
            | Self::UnterminatedString(line, _)
            | Self::InvalidEscape(_, line, _)
            | Self::NumericOverflow(line, _) => *line,
        }
    }

    pub fn column(&self) -> usize {
        match self {
            Self::UnexpectedChar(_, _, col)
            | Self::UnterminatedString(_, col)
            | Self::InvalidEscape(_, _, col)
            | Self::NumericOverflow(_, col) => *col,
        }
    }

    pub fn hint(&self) -> Option<String> {
        match self {
            Self::UnexpectedChar(ch, _, _) => Some(format!(
                "Remove or escape the unsupported character '{}'.",
                ch
            )),
            Self::UnterminatedString(_, _) => Some(
                "Close the string with a matching quote (\" or ') or backtick (`).".to_string(),
            ),
            Self::InvalidEscape(seq, _, _) => Some(format!(
                "Fix the escape sequence '{}'. Valid hex escapes are \\xNN, \\uNNNN, or \\u{{...}}.",
                seq
            )),
            Self::NumericOverflow(_, _) => Some(
                "Integer literals must fit within signed 64-bit bounds; use a decimal literal or string for larger numbers.".to_string(),
            ),
        }
    }
}

pub struct Lexer<'a> {
    source: &'a str,
    cursor: usize,
    line: usize,
    col: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            source,
            cursor: 0,
            line: 1,
            col: 1,
        }
    }

    fn peek_byte(&self) -> Option<u8> {
        self.source.as_bytes().get(self.cursor).copied()
    }

    fn peek_next_byte(&self) -> Option<u8> {
        self.source.as_bytes().get(self.cursor + 1).copied()
    }

    #[inline]
    fn advance_ascii_byte(&mut self, b: u8) {
        self.cursor += 1;
        if b == b'\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        if let Some(b) = self.peek_byte() {
            if b < 0x80 {
                return Some(b as char);
            }
        }
        self.source.get(self.cursor..)?.chars().next()
    }

    fn advance(&mut self) -> Option<char> {
        if let Some(b) = self.peek_byte() {
            if b < 0x80 {
                self.advance_ascii_byte(b);
                return Some(b as char);
            }
        }
        if let Some(c) = self.source.get(self.cursor..)?.chars().next() {
            self.cursor += c.len_utf8();
            if c == '\n' {
                self.line += 1;
                self.col = 1;
            } else {
                self.col += 1;
            }
            Some(c)
        } else {
            None
        }
    }

    fn current_byte_offset(&self) -> usize {
        self.cursor.min(self.source.len())
    }

    fn save_pos(&self) -> (usize, usize, usize) {
        (self.cursor, self.line, self.col)
    }

    fn restore_pos(&mut self, pos: (usize, usize, usize)) {
        self.cursor = pos.0;
        self.line = pos.1;
        self.col = pos.2;
    }

    /// `/` starts a regex after an operator or a keyword, and divides after a value.
    fn regex_allowed(kind: &TokenKind) -> bool {
        match kind {
            TokenKind::Ident(name) => matches!(
                name.as_str(),
                "return"
                    | "throw"
                    | "case"
                    | "typeof"
                    | "void"
                    | "delete"
                    | "in"
                    | "of"
                    | "await"
                    | "yield"
                    | "instanceof"
                    | "new"
            ),
            TokenKind::In
            | TokenKind::Return
            | TokenKind::If
            | TokenKind::Else
            | TokenKind::OpenBrace
            | TokenKind::CloseBrace
            | TokenKind::OpenParen
            | TokenKind::OpenBracket
            | TokenKind::Comma
            | TokenKind::Semicolon
            | TokenKind::Colon
            | TokenKind::Assign
            | TokenKind::Eq
            | TokenKind::NotEq
            | TokenKind::Lt
            | TokenKind::Lte
            | TokenKind::Gt
            | TokenKind::Gte
            | TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Star
            | TokenKind::Not
            | TokenKind::Question
            | TokenKind::And
            | TokenKind::Or
            | TokenKind::Arrow => true,
            _ => false,
        }
    }

    /// Consume `/pattern/flags` when it is closed before a newline. Restore the cursor otherwise.
    fn try_consume_regex(&mut self) -> bool {
        let saved = self.save_pos();
        self.advance();
        let mut in_class = false;
        while let Some(ch) = self.peek() {
            if ch == '\n' {
                self.restore_pos(saved);
                return false;
            }
            self.advance();
            if ch == '\\' {
                if self.peek().is_some() {
                    self.advance();
                }
                continue;
            }
            if ch == '[' && !in_class {
                in_class = true;
                continue;
            }
            if ch == ']' && in_class {
                in_class = false;
                continue;
            }
            if ch == '/' && !in_class {
                while let Some(flag) = self.peek() {
                    if flag.is_ascii_alphabetic() {
                        self.advance();
                    } else {
                        break;
                    }
                }
                return true;
            }
        }
        self.restore_pos(saved);
        false
    }

    pub fn tokenize(&mut self) -> Result<Vec<Token>, LexerError> {
        let (tokens, mut errors) = self.tokenize_inner(false, false);
        if !errors.is_empty() {
            Err(errors.remove(0))
        } else {
            Ok(tokens)
        }
    }

    /// Lex the full source even when lexical errors occur, collecting every error
    /// and emitting [`TokenKind::Error`] placeholders so LSP/IDE passes can keep going.
    pub fn tokenize_lossy(&mut self) -> (Vec<Token>, Vec<LexerError>) {
        self.tokenize_inner(true, false)
    }

    /// Parser-optimized lexing: skips tokenizing the interior of `{ ... }` JS/TS procedure,
    /// trigger, guard, and validation bodies across `codeunit`, `tablelogic`, `tablelogicextension`,
    /// `table`, `page`, `report`, and `statemachine` objects, emitting only `{` and `}` spans so
    /// `Parser::with_source` slices `Block.raw_source` without allocating inner JS token `String`s.
    pub fn tokenize_for_parser(&mut self) -> Result<Vec<Token>, LexerError> {
        let (tokens, mut errors) = self.tokenize_inner(false, true);
        if !errors.is_empty() {
            Err(errors.remove(0))
        } else {
            Ok(tokens)
        }
    }

    /// Lossy variant of [`Lexer::tokenize_for_parser`] for LSP and `bosc check`.
    pub fn tokenize_for_parser_lossy(&mut self) -> (Vec<Token>, Vec<LexerError>) {
        self.tokenize_inner(true, true)
    }

    fn skip_line_comment_fast(&mut self) {
        let bytes = self.source.as_bytes();
        while self.cursor < bytes.len() {
            let b = bytes[self.cursor];
            self.cursor += 1;
            if b == b'\n' {
                self.line += 1;
                self.col = 1;
                break;
            } else if (b & 0xC0) != 0x80 {
                self.col += 1;
            }
        }
    }

    fn skip_block_comment_fast(&mut self) {
        let bytes = self.source.as_bytes();
        self.cursor += 2; // consume '/' and '*'
        self.col += 2;
        while self.cursor < bytes.len() {
            let b = bytes[self.cursor];
            if b == b'*' && bytes.get(self.cursor + 1) == Some(&b'/') {
                self.cursor += 2;
                self.col += 2;
                break;
            }
            self.cursor += 1;
            if b == b'\n' {
                self.line += 1;
                self.col = 1;
            } else if (b & 0xC0) != 0x80 {
                self.col += 1;
            }
        }
    }

    fn tokenize_inner(&mut self, lossy: bool, skip_raw_js_bodies: bool) -> (Vec<Token>, Vec<LexerError>) {
        let bytes = self.source.as_bytes();
        let mut tokens = Vec::with_capacity((bytes.len() / 6).max(16));
        let mut errors = Vec::new();
        let mut brace_depth = 0usize;
        let mut paren_depth = 0usize;
        let mut top_raw_js = false;
        let mut after_prop_sep = false;
        #[derive(Clone, Copy)]
        struct TriggerJsHeader {
            saw_paren: bool,
            require_paren: bool,
        }
        let mut pending_trigger: Option<TriggerJsHeader> = None;
        let mut scratch = String::new();

        while let Some(b0) = self.peek_byte() {
            // Fast ASCII whitespace & comments skipping
            if b0 < 0x80 && b0.is_ascii_whitespace() {
                while self.cursor < bytes.len() {
                    let b = bytes[self.cursor];
                    if b < 0x80 && b.is_ascii_whitespace() {
                        self.advance_ascii_byte(b);
                    } else {
                        break;
                    }
                }
                continue;
            }

            if b0 == b'/' {
                let b1 = self.peek_next_byte();
                if b1 == Some(b'/') {
                    self.skip_line_comment_fast();
                    continue;
                } else if b1 == Some(b'*') {
                    self.skip_block_comment_fast();
                    continue;
                }
            }

            let c = if b0 < 0x80 {
                b0 as char
            } else {
                match self.peek() {
                    Some(ch) => {
                        if ch.is_whitespace() {
                            self.advance();
                            continue;
                        }
                        ch
                    }
                    None => break,
                }
            };

            let start_pos = self.current_byte_offset();
            let start_line = self.line;
            let start_col = self.col;

            // Identifiers and Keywords (ASCII byte fast path with seamless Unicode fallback)
            if (b0 < 0x80 && (b0.is_ascii_alphabetic() || b0 == b'_' || b0 == b'$'))
                || (b0 >= 0x80 && c.is_alphabetic())
            {
                while self.cursor < bytes.len() {
                    let b = bytes[self.cursor];
                    if b < 0x80 && (b.is_ascii_alphanumeric() || b == b'_' || b == b'$') {
                        self.cursor += 1;
                        self.col += 1;
                    } else {
                        break;
                    }
                }
                if self.peek_byte().is_some_and(|b| b >= 0x80) {
                    while let Some(ch) = self.peek() {
                        if ch.is_alphanumeric() || ch == '_' || ch == '$' {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                }

                let end_pos = self.current_byte_offset();
                let ident_slice = &self.source[start_pos..end_pos];
                let mut next_trigger = if paren_depth > 0 { pending_trigger } else { None };
                let kind = match ident_slice {
                    "table" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::Table
                    }
                    "tableextension" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::TableExtension
                    }
                    "tablelogic" => {
                        if brace_depth == 0 {
                            top_raw_js = true;
                        }
                        TokenKind::TableLogic
                    }
                    "tablelogicextension" => {
                        if brace_depth == 0 {
                            top_raw_js = true;
                        }
                        TokenKind::TableLogicExtension
                    }
                    "statemachine" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::StateMachine
                    }
                    "statemachineextension" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::StateMachineExtension
                    }
                    "codeunit" => {
                        if brace_depth == 0 {
                            top_raw_js = true;
                        }
                        TokenKind::Codeunit
                    }
                    "interface" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::Interface
                    }
                    "enum" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::Enum
                    }
                    "enumextension" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::EnumExtension
                    }
                    "page" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::Page
                    }
                    "pageextension" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::PageExtension
                    }
                    "view" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::View
                    }
                    "query" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::Query
                    }
                    "report" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::Report
                    }
                    "reportextension" => {
                        if brace_depth == 0 {
                            top_raw_js = false;
                        }
                        TokenKind::ReportExtension
                    }
                    "custommetadata" => TokenKind::CustomMetadata,
                    "job" => TokenKind::Job,
                    "wasmplugin" => TokenKind::WasmPlugin,
                    "permissionset" => TokenKind::PermissionSet,
                    "elements" => TokenKind::Elements,
                    "dataitem" => TokenKind::Dataitem,
                    "select" => TokenKind::Select,
                    "from" => TokenKind::From,
                    "leftJoin" => TokenKind::LeftJoin,
                    "innerJoin" => TokenKind::InnerJoin,
                    "groupBy" => TokenKind::GroupBy,
                    "having" => TokenKind::Having,
                    "orderBy" => TokenKind::OrderBy,
                    "extends" => TokenKind::Extends,
                    "implements" => TokenKind::Implements,
                    "for" => TokenKind::For,
                    "state" => TokenKind::State,
                    "transition" => TokenKind::Transition,
                    "guard" => {
                        if skip_raw_js_bodies
                            && !top_raw_js
                            && brace_depth >= 2
                            && paren_depth == 0
                            && !after_prop_sep
                        {
                            next_trigger = Some(TriggerJsHeader {
                                saw_paren: false,
                                require_paren: false,
                            });
                        }
                        TokenKind::Guard
                    }
                    "approvalMatrix" => TokenKind::ApprovalMatrix,
                    "tier" => TokenKind::Tier,
                    "params" => TokenKind::Params,
                    "timeout" => TokenKind::Timeout,
                    "escalateTo" => TokenKind::EscalateTo,
                    "primaryKey" => TokenKind::PrimaryKey,
                    "key" => TokenKind::Key,
                    "relation" => TokenKind::Relation,
                    "computed" => TokenKind::Computed,
                    "FlowFilter" => TokenKind::FlowFilter,
                    "where" => TokenKind::Where,
                    "in" => TokenKind::In,
                    "true" => TokenKind::True,
                    "false" => TokenKind::False,
                    "null" => TokenKind::Null,
                    "public" => TokenKind::Public,
                    "private" => TokenKind::Private,
                    "static" => TokenKind::Static,
                    "function" => TokenKind::Function,
                    "return" => TokenKind::Return,
                    "if" => TokenKind::If,
                    "else" => TokenKind::Else,
                    _ => {
                        if skip_raw_js_bodies
                            && !top_raw_js
                            && brace_depth >= 1
                            && paren_depth == 0
                            && !after_prop_sep
                        {
                            if matches!(
                                ident_slice,
                                "onTransition"
                                    | "effect"
                                    | "onAction"
                                    | "onClick"
                                    | "onOpenPage"
                                    | "onAfterGetRecord"
                                    | "onAfterGetCurrRecord"
                                    | "onClosePage"
                                    | "onQueryClosePage"
                                    | "onNewRecord"
                                    | "onInsertRecord"
                                    | "onModifyRecord"
                                    | "onDeleteRecord"
                                    | "onValidate"
                                    | "onLookup"
                                    | "onAssistEdit"
                                    | "onDrillDown"
                                    | "onInsert"
                                    | "onModify"
                                    | "onDelete"
                                    | "onRename"
                                    | "onInitReport"
                                    | "onPreReport"
                                    | "onPostReport"
                                    | "onPreDataItem"
                                    | "onPostDataItem"
                                    | "onRun"
                            ) {
                                next_trigger = Some(TriggerJsHeader {
                                    saw_paren: false,
                                    require_paren: false,
                                });
                            } else if ((ident_slice == "validate" || ident_slice == "run") && brace_depth >= 2)
                                || (ident_slice.starts_with("on")
                                    && ident_slice.as_bytes().get(2).is_some_and(u8::is_ascii_uppercase))
                            {
                                next_trigger = Some(TriggerJsHeader {
                                    saw_paren: false,
                                    require_paren: true,
                                });
                            }
                        }
                        TokenKind::Ident(ident_slice.to_string())
                    }
                };

                pending_trigger = next_trigger;
                after_prop_sep = false;
                tokens.push(Token::new(kind, Span::from_usize(start_pos, end_pos, start_line, start_col)));
                continue;
            }

            // String and template literals (chunked ASCII slice copy fast path + ${...} template tracking)
            if b0 == b'"' || b0 == b'\'' || b0 == b'`' {
                let mut string_val = String::new();
                let mut escape_err: Option<LexerError> = None;
                let terminated = if b0 == b'`' {
                    self.advance_ascii_byte(b'`');
                    self.consume_template_body(&mut string_val, &mut escape_err)
                } else {
                    let quote_byte = b0;
                    self.advance_ascii_byte(quote_byte);
                    self.consume_quoted_body(quote_byte, &mut string_val, &mut escape_err)
                };

                if let Some(err) = escape_err {
                    errors.push(err);
                    if !lossy {
                        return (tokens, errors);
                    }
                }

                if !terminated {
                    let err = LexerError::UnterminatedString(start_line, start_col);
                    errors.push(err);
                    if !lossy {
                        return (tokens, errors);
                    }
                    let end_pos = self.current_byte_offset();
                    tokens.push(Token::new(
                        TokenKind::Error("unterminated string".to_string()),
                        Span::from_usize(start_pos, end_pos, start_line, start_col),
                    ));
                    continue;
                }

                if paren_depth == 0 {
                    pending_trigger = None;
                }
                after_prop_sep = false;
                let end_pos = self.current_byte_offset();
                tokens.push(Token::new(
                    TokenKind::StringLit(string_val),
                    Span::from_usize(start_pos, end_pos, start_line, start_col),
                ));
                continue;
            }

            // Numeric literals (exact IntLit / DecimalLit with optional scientific notation)
            if b0.is_ascii_digit() {
                let mut is_decimal = false;
                let mut has_underscore = false;

                while self.cursor < bytes.len() {
                    let b = bytes[self.cursor];
                    if b.is_ascii_digit() {
                        self.cursor += 1;
                        self.col += 1;
                    } else if b == b'_' {
                        has_underscore = true;
                        self.cursor += 1;
                        self.col += 1;
                    } else if b == b'.'
                        && !is_decimal
                        && bytes.get(self.cursor + 1).is_some_and(|p| p.is_ascii_digit())
                    {
                        is_decimal = true;
                        self.cursor += 1;
                        self.col += 1;
                    } else if (b == b'e' || b == b'E')
                        && (bytes.get(self.cursor + 1).is_some_and(|p| p.is_ascii_digit())
                            || (bytes.get(self.cursor + 1).is_some_and(|p| *p == b'+' || *p == b'-')
                                && bytes.get(self.cursor + 2).is_some_and(|p| p.is_ascii_digit())))
                    {
                        is_decimal = true;
                        self.cursor += 1;
                        self.col += 1;
                        if matches!(bytes.get(self.cursor), Some(b'+') | Some(b'-')) {
                            self.cursor += 1;
                            self.col += 1;
                        }
                    } else {
                        break;
                    }
                }

                let end_pos = self.current_byte_offset();
                let raw_num = &self.source[start_pos..end_pos];
                let clean_owned: String;
                let clean_num: &str = if has_underscore {
                    clean_owned = raw_num.chars().filter(|&ch| ch != '_').collect::<String>();
                    &clean_owned
                } else {
                    raw_num
                };

                let kind = if is_decimal {
                    TokenKind::DecimalLit(clean_num.to_string())
                } else {
                    match clean_num.parse::<i64>() {
                        Ok(val) => TokenKind::IntLit(val),
                        Err(_) => {
                            let err = LexerError::NumericOverflow(start_line, start_col);
                            errors.push(err);
                            if !lossy {
                                return (tokens, errors);
                            }
                            TokenKind::Error("numeric overflow".to_string())
                        }
                    }
                };

                tokens.push(Token::new(kind, Span::from_usize(start_pos, end_pos, start_line, start_col)));
                continue;
            }

            // Two-character symbols
            let next_byte = self.peek_next_byte();
            let two_char = match (b0, next_byte) {
                (b'.', Some(b'.')) => Some(TokenKind::DotDot),
                (b'=', Some(b'=')) => Some(TokenKind::Eq),
                (b'!', Some(b'=')) => Some(TokenKind::NotEq),
                (b'<', Some(b'=')) => Some(TokenKind::Lte),
                (b'>', Some(b'=')) => Some(TokenKind::Gte),
                (b'&', Some(b'&')) => Some(TokenKind::And),
                (b'|', Some(b'|')) => Some(TokenKind::Or),
                (b'=', Some(b'>')) => Some(TokenKind::Arrow),
                _ => None,
            };

            if let Some(kind) = two_char {
                self.cursor += 2;
                self.col += 2;
                let end_pos = self.current_byte_offset();
                tokens.push(Token::new(kind, Span::from_usize(start_pos, end_pos, start_line, start_col)));
                continue;
            }

            // A regex is one token, so `{` and `}` inside it do not open or close an event.
            if b0 == b'/' {
                let allowed = tokens
                    .last()
                    .map(|token| Self::regex_allowed(&token.kind))
                    .unwrap_or(true);
                if allowed && self.try_consume_regex() {
                    let end_pos = self.current_byte_offset();
                    let lit = self.source[start_pos..end_pos].to_string();
                    tokens.push(Token::new(
                        TokenKind::StringLit(lit),
                        Span::from_usize(start_pos, end_pos, start_line, start_col),
                    ));
                    continue;
                }
            }

            // Single-character symbols
            let mut next_after_sep = false;
            let single = match b0 {
                b'{' => {
                    let is_trigger_js = skip_raw_js_bodies
                        && paren_depth == 0
                        && pending_trigger
                            .is_some_and(|hdr| !hdr.require_paren || hdr.saw_paren);
                    let is_top_js =
                        skip_raw_js_bodies && top_raw_js && brace_depth == 1 && paren_depth == 0;
                    if is_top_js || is_trigger_js {
                        pending_trigger = None;
                        after_prop_sep = false;
                        self.advance_ascii_byte(b'{');
                        let open_end = self.current_byte_offset();
                        tokens.push(Token::new(
                            TokenKind::OpenBrace,
                            Span::from_usize(start_pos, open_end, start_line, start_col),
                        ));
                        if let Some(close_span) =
                            self.scan_raw_js_body(&mut scratch, &mut errors, lossy)
                        {
                            tokens.push(Token::new(TokenKind::CloseBrace, close_span));
                        } else if !lossy && !errors.is_empty() {
                            return (tokens, errors);
                        }
                        continue;
                    }
                    pending_trigger = None;
                    brace_depth += 1;
                    Some(TokenKind::OpenBrace)
                }
                b'}' => {
                    pending_trigger = None;
                    brace_depth = brace_depth.saturating_sub(1);
                    if brace_depth == 0 {
                        top_raw_js = false;
                        paren_depth = 0;
                    }
                    Some(TokenKind::CloseBrace)
                }
                b'(' => {
                    paren_depth += 1;
                    if paren_depth == 1 {
                        if let Some(ref mut hdr) = pending_trigger {
                            hdr.saw_paren = true;
                        }
                    }
                    next_after_sep = true;
                    Some(TokenKind::OpenParen)
                }
                b')' => {
                    paren_depth = paren_depth.saturating_sub(1);
                    Some(TokenKind::CloseParen)
                }
                b'[' => Some(TokenKind::OpenBracket),
                b']' => Some(TokenKind::CloseBracket),
                b':' => {
                    next_after_sep = true;
                    Some(TokenKind::Colon)
                }
                b';' => {
                    if brace_depth == 0 {
                        top_raw_js = false;
                    }
                    Some(TokenKind::Semicolon)
                }
                b',' => {
                    next_after_sep = true;
                    Some(TokenKind::Comma)
                }
                b'.' => {
                    next_after_sep = true;
                    Some(TokenKind::Dot)
                }
                b'=' => {
                    next_after_sep = true;
                    Some(TokenKind::Assign)
                }
                b'<' => Some(TokenKind::Lt),
                b'>' => Some(TokenKind::Gt),
                b'!' => Some(TokenKind::Not),
                b'+' => Some(TokenKind::Plus),
                b'-' => Some(TokenKind::Minus),
                b'*' => Some(TokenKind::Star),
                b'/' => Some(TokenKind::Slash),
                b'@' => Some(TokenKind::At),
                b'?' => Some(TokenKind::Question),
                b'$' => Some(TokenKind::Dollar),
                b'%' => Some(TokenKind::Percent),
                b'|' => Some(TokenKind::Pipe),
                b'&' => Some(TokenKind::Ampersand),
                b'^' => Some(TokenKind::Caret),
                b'~' => Some(TokenKind::Tilde),
                _ => None,
            };

            if let Some(kind) = single {
                if !matches!(
                    kind,
                    TokenKind::OpenBrace
                        | TokenKind::CloseBrace
                        | TokenKind::OpenParen
                        | TokenKind::CloseParen
                ) && paren_depth == 0
                {
                    pending_trigger = None;
                }
                after_prop_sep = next_after_sep;
                self.advance_ascii_byte(b0);
                let end_pos = self.current_byte_offset();
                tokens.push(Token::new(kind, Span::from_usize(start_pos, end_pos, start_line, start_col)));
                continue;
            }

            let err = LexerError::UnexpectedChar(c, start_line, start_col);
            errors.push(err);
            if !lossy {
                return (tokens, errors);
            }
            self.advance();
            let end_pos = self.current_byte_offset();
            tokens.push(Token::new(
                TokenKind::Error(c.to_string()),
                Span::from_usize(start_pos, end_pos, start_line, start_col),
            ));
        }

        let eof_pos = self.current_byte_offset();
        tokens.push(Token::new(TokenKind::Eof, Span::from_usize(eof_pos, eof_pos, self.line, self.col)));
        (tokens, errors)
    }

    fn consume_escape(&mut self, out: &mut String, escape_err: &mut Option<LexerError>) {
        let esc_line = self.line;
        let esc_col = self.col;
        let Some(escaped) = self.peek() else {
            return;
        };
        self.advance();
        match escaped {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            '`' => out.push('`'),
            '$' => out.push('$'),
            '0' => out.push('\0'),
            '\n' => {}
            '\r' => {
                if self.peek() == Some('\n') {
                    self.advance();
                }
            }
            'x' => {
                if let Some(ch) = self.read_hex_escape(2) {
                    out.push(ch);
                } else {
                    if escape_err.is_none() {
                        *escape_err = Some(LexerError::InvalidEscape("\\x".to_string(), esc_line, esc_col));
                    }
                    out.push('x');
                }
            }
            'u' => {
                if self.peek() == Some('{') {
                    self.advance();
                    let mut hex = String::new();
                    while let Some(c) = self.peek() {
                        if c == '}' {
                            break;
                        }
                        if c.is_ascii_hexdigit() && hex.len() < 6 {
                            hex.push(c);
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    if self.peek() == Some('}') && !hex.is_empty() {
                        self.advance();
                        if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            out.push(ch);
                            return;
                        }
                    }
                    if escape_err.is_none() {
                        *escape_err = Some(LexerError::InvalidEscape("\\u{...}".to_string(), esc_line, esc_col));
                    }
                    out.push('u');
                } else if let Some(ch) = self.read_hex_escape(4) {
                    out.push(ch);
                } else {
                    if escape_err.is_none() {
                        *escape_err = Some(LexerError::InvalidEscape("\\u".to_string(), esc_line, esc_col));
                    }
                    out.push('u');
                }
            }
            other => out.push(other),
        }
    }

    fn read_hex_escape(&mut self, digits: usize) -> Option<char> {
        let saved = self.save_pos();
        let mut hex = String::with_capacity(digits);
        for _ in 0..digits {
            match self.peek() {
                Some(c) if c.is_ascii_hexdigit() => {
                    hex.push(c);
                    self.advance();
                }
                _ => {
                    self.restore_pos(saved);
                    return None;
                }
            }
        }
        let code = u32::from_str_radix(&hex, 16).ok()?;
        match char::from_u32(code) {
            Some(ch) => Some(ch),
            None => {
                self.restore_pos(saved);
                None
            }
        }
    }

    fn consume_quoted_body(
        &mut self,
        quote_byte: u8,
        out: &mut String,
        escape_err: &mut Option<LexerError>,
    ) -> bool {
        let bytes = self.source.as_bytes();
        while self.cursor < bytes.len() {
            let run_start = self.cursor;
            while self.cursor < bytes.len() {
                let b = bytes[self.cursor];
                if b < 0x80 && b != quote_byte && b != b'\\' && b != b'\n' {
                    self.cursor += 1;
                } else {
                    break;
                }
            }
            if self.cursor > run_start {
                self.col += self.cursor - run_start;
                out.push_str(&self.source[run_start..self.cursor]);
            }

            let Some(ch) = self.peek() else {
                break;
            };
            if ch as u32 == quote_byte as u32 {
                self.advance_ascii_byte(quote_byte);
                return true;
            } else if ch == '\\' {
                self.advance_ascii_byte(b'\\');
                self.consume_escape(out, escape_err);
            } else {
                out.push(ch);
                self.advance();
            }
        }
        false
    }

    fn consume_template_body(
        &mut self,
        out: &mut String,
        escape_err: &mut Option<LexerError>,
    ) -> bool {
        let bytes = self.source.as_bytes();
        while self.cursor < bytes.len() {
            let run_start = self.cursor;
            while self.cursor < bytes.len() {
                let b = bytes[self.cursor];
                if b < 0x80 && b != b'`' && b != b'\\' && b != b'$' && b != b'\n' {
                    self.cursor += 1;
                } else {
                    break;
                }
            }
            if self.cursor > run_start {
                self.col += self.cursor - run_start;
                out.push_str(&self.source[run_start..self.cursor]);
            }

            let Some(ch) = self.peek() else {
                break;
            };
            if ch == '`' {
                self.advance_ascii_byte(b'`');
                return true;
            } else if ch == '\\' {
                self.advance_ascii_byte(b'\\');
                self.consume_escape(out, escape_err);
            } else if ch == '$' && self.peek_next_byte() == Some(b'{') {
                self.advance_ascii_byte(b'$');
                self.advance_ascii_byte(b'{');
                out.push_str("${");
                if !self.consume_template_expr(out, escape_err) {
                    return false;
                }
            } else {
                out.push(ch);
                self.advance();
            }
        }
        false
    }

    fn consume_template_expr(
        &mut self,
        out: &mut String,
        escape_err: &mut Option<LexerError>,
    ) -> bool {
        let mut depth = 1usize;
        let mut regex_ok = true;
        while let Some(ch) = self.peek() {
            match ch {
                '{' => {
                    depth += 1;
                    regex_ok = true;
                    out.push('{');
                    self.advance_ascii_byte(b'{');
                }
                '}' => {
                    depth -= 1;
                    regex_ok = true;
                    out.push('}');
                    self.advance_ascii_byte(b'}');
                    if depth == 0 {
                        return true;
                    }
                }
                '"' | '\'' => {
                    let q = ch as u8;
                    regex_ok = false;
                    out.push(ch);
                    self.advance_ascii_byte(q);
                    if !self.consume_quoted_body(q, out, escape_err) {
                        return false;
                    }
                    out.push(ch);
                }
                '`' => {
                    regex_ok = false;
                    out.push('`');
                    self.advance_ascii_byte(b'`');
                    if !self.consume_template_body(out, escape_err) {
                        return false;
                    }
                    out.push('`');
                }
                '/' if self.peek_next_byte() == Some(b'/') => {
                    let start = self.cursor;
                    self.skip_line_comment_fast();
                    out.push_str(&self.source[start..self.cursor]);
                }
                '/' if self.peek_next_byte() == Some(b'*') => {
                    let start = self.cursor;
                    self.skip_block_comment_fast();
                    out.push_str(&self.source[start..self.cursor]);
                }
                '/' if regex_ok => {
                    let start = self.cursor;
                    if self.try_consume_regex() {
                        out.push_str(&self.source[start..self.cursor]);
                        regex_ok = false;
                    } else {
                        out.push('/');
                        self.advance_ascii_byte(b'/');
                        regex_ok = true;
                    }
                }
                _ if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' => {
                    let id_start = self.cursor;
                    self.advance_ascii_byte(ch as u8);
                    while let Some(next_ch) = self.peek() {
                        if next_ch.is_alphanumeric() || next_ch == '_' || next_ch == '$' {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    let word = &self.source[id_start..self.cursor];
                    out.push_str(word);
                    regex_ok = matches!(
                        word,
                        "return"
                            | "typeof"
                            | "void"
                            | "delete"
                            | "in"
                            | "instanceof"
                            | "throw"
                            | "case"
                            | "await"
                            | "yield"
                            | "new"
                            | "else"
                    );
                }
                _ => {
                    if !ch.is_whitespace() {
                        regex_ok = matches!(
                            ch,
                            '(' | '[' | ',' | ';' | ':' | '=' | '!' | '?' | '+' | '-' | '*'
                                | '%' | '&' | '|' | '^' | '~' | '<' | '>'
                        );
                    }
                    out.push(ch);
                    self.advance();
                }
            }
        }
        false
    }

    /// Scans an embedded TypeScript/JavaScript body inside `codeunit`, `tablelogic`, or
    /// `tablelogicextension` after its opening `{` up to the matching `}`, returning that closing
    /// `}` token's `Span` without allocating inner JS/TS tokens.
    fn scan_raw_js_body(
        &mut self,
        scratch: &mut String,
        errors: &mut Vec<LexerError>,
        lossy: bool,
    ) -> Option<Span> {
        let mut js_depth = 1usize;
        let mut regex_ok = true;
        while let Some(b0) = self.peek_byte() {
            if b0 < 0x80 && b0.is_ascii_whitespace() {
                self.advance_ascii_byte(b0);
                continue;
            }
            if b0 == b'/' {
                let b1 = self.peek_next_byte();
                if b1 == Some(b'/') {
                    self.skip_line_comment_fast();
                    continue;
                }
                if b1 == Some(b'*') {
                    self.skip_block_comment_fast();
                    continue;
                }
                if regex_ok && self.try_consume_regex() {
                    regex_ok = false;
                    continue;
                }
                self.advance_ascii_byte(b'/');
                regex_ok = true;
                continue;
            }
            if b0 == b'"' || b0 == b'\'' || b0 == b'`' {
                let s_line = self.line;
                let s_col = self.col;
                scratch.clear();
                let mut escape_err: Option<LexerError> = None;
                let terminated = if b0 == b'`' {
                    self.advance_ascii_byte(b'`');
                    self.consume_template_body(scratch, &mut escape_err)
                } else {
                    self.advance_ascii_byte(b0);
                    self.consume_quoted_body(b0, scratch, &mut escape_err)
                };
                if let Some(err) = escape_err {
                    errors.push(err);
                    if !lossy {
                        return None;
                    }
                }
                if !terminated {
                    errors.push(LexerError::UnterminatedString(s_line, s_col));
                    return None;
                }
                regex_ok = false;
                continue;
            }
            if b0 == b'{' {
                js_depth += 1;
                self.advance_ascii_byte(b'{');
                regex_ok = true;
                continue;
            }
            if b0 == b'}' {
                js_depth -= 1;
                if js_depth == 0 {
                    let s_pos = self.cursor;
                    let s_line = self.line;
                    let s_col = self.col;
                    self.advance_ascii_byte(b'}');
                    let e_pos = self.current_byte_offset();
                    return Some(Span::from_usize(s_pos, e_pos, s_line, s_col));
                }
                self.advance_ascii_byte(b'}');
                regex_ok = true;
                continue;
            }
            if b0.is_ascii_alphabetic() || b0 == b'_' || b0 == b'$' {
                let id_start = self.cursor;
                self.advance_ascii_byte(b0);
                while let Some(b) = self.peek_byte() {
                    if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' {
                        self.advance_ascii_byte(b);
                    } else {
                        break;
                    }
                }
                let word = &self.source[id_start..self.cursor];
                regex_ok = matches!(
                    word,
                    "return"
                        | "typeof"
                        | "void"
                        | "delete"
                        | "in"
                        | "instanceof"
                        | "throw"
                        | "case"
                        | "await"
                        | "yield"
                        | "new"
                        | "else"
                );
                continue;
            }
            if b0 < 0x80 {
                self.advance_ascii_byte(b0);
                regex_ok = matches!(
                    b0,
                    b'(' | b'[' | b',' | b';' | b':' | b'=' | b'!' | b'?' | b'+' | b'-'
                        | b'*' | b'%' | b'&' | b'|' | b'^' | b'~' | b'<' | b'>'
                );
            } else {
                self.advance();
                regex_ok = false;
            }
        }
        None
    }
}
