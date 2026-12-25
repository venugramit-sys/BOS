use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub column: u32,
}

impl Span {
    pub const fn new(start: u32, end: u32, line: u32, column: u32) -> Self {
        Self { start, end, line, column }
    }

    pub fn from_usize(start: usize, end: usize, line: usize, column: usize) -> Self {
        Self {
            start: start.min(u32::MAX as usize) as u32,
            end: end.min(u32::MAX as usize) as u32,
            line: line.min(u32::MAX as usize) as u32,
            column: column.min(u32::MAX as usize) as u32,
        }
    }

    pub const fn byte_range(self) -> std::ops::Range<usize> {
        self.start as usize..self.end as usize
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TokenKind {
    // Keywords
    Table,
    TableExtension,
    TableLogic,
    TableLogicExtension,
    StateMachine,
    StateMachineExtension,
    Codeunit,
    Interface,
    Enum,
    EnumExtension,
    Page,
    PageExtension,
    View,
    Query,
    Report,
    ReportExtension,
    CustomMetadata,
    Job,
    WasmPlugin,
    PermissionSet,
    Elements,
    Dataitem,
    Select,
    From,
    LeftJoin,
    InnerJoin,
    GroupBy,
    Having,
    OrderBy,
    Extends,
    Implements,
    For,
    State,
    Transition,
    Guard,
    ApprovalMatrix,
    Tier,
    Params,
    Timeout,
    EscalateTo,
    PrimaryKey,
    Key,
    Relation,
    Computed,
    FlowFilter,
    Where,
    In,
    True,
    False,
    Null,
    Public,
    Private,
    Static,
    Function,
    Return,
    If,
    Else,

    // Identifiers and Literals
    Ident(String),
    StringLit(String),
    IntLit(i64),
    DecimalLit(String),

    // Symbols & Operators
    OpenBrace,      // {
    CloseBrace,     // }
    OpenParen,      // (
    CloseParen,     // )
    OpenBracket,    // [
    CloseBracket,   // ]
    Colon,          // :
    Semicolon,      // ;
    Comma,          // ,
    Dot,            // .
    DotDot,         // ..
    Assign,         // =
    Eq,             // ==
    NotEq,          // !=
    Lt,             // <
    Lte,            // <=
    Gt,             // >
    Gte,            // >=
    And,            // &&
    Or,             // ||
    Not,            // !
    Plus,           // +
    Minus,          // -
    Star,           // *
    Slash,          // /
    Arrow,          // =>
    At,             // @
    Question,       // ?
    Dollar,         // $
    Percent,        // %
    Pipe,           // |
    Ampersand,      // &
    Caret,          // ^
    Tilde,          // ~

    // Recoverable lexer error token (emitted only in lossy mode)
    Error(String),

    // End of File
    Eof,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }
}
