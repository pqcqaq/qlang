// Token vocabulary of the self-hosting frontend.
//
// The variant list and the spelling of every name mirror the reference lexer
// (`crates/ql-lexer/src/token.rs`), so the lexer slice can fill in lexing
// without renaming anything here. Besides the vocabulary itself, the module
// owns the frozen L2 tables: the reference order of every kind, the keyword
// lookup, the punctuation/operator lookup and the ASCII identifier rule.
//
// `token_kind_name` is the dump spelling of a kind, which is the variant name
// itself, matching what the reference dump prints.

package selfhost.frontend.token

use std.option.Option as Option
use std.string.String.{view}
use std.string.StringView as StringView
use std.string.StringView.{byte_at, len, order}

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

/// One token: its kind plus the half-open byte range the lexer fills from
/// the source text.
pub struct Token {
    token_kind: TokenKind,
    token_start: Int,
    token_end: Int,
}

impl Token {
    pub fn new(kind: TokenKind, start: Int, end: Int) -> Token {
        return Token { token_kind: kind, token_start: start, token_end: end }
    }

    pub fn kind(&self) -> TokenKind {
        return self.token_kind
    }

    pub fn start(&self) -> Int {
        return self.token_start
    }

    pub fn end(&self) -> Int {
        return self.token_end
    }
}

/// The end-of-stream token the empty token stream emits for every file.
pub fn eof_token(offset: Int) -> Token {
    return Token.new(TokenKind.Eof, offset, offset)
}

/// Dump name of a kind: identical to the enumeration variant name.
pub fn token_kind_name(kind: TokenKind) -> String {
    return match kind {
        TokenKind.Eof => "Eof",
        TokenKind.Ident => "Ident",
        TokenKind.Int => "Int",
        TokenKind.String => "String",
        TokenKind.FormatString => "FormatString",
        TokenKind.Package => "Package",
        TokenKind.Use => "Use",
        TokenKind.Pub => "Pub",
        TokenKind.Const => "Const",
        TokenKind.Static => "Static",
        TokenKind.Let => "Let",
        TokenKind.Var => "Var",
        TokenKind.Fn => "Fn",
        TokenKind.LegacyAsync => "LegacyAsync",
        TokenKind.LegacyAwait => "LegacyAwait",
        TokenKind.LegacySpawn => "LegacySpawn",
        TokenKind.Defer => "Defer",
        TokenKind.Return => "Return",
        TokenKind.Break => "Break",
        TokenKind.Continue => "Continue",
        TokenKind.If => "If",
        TokenKind.Else => "Else",
        TokenKind.Match => "Match",
        TokenKind.For => "For",
        TokenKind.While => "While",
        TokenKind.Loop => "Loop",
        TokenKind.In => "In",
        TokenKind.Where => "Where",
        TokenKind.Struct => "Struct",
        TokenKind.Data => "Data",
        TokenKind.Enum => "Enum",
        TokenKind.Trait => "Trait",
        TokenKind.Impl => "Impl",
        TokenKind.Extend => "Extend",
        TokenKind.Type => "Type",
        TokenKind.Opaque => "Opaque",
        TokenKind.Extern => "Extern",
        TokenKind.Unsafe => "Unsafe",
        TokenKind.Is => "Is",
        TokenKind.As => "As",
        TokenKind.Satisfies => "Satisfies",
        TokenKind.NoneKw => "NoneKw",
        TokenKind.TrueKw => "TrueKw",
        TokenKind.FalseKw => "FalseKw",
        TokenKind.SelfKw => "SelfKw",
        TokenKind.MoveKw => "MoveKw",
        TokenKind.LParen => "LParen",
        TokenKind.RParen => "RParen",
        TokenKind.LBrace => "LBrace",
        TokenKind.RBrace => "RBrace",
        TokenKind.LBracket => "LBracket",
        TokenKind.RBracket => "RBracket",
        TokenKind.Comma => "Comma",
        TokenKind.Dot => "Dot",
        TokenKind.DotDot => "DotDot",
        TokenKind.Colon => "Colon",
        TokenKind.Semi => "Semi",
        TokenKind.At => "At",
        TokenKind.Arrow => "Arrow",
        TokenKind.FatArrow => "FatArrow",
        TokenKind.Question => "Question",
        TokenKind.Eq => "Eq",
        TokenKind.EqEq => "EqEq",
        TokenKind.Amp => "Amp",
        TokenKind.AmpAmp => "AmpAmp",
        TokenKind.Pipe => "Pipe",
        TokenKind.PipePipe => "PipePipe",
        TokenKind.Caret => "Caret",
        TokenKind.Tilde => "Tilde",
        TokenKind.Bang => "Bang",
        TokenKind.BangEq => "BangEq",
        TokenKind.Plus => "Plus",
        TokenKind.Minus => "Minus",
        TokenKind.Star => "Star",
        TokenKind.Slash => "Slash",
        TokenKind.Percent => "Percent",
        TokenKind.Lt => "Lt",
        TokenKind.Gt => "Gt",
        TokenKind.LtEq => "LtEq",
        TokenKind.GtEq => "GtEq",
        TokenKind.Shl => "Shl",
        TokenKind.Shr => "Shr",
        TokenKind.Underscore => "Underscore",
    }
}

// ---- frozen token tables ----------------------------------------------------
//
// The tables below restate the reference tables in `crates/ql-lexer` one entry
// at a time, in reference order. The order table is the order the dump prints
// for `TOKENKIND`, so one list checks both the variant set and the vocabulary
// order.

/// Number of `TokenKind` variants (`ALL_TOKEN_KINDS` in the oracle dump).
const TOKEN_KIND_COUNT: Int = 83

/// First order-table index of a keyword kind; the keyword kinds are contiguous
/// and follow the five literal kinds (`Eof` through `FormatString`).
const KEYWORD_BASE: Int = 5

/// Number of keywords in the reference `keyword_kind` table.
const KEYWORD_COUNT: Int = 41

/// First order-table index of a punctuation or operator kind.
const PUNCTUATION_BASE: Int = 46

/// Number of punctuation and operator spellings.
const PUNCTUATION_COUNT: Int = 37

/// `TokenKind` in reference order, one entry per variant. With a constant
/// function this would be a `const`; Qlang has no constant functions, and no
/// `const` item in the tree holds an enumeration value, so it stays a function.
fn kind_order() -> [TokenKind; 83] {
    return [
        TokenKind.Eof,
        TokenKind.Ident,
        TokenKind.Int,
        TokenKind.String,
        TokenKind.FormatString,
        TokenKind.Package,
        TokenKind.Use,
        TokenKind.Pub,
        TokenKind.Const,
        TokenKind.Static,
        TokenKind.Let,
        TokenKind.Var,
        TokenKind.Fn,
        TokenKind.LegacyAsync,
        TokenKind.LegacyAwait,
        TokenKind.LegacySpawn,
        TokenKind.Defer,
        TokenKind.Return,
        TokenKind.Break,
        TokenKind.Continue,
        TokenKind.If,
        TokenKind.Else,
        TokenKind.Match,
        TokenKind.For,
        TokenKind.While,
        TokenKind.Loop,
        TokenKind.In,
        TokenKind.Where,
        TokenKind.Struct,
        TokenKind.Data,
        TokenKind.Enum,
        TokenKind.Trait,
        TokenKind.Impl,
        TokenKind.Extend,
        TokenKind.Type,
        TokenKind.Opaque,
        TokenKind.Extern,
        TokenKind.Unsafe,
        TokenKind.Is,
        TokenKind.As,
        TokenKind.Satisfies,
        TokenKind.NoneKw,
        TokenKind.TrueKw,
        TokenKind.FalseKw,
        TokenKind.SelfKw,
        TokenKind.MoveKw,
        TokenKind.LParen,
        TokenKind.RParen,
        TokenKind.LBrace,
        TokenKind.RBrace,
        TokenKind.LBracket,
        TokenKind.RBracket,
        TokenKind.Comma,
        TokenKind.Dot,
        TokenKind.DotDot,
        TokenKind.Colon,
        TokenKind.Semi,
        TokenKind.At,
        TokenKind.Arrow,
        TokenKind.FatArrow,
        TokenKind.Question,
        TokenKind.Eq,
        TokenKind.EqEq,
        TokenKind.Amp,
        TokenKind.AmpAmp,
        TokenKind.Pipe,
        TokenKind.PipePipe,
        TokenKind.Caret,
        TokenKind.Tilde,
        TokenKind.Bang,
        TokenKind.BangEq,
        TokenKind.Plus,
        TokenKind.Minus,
        TokenKind.Star,
        TokenKind.Slash,
        TokenKind.Percent,
        TokenKind.Lt,
        TokenKind.Gt,
        TokenKind.LtEq,
        TokenKind.GtEq,
        TokenKind.Shl,
        TokenKind.Shr,
        TokenKind.Underscore,
    ]
}

/// The kind at `index` in reference order; `None` outside `0 .. 83`.
pub fn token_kind_at(index: Int) -> Option[TokenKind] {
    if index < 0 {
        return Option.None
    }
    if index >= TOKEN_KIND_COUNT {
        return Option.None
    }
    let order: [TokenKind; 83] = kind_order()
    return Option.Some(order[index])
}

/// Keyword spellings in reference `keyword_kind` arm order; each maps to
/// `token_kind_at(KEYWORD_BASE + index)`.
const KEYWORD_NAMES: [String; 41] = [
    "package",
    "use",
    "pub",
    "const",
    "static",
    "let",
    "var",
    "fn",
    "async",
    "await",
    "spawn",
    "defer",
    "return",
    "break",
    "continue",
    "if",
    "else",
    "match",
    "for",
    "while",
    "loop",
    "in",
    "where",
    "struct",
    "data",
    "enum",
    "trait",
    "impl",
    "extend",
    "type",
    "opaque",
    "extern",
    "unsafe",
    "is",
    "as",
    "satisfies",
    "none",
    "true",
    "false",
    "self",
    "move",
]

/// Kind of a keyword spelling; `None` when `text` is not a keyword.
pub fn keyword_kind(text: StringView) -> Option[TokenKind] {
    var index: Int = 0
    while index < KEYWORD_COUNT {
        let name: String = KEYWORD_NAMES[index]
        if text.order(name.view()) == 0 {
            return token_kind_at(KEYWORD_BASE + index)
        }
        index = index + 1
    }
    return Option.None
}

/// Punctuation and operator spellings in reference order; each maps to
/// `token_kind_at(PUNCTUATION_BASE + index)`.
const PUNCTUATION_NAMES: [String; 37] = [
    "(", ")", "{", "}", "[", "]", ",", ".",
    "..", ":", ";", "@", "->", "=>", "?", "=",
    "==", "&", "&&", "|", "||", "^", "~", "!",
    "!=", "+", "-", "*", "/", "%", "<", ">",
    "<=", ">=", "<<", ">>", "_",
]

/// Kind of a punctuation or operator spelling; `None` otherwise.
pub fn punctuation_kind(text: StringView) -> Option[TokenKind] {
    var index: Int = 0
    while index < PUNCTUATION_COUNT {
        let name: String = PUNCTUATION_NAMES[index]
        if text.order(name.view()) == 0 {
            return token_kind_at(PUNCTUATION_BASE + index)
        }
        index = index + 1
    }
    return Option.None
}

// ---- ASCII identifier rule (DP3) -------------------------------------------
//
// The reference helpers classify `char`s with `is_alphabetic`/`is_alphanumeric`,
// i.e. Unicode. `std.string` never decodes UTF-8, so DP3 restricts the port to
// ASCII: every byte of a non-ASCII codepoint (lead byte included) is neither an
// identifier start nor a continuation, and such text is never a valid
// identifier. The reference behavior for ASCII inputs is preserved exactly.

/// ASCII `A-Z`, `a-z` or `_`: the reference start predicate on the ASCII range.
fn is_ident_start_byte(byte: Int) -> Bool {
    if byte >= 65 && byte <= 90 {
        return true
    }
    if byte >= 97 && byte <= 122 {
        return true
    }
    if byte == 95 {
        return true
    }
    return false
}

/// The ASCII continuation predicate: the start set plus the digits `0-9`.
fn is_ident_continue_byte(byte: Int) -> Bool {
    if is_ident_start_byte(byte) {
        return true
    }
    if byte >= 48 && byte <= 57 {
        return true
    }
    return false
}

/// The byte at `index`, or `0 - 1` when the index is out of range.
fn byte_at_or(text: StringView, index: Int) -> Int {
    return match text.byte_at(index) {
        Option.Some(inner) => inner,
        Option.None => 0 - 1,
    }
}

/// True when `text` is exactly one ASCII identifier-start byte.
pub fn is_ident_start(text: StringView) -> Bool {
    if text.len() != 1 {
        return false
    }
    return is_ident_start_byte(byte_at_or(text, 0))
}

/// True when `text` is non-empty and every byte is an ASCII
/// identifier-continue byte.
pub fn is_ident_continue(text: StringView) -> Bool {
    let width: Int = text.len()
    if width < 1 {
        return false
    }
    var index: Int = 0
    while index < width {
        if is_ident_continue_byte(byte_at_or(text, index)) == false {
            return false
        }
        index = index + 1
    }
    return true
}

/// The reference `is_valid_identifier`: one identifier-start byte followed by
/// identifier-continue bytes, ASCII only. Keywords are valid identifiers here,
/// exactly like the reference helper. Empty text and non-ASCII text are never
/// valid (DP3).
pub fn is_valid_identifier(text: StringView) -> Bool {
    let width: Int = text.len()
    if width < 1 {
        return false
    }
    if is_ident_start_byte(byte_at_or(text, 0)) == false {
        return false
    }
    var index: Int = 1
    while index < width {
        if is_ident_continue_byte(byte_at_or(text, index)) == false {
            return false
        }
        index = index + 1
    }
    return true
}
