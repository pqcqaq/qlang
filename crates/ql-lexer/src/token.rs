use ql_span::Span;

use crate::lexer::{is_ident_continue, is_ident_start, keyword_kind};

/// A lexed token with its text and source span.
///
/// For `String` / `FormatString` tokens `text` is the decoded literal body:
/// escapes are resolved, so the bytes a program sees are the bytes written
/// (a literal without escapes keeps its exact source slice). Every other token
/// keeps its original spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
    pub span: Span,
}

/// A recoverable lexical error produced during tokenization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

/// A comment kept out of the token stream but preserved for source-faithful
/// reprinting (`ql fmt`).
///
/// `text` is the comment exactly as written, `//` or `/* */` delimiters
/// included and nothing else; a line comment carries no trailing newline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub text: String,
    pub span: Span,
    pub is_block: bool,
}

/// The whole result of a lexing pass: tokens, recoverable errors, and the
/// comments the token stream does not carry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LexOutput {
    pub tokens: Vec<Token>,
    pub errors: Vec<LexError>,
    pub trivia: Vec<Comment>,
}

/// Token categories recognized by the current hand-written lexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Eof,
    Ident,
    Int,
    String,
    FormatString,
    Package,
    Use,
    Pub,
    Const,
    Static,
    Let,
    Var,
    Fn,
    LegacyAsync,
    LegacyAwait,
    LegacySpawn,
    Defer,
    Return,
    Break,
    Continue,
    If,
    Else,
    Match,
    For,
    While,
    Loop,
    In,
    Where,
    Struct,
    Data,
    Enum,
    Trait,
    Impl,
    Extend,
    Type,
    Opaque,
    Extern,
    Unsafe,
    Is,
    As,
    Satisfies,
    NoneKw,
    TrueKw,
    FalseKw,
    SelfKw,
    MoveKw,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Dot,
    DotDot,
    Colon,
    Semi,
    At,
    Arrow,
    FatArrow,
    Question,
    Eq,
    EqEq,
    Amp,
    AmpAmp,
    Pipe,
    PipePipe,
    Caret,
    Tilde,
    Bang,
    BangEq,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Lt,
    Gt,
    LtEq,
    GtEq,
    Shl,
    Shr,
    Underscore,
}

pub fn is_keyword(text: &str) -> bool {
    keyword_kind(text).is_some()
}

pub fn is_valid_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };

    is_ident_start(first) && chars.all(is_ident_continue)
}
