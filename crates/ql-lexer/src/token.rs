use ql_span::Span;

use crate::lexer::{is_ident_continue, is_ident_start, keyword_kind};

/// A lexed token with its original text and source span.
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
    Async,
    Await,
    Spawn,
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
