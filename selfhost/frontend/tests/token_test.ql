// Self check for the L2 token tables (`src/token.ql`).
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions, so `ok` means every table row and every classification matched.
//
// The kind table below is a manual transcription of the reference order
// (`ALL_TOKEN_KINDS` in crates/ql-frontend-oracle/src/dump.rs, which is also the
// variant order of crates/ql-lexer/src/token.rs). Each row is checked by name
// through `token_kind_name`, so a wrong order, a missing variant or a renamed
// variant all fail. `token_kind_at(83)` must be `None`, which pins the variant
// count at 83.
//
// Qlang string literals do not run escape sequences, so the non-ASCII bytes in
// the DP3 checks are built through `std.out.Line` exactly like the library does.

use selfhost.frontend.TokenKind as TokenKind
use selfhost.frontend.is_valid_identifier as is_valid_identifier
use selfhost.frontend.keyword_kind as keyword_kind
use selfhost.frontend.punctuation_kind as punctuation_kind
use selfhost.frontend.token_kind_at as token_kind_at
use selfhost.frontend.token_kind_name as token_kind_name

use std.io.free_string as free_string
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{view}

/// Reference order of `TokenKind`: 83 rows, one per variant.
const KIND_COUNT: Int = 83
const KIND_NAMES: [String; 83] = [
    "Eof",
    "Ident",
    "Int",
    "String",
    "FormatString",
    "Package",
    "Use",
    "Pub",
    "Const",
    "Static",
    "Let",
    "Var",
    "Fn",
    "LegacyAsync",
    "LegacyAwait",
    "LegacySpawn",
    "Defer",
    "Return",
    "Break",
    "Continue",
    "If",
    "Else",
    "Match",
    "For",
    "While",
    "Loop",
    "In",
    "Where",
    "Struct",
    "Data",
    "Enum",
    "Trait",
    "Impl",
    "Extend",
    "Type",
    "Opaque",
    "Extern",
    "Unsafe",
    "Is",
    "As",
    "Satisfies",
    "NoneKw",
    "TrueKw",
    "FalseKw",
    "SelfKw",
    "MoveKw",
    "LParen",
    "RParen",
    "LBrace",
    "RBrace",
    "LBracket",
    "RBracket",
    "Comma",
    "Dot",
    "DotDot",
    "Colon",
    "Semi",
    "At",
    "Arrow",
    "FatArrow",
    "Question",
    "Eq",
    "EqEq",
    "Amp",
    "AmpAmp",
    "Pipe",
    "PipePipe",
    "Caret",
    "Tilde",
    "Bang",
    "BangEq",
    "Plus",
    "Minus",
    "Star",
    "Slash",
    "Percent",
    "Lt",
    "Gt",
    "LtEq",
    "GtEq",
    "Shl",
    "Shr",
    "Underscore",
]

/// Keyword spellings in reference `keyword_kind` arm order and, per row, the
/// dump name of the kind the spelling must produce.
const KEYWORD_COUNT: Int = 41
const KEYWORD_TEXTS: [String; 41] = [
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
const KEYWORD_KIND_NAMES: [String; 41] = [
    "Package",
    "Use",
    "Pub",
    "Const",
    "Static",
    "Let",
    "Var",
    "Fn",
    "LegacyAsync",
    "LegacyAwait",
    "LegacySpawn",
    "Defer",
    "Return",
    "Break",
    "Continue",
    "If",
    "Else",
    "Match",
    "For",
    "While",
    "Loop",
    "In",
    "Where",
    "Struct",
    "Data",
    "Enum",
    "Trait",
    "Impl",
    "Extend",
    "Type",
    "Opaque",
    "Extern",
    "Unsafe",
    "Is",
    "As",
    "Satisfies",
    "NoneKw",
    "TrueKw",
    "FalseKw",
    "SelfKw",
    "MoveKw",
]

/// Punctuation and operator spellings in reference order and, per row, the dump
/// name of the kind the spelling must produce.
const PUNCTUATION_COUNT: Int = 37
const PUNCTUATION_TEXTS: [String; 37] = [
    "(", ")", "{", "}", "[", "]", ",", ".",
    "..", ":", ";", "@", "->", "=>", "?", "=",
    "==", "&", "&&", "|", "||", "^", "~", "!",
    "!=", "+", "-", "*", "/", "%", "<", ">",
    "<=", ">=", "<<", ">>", "_",
]
const PUNCTUATION_KIND_NAMES: [String; 37] = [
    "LParen", "RParen", "LBrace", "RBrace", "LBracket", "RBracket", "Comma", "Dot",
    "DotDot", "Colon", "Semi", "At", "Arrow", "FatArrow", "Question", "Eq",
    "EqEq", "Amp", "AmpAmp", "Pipe", "PipePipe", "Caret", "Tilde", "Bang",
    "BangEq", "Plus", "Minus", "Star", "Slash", "Percent", "Lt", "Gt",
    "LtEq", "GtEq", "Shl", "Shr", "Underscore",
]

fn check(condition: Bool) -> Int {
    if condition {
        return 0
    }
    return 1
}

/// Compare two strings and release both: one string never outlives a check.
fn same(actual: String, expected: String) -> Int {
    let equal: Bool = actual == expected
    let freed_actual: Int = free_string(actual)
    let freed_expected: Int = free_string(expected)
    return check(equal)
}

/// The dump name behind an optional kind, `"None"` for the empty option.
fn some_name(kind: Option[TokenKind]) -> String {
    return match kind {
        Option.Some(inner) => token_kind_name(inner),
        Option.None => "None",
    }
}

fn byte_text(value: Int) -> String {
    var builder: Line = line_new()
    builder.byte(value)
    return builder.finish()
}

fn two_bytes(first: Int, second: Int) -> String {
    var builder: Line = line_new()
    builder.byte(first)
    builder.byte(second)
    return builder.finish()
}

/// Variant set and order: every row by name, then both ends out of range.
fn check_kind_table() -> Int {
    var failures: Int = 0
    var index: Int = 0
    while index < KIND_COUNT {
        let expected: String = KIND_NAMES[index]
        failures = failures + same(some_name(token_kind_at(index)), expected)
        index = index + 1
    }
    failures = failures + same(some_name(token_kind_at(KIND_COUNT)), "None")
    failures = failures + same(some_name(token_kind_at(0 - 1)), "None")
    return failures
}

/// Every keyword spelling maps, and near misses stay empty.
fn check_keywords() -> Int {
    var failures: Int = 0
    var index: Int = 0
    while index < KEYWORD_COUNT {
        let text: String = KEYWORD_TEXTS[index]
        let expected: String = KEYWORD_KIND_NAMES[index]
        failures = failures + same(some_name(keyword_kind(text.view())), expected)
        index = index + 1
    }
    // Near misses: longer text, case, empty text, whitespace, symbol spellings.
    failures = failures + same(some_name(keyword_kind("notakeyword".view())), "None")
    failures = failures + same(some_name(keyword_kind("fn2".view())), "None")
    failures = failures + same(some_name(keyword_kind("Fn".view())), "None")
    failures = failures + same(some_name(keyword_kind("".view())), "None")
    failures = failures + same(some_name(keyword_kind("let me".view())), "None")
    failures = failures + same(some_name(keyword_kind(" ".view())), "None")
    failures = failures + same(some_name(punctuation_kind("fn".view())), "None")
    return failures
}

/// Every punctuation and operator spelling maps, including the two byte ones
/// whose longer neighbors ("..", "->", "==", "&&", "||", "<=", "<<", ">=",
/// ">>") must not shadow them; near misses stay empty.
fn check_punctuation() -> Int {
    var failures: Int = 0
    var index: Int = 0
    while index < PUNCTUATION_COUNT {
        let text: String = PUNCTUATION_TEXTS[index]
        let expected: String = PUNCTUATION_KIND_NAMES[index]
        failures = failures + same(some_name(punctuation_kind(text.view())), expected)
        index = index + 1
    }
    // Near misses: spellings the reference lexer never produces.
    failures = failures + same(some_name(punctuation_kind("::".view())), "None")
    failures = failures + same(some_name(punctuation_kind("**".view())), "None")
    failures = failures + same(some_name(punctuation_kind("...".view())), "None")
    failures = failures + same(some_name(punctuation_kind("".view())), "None")
    failures = failures + same(some_name(punctuation_kind(" ".view())), "None")
    failures = failures + same(some_name(punctuation_kind("abc".view())), "None")
    failures = failures + same(some_name(punctuation_kind("=>=".view())), "None")
    failures = failures + same(some_name(keyword_kind("(".view())), "None")
    failures = failures + same(some_name(keyword_kind("->".view())), "None")
    return failures
}

/// The reference identifier rule on ASCII inputs and the DP3 non-ASCII refusal.
fn check_identifiers() -> Int {
    var failures: Int = 0
    failures = failures + check(is_valid_identifier("a".view()))
    failures = failures + check(is_valid_identifier("A".view()))
    failures = failures + check(is_valid_identifier("_".view()))
    failures = failures + check(is_valid_identifier("_x9".view()))
    failures = failures + check(is_valid_identifier("a1_b".view()))
    failures = failures + check(is_valid_identifier("zz".view()))
    // Keywords are identifiers for this helper, exactly like the reference one.
    failures = failures + check(is_valid_identifier("fn".view()))
    failures = failures + check(is_valid_identifier("self".view()))
    // Rejections: empty, leading digit, separator, dot, space.
    failures = failures + check(is_valid_identifier("".view()) == false)
    failures = failures + check(is_valid_identifier("9a".view()) == false)
    failures = failures + check(is_valid_identifier("a-b".view()) == false)
    failures = failures + check(is_valid_identifier("a.".view()) == false)
    failures = failures + check(is_valid_identifier("a b".view()) == false)
    failures = failures + check(is_valid_identifier("_ ".view()) == false)
    // DP3: a non-ASCII codepoint is never an identifier, byte-wise.
    let high: String = byte_text(200)
    failures = failures + check(is_valid_identifier(high.view()) == false)
    let freed_high: Int = free_string(high)
    let utf8: String = two_bytes(195, 169)
    failures = failures + check(is_valid_identifier(utf8.view()) == false)
    let freed_utf8: Int = free_string(utf8)
    let mid: String = two_bytes(97, 200)
    failures = failures + check(is_valid_identifier(mid.view()) == false)
    let freed_mid: Int = free_string(mid)
    let lead: String = two_bytes(195, 97)
    failures = failures + check(is_valid_identifier(lead.view()) == false)
    let freed_lead: Int = free_string(lead)
    return failures
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_kind_table()
    failures = failures + check_keywords()
    failures = failures + check_punctuation()
    failures = failures + check_identifiers()
    return failures
}
