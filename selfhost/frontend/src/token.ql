// Token vocabulary of the self-hosting frontend.
//
// The variant list and the spelling of every name mirror the reference lexer
// (`crates/ql-lexer/src/token.rs`), so the lexer slice can fill in lexing
// without renaming anything here. This slice only needs `Eof`: a file dumps
// an empty token stream until the lexer lands.
//
// `token_kind_name` is the dump spelling of a kind, which is the variant name
// itself, matching what the reference dump prints.

package selfhost.frontend.token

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
