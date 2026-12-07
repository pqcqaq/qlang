// Self check for the L3 lexer (`src/lexer.ql`).
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions, so `ok` means every token, span, comment and diagnostic matched.
//
// Every expected row below is a manual transcription of `lex_all` in
// `crates/ql-lexer/src/lexer.rs` (cross-checked against the Python port in
// `target/l3/model_lexer.py`): token kind by dump name, byte span, and the text
// the reference stores in `Token::text` (`Int` keeps the literal spelling,
// `Ident` drops the backticks of an escaped identifier, strings decode escapes).
//
// The literal cases added with the L4 slice (`target/l4/report.md`) follow the
// same transcription: escapes, end-of-file recovery, format strings, and the
// DP3 byte model's non-ASCII escape deviation.
//
// Qlang string literals do not run escape sequences, so every source that needs
// a backslash, a control byte or a non-ASCII byte is built byte by byte through
// `std.out.Line`, exactly like the library builds diagnostic text.

use selfhost.frontend.LexOutput as LexOutput
use selfhost.frontend.{lex_error_code, lex_new, token_kind_name}
use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{view}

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

/// One token row: dump kind name, byte span and `Token::text`.
fn check_token(kind: String, start: Int, end: Int, text: String, want_kind: String, want_start: Int, want_end: Int, want_text: String) -> Int {
    var failures: Int = 0
    failures = failures + same(kind, want_kind)
    failures = failures + same(text, want_text)
    failures = failures + check(start == want_start)
    failures = failures + check(end == want_end)
    return failures
}

/// One trivia row: block flag, byte span and the comment's source slice.
fn check_trivia(block: Bool, start: Int, end: Int, text: String, want_block: Bool, want_start: Int, want_end: Int, want_text: String) -> Int {
    var failures: Int = 0
    failures = failures + same(text, want_text)
    failures = failures + check(block == want_block)
    failures = failures + check(start == want_start)
    failures = failures + check(end == want_end)
    return failures
}

/// One diagnostic row: `E-LEX-N` code, byte span and the reference message.
fn check_error(code: String, start: Int, end: Int, message: String, want_code: String, want_start: Int, want_end: Int, want_message: String) -> Int {
    var failures: Int = 0
    failures = failures + same(code, want_code)
    failures = failures + same(message, want_message)
    failures = failures + check(start == want_start)
    failures = failures + check(end == want_end)
    return failures
}

fn unexpected_expected(payload: Int) -> String {
    var builder: Line = line_new()
    let wrote_head: Int = builder.text("unexpected character `")
    let wrote_char: Int = builder.byte(payload)
    let wrote_tail: Int = builder.byte(96)
    return builder.finish()
}

fn unknown_escape_expected(payload: Int) -> String {
    var builder: Line = line_new()
    let wrote_head: Int = builder.text("unknown escape sequence `")
    let wrote_slash: Int = builder.byte(92)
    let wrote_char: Int = builder.byte(payload)
    let wrote_tail: Int = builder.byte(96)
    return builder.finish()
}

fn incomplete_hex_expected() -> String {
    var builder: Line = line_new()
    let wrote_head: Int = builder.text("incomplete `")
    let wrote_slash: Int = builder.byte(92)
    let wrote_x: Int = builder.byte(120)
    let wrote_tail: Int = builder.text("` escape: expected two hexadecimal digits")
    return builder.finish()
}

fn hex_range_expected() -> String {
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(96)
    let wrote_slash: Int = builder.byte(92)
    let wrote_x: Int = builder.byte(120)
    let wrote_value: Int = builder.text("FF")
    let wrote_body: Int = builder.text("` is out of range: string literals are UTF-8 text, so `")
    let wrote_slash_again: Int = builder.byte(92)
    let wrote_x_again: Int = builder.byte(120)
    let wrote_tail: Int = builder.text("NN` must be in `0x00..=0x7F`")
    return builder.finish()
}

/// The empty source: exactly the end-of-stream token, and the out-of-range
/// accessors fall back to it instead of panicking.
fn check_empty() -> Int {
    var failures: Int = 0
    let source: String = ""
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 1)
    failures = failures + check(output.token_count() == 1)
    failures = failures + check(output.trivia_count() == 0)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Eof", 0, 0, "")
    failures = failures + same(token_kind_name(output.token_kind(9)), "Eof")
    failures = failures + check(output.token_start(9) == 0)
    failures = failures + check(output.trivia_start(9) == 0)
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// ASCII whitespace (TAB, LF, VT, FF, CR and space) never produces a token.
fn check_whitespace() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_space: Int = builder.byte(32)
    let wrote_tab: Int = builder.byte(9)
    let wrote_lf: Int = builder.byte(10)
    let wrote_cr: Int = builder.byte(13)
    let wrote_vt: Int = builder.byte(11)
    let wrote_ff: Int = builder.byte(12)
    let wrote_tail: Int = builder.byte(32)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 1)
    failures = failures + check(output.trivia_count() == 0)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Eof", 7, 7, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// `// hi\nx`: the comment is trivia up to (not including) the newline.
fn check_line_comment() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_head: Int = builder.text("// hi")
    let wrote_lf: Int = builder.byte(10)
    let wrote_tail: Int = builder.text("x")
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 2)
    failures = failures + check(output.trivia_count() == 1)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_trivia(output.trivia_is_block(0), output.trivia_start(0), output.trivia_end(0), output.trivia_text(source.view(), 0), false, 0, 5, "// hi")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Ident", 6, 7, "x")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// A line comment that reaches end of file still produces one trivia row.
fn check_line_comment_at_eof() -> Int {
    var failures: Int = 0
    let source: String = "// eof"
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 1)
    failures = failures + check(output.trivia_count() == 1)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_trivia(output.trivia_is_block(0), output.trivia_start(0), output.trivia_end(0), output.trivia_text(source.view(), 0), false, 0, 6, "// eof")
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Eof", 6, 6, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// `/* ab */y`: a block comment is trivia and the following token starts after it.
fn check_block_comment() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_head: Int = builder.text("/* ab */")
    let wrote_tail: Int = builder.text("y")
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 2)
    failures = failures + check(output.trivia_count() == 1)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_trivia(output.trivia_is_block(0), output.trivia_start(0), output.trivia_end(0), output.trivia_text(source.view(), 0), true, 0, 8, "/* ab */")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Ident", 8, 9, "y")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// An unterminated block comment yields both a trivia row (to EOF) and an error.
fn check_unterminated_block_comment() -> Int {
    var failures: Int = 0
    let source: String = "/* abc"
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 1)
    failures = failures + check(output.trivia_count() == 1)
    failures = failures + check(output.error_count() == 1)
    failures = failures + check_trivia(output.trivia_is_block(0), output.trivia_start(0), output.trivia_end(0), output.trivia_text(source.view(), 0), true, 0, 6, "/* abc")
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 0, 6, "unterminated block comment")
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Eof", 6, 6, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// `"abc` at end of file: one diagnostic covering the whole literal, no token.
fn check_unterminated_string() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_quote: Int = builder.byte(34)
    let wrote_body: Int = builder.text("abc")
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 1)
    failures = failures + check(output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 0, 4, "unterminated string literal")
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Eof", 4, 4, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// The accepted numeric forms, including radix prefixes and `_` separators.
fn check_numbers() -> Int {
    var failures: Int = 0
    let source: String = "0 42 1_000 0xFF 0b101 0o17 0x_1"
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 8)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Int", 0, 1, "0")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Int", 2, 4, "42")
    failures = failures + check_token(token_kind_name(output.token_kind(2)), output.token_start(2), output.token_end(2), output.token_text(source.view(), 2), "Int", 5, 10, "1_000")
    failures = failures + check_token(token_kind_name(output.token_kind(3)), output.token_start(3), output.token_end(3), output.token_text(source.view(), 3), "Int", 11, 15, "0xFF")
    failures = failures + check_token(token_kind_name(output.token_kind(4)), output.token_start(4), output.token_end(4), output.token_text(source.view(), 4), "Int", 16, 21, "0b101")
    failures = failures + check_token(token_kind_name(output.token_kind(5)), output.token_start(5), output.token_end(5), output.token_text(source.view(), 5), "Int", 22, 26, "0o17")
    failures = failures + check_token(token_kind_name(output.token_kind(6)), output.token_start(6), output.token_end(6), output.token_text(source.view(), 6), "Int", 27, 31, "0x_1")
    failures = failures + check_token(token_kind_name(output.token_kind(7)), output.token_start(7), output.token_end(7), output.token_text(source.view(), 7), "Eof", 31, 31, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// Radix prefix without digits, a bad digit for the radix, and a bad suffix.
/// The reference reports the error and does not produce a token for that
/// literal; the digits it already consumed past the prefix still lex as numbers.
fn check_number_errors() -> Int {
    var failures: Int = 0
    let source: String = "0x 0b2 0o8 123abc 1_"
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 4)
    failures = failures + check(output.error_count() == 4)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Int", 5, 6, "2")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Int", 9, 10, "8")
    failures = failures + check_token(token_kind_name(output.token_kind(2)), output.token_start(2), output.token_end(2), output.token_text(source.view(), 2), "Int", 18, 20, "1_")
    failures = failures + check_token(token_kind_name(output.token_kind(3)), output.token_start(3), output.token_end(3), output.token_text(source.view(), 3), "Eof", 20, 20, "")
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 0, 2, "expected hexadecimal digits after `0x`")
    failures = failures + check_error(lex_error_code(1), output.error_start(1), output.error_end(1), output.error_message(1), "E-LEX-2", 3, 5, "expected binary digits after `0b`")
    failures = failures + check_error(lex_error_code(2), output.error_start(2), output.error_end(2), output.error_message(2), "E-LEX-3", 7, 9, "expected octal digits after `0o`")
    failures = failures + check_error(lex_error_code(3), output.error_start(3), output.error_end(3), output.error_message(3), "E-LEX-4", 11, 17, "invalid numeric literal suffix")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// Two-byte spellings win over their one-byte prefixes: `<<=` is `Shl`, `Eq`;
/// `...` is `DotDot`, `Dot`; every `..`/`->`/`=>`/`==`/`&&`/`||`/`!=`/`<=`/
/// `>=`/`<<`/`>>` pair is one token.
fn check_operator_pairs() -> Int {
    var failures: Int = 0
    let source: String = "<<= .. ... -> => == && || != <= >= << >>"
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 16)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Shl", 0, 2, "<<")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Eq", 2, 3, "=")
    failures = failures + check_token(token_kind_name(output.token_kind(2)), output.token_start(2), output.token_end(2), output.token_text(source.view(), 2), "DotDot", 4, 6, "..")
    failures = failures + check_token(token_kind_name(output.token_kind(3)), output.token_start(3), output.token_end(3), output.token_text(source.view(), 3), "DotDot", 7, 9, "..")
    failures = failures + check_token(token_kind_name(output.token_kind(4)), output.token_start(4), output.token_end(4), output.token_text(source.view(), 4), "Dot", 9, 10, ".")
    failures = failures + check_token(token_kind_name(output.token_kind(5)), output.token_start(5), output.token_end(5), output.token_text(source.view(), 5), "Arrow", 11, 13, "->")
    failures = failures + check_token(token_kind_name(output.token_kind(6)), output.token_start(6), output.token_end(6), output.token_text(source.view(), 6), "FatArrow", 14, 16, "=>")
    failures = failures + check_token(token_kind_name(output.token_kind(7)), output.token_start(7), output.token_end(7), output.token_text(source.view(), 7), "EqEq", 17, 19, "==")
    failures = failures + check_token(token_kind_name(output.token_kind(8)), output.token_start(8), output.token_end(8), output.token_text(source.view(), 8), "AmpAmp", 20, 22, "&&")
    failures = failures + check_token(token_kind_name(output.token_kind(9)), output.token_start(9), output.token_end(9), output.token_text(source.view(), 9), "PipePipe", 23, 25, "||")
    failures = failures + check_token(token_kind_name(output.token_kind(10)), output.token_start(10), output.token_end(10), output.token_text(source.view(), 10), "BangEq", 26, 28, "!=")
    failures = failures + check_token(token_kind_name(output.token_kind(11)), output.token_start(11), output.token_end(11), output.token_text(source.view(), 11), "LtEq", 29, 31, "<=")
    failures = failures + check_token(token_kind_name(output.token_kind(12)), output.token_start(12), output.token_end(12), output.token_text(source.view(), 12), "GtEq", 32, 34, ">=")
    failures = failures + check_token(token_kind_name(output.token_kind(13)), output.token_start(13), output.token_end(13), output.token_text(source.view(), 13), "Shl", 35, 37, "<<")
    failures = failures + check_token(token_kind_name(output.token_kind(14)), output.token_start(14), output.token_end(14), output.token_text(source.view(), 14), "Shr", 38, 40, ">>")
    failures = failures + check_token(token_kind_name(output.token_kind(15)), output.token_start(15), output.token_end(15), output.token_text(source.view(), 15), "Eof", 40, 40, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// Every single-byte operator/punctuation still matches when it has no pair.
fn check_single_operators() -> Int {
    var failures: Int = 0
    let source: String = "(){}[]<>=!&-+*/%|.,;:@^?~"
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 25)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "LParen", 0, 1, "(")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "RParen", 1, 2, ")")
    failures = failures + check_token(token_kind_name(output.token_kind(2)), output.token_start(2), output.token_end(2), output.token_text(source.view(), 2), "LBrace", 2, 3, "{")
    failures = failures + check_token(token_kind_name(output.token_kind(3)), output.token_start(3), output.token_end(3), output.token_text(source.view(), 3), "RBrace", 3, 4, "}")
    failures = failures + check_token(token_kind_name(output.token_kind(4)), output.token_start(4), output.token_end(4), output.token_text(source.view(), 4), "LBracket", 4, 5, "[")
    failures = failures + check_token(token_kind_name(output.token_kind(5)), output.token_start(5), output.token_end(5), output.token_text(source.view(), 5), "RBracket", 5, 6, "]")
    failures = failures + check_token(token_kind_name(output.token_kind(6)), output.token_start(6), output.token_end(6), output.token_text(source.view(), 6), "Lt", 6, 7, "<")
    failures = failures + check_token(token_kind_name(output.token_kind(7)), output.token_start(7), output.token_end(7), output.token_text(source.view(), 7), "GtEq", 7, 9, ">=")
    failures = failures + check_token(token_kind_name(output.token_kind(8)), output.token_start(8), output.token_end(8), output.token_text(source.view(), 8), "Bang", 9, 10, "!")
    failures = failures + check_token(token_kind_name(output.token_kind(9)), output.token_start(9), output.token_end(9), output.token_text(source.view(), 9), "Amp", 10, 11, "&")
    failures = failures + check_token(token_kind_name(output.token_kind(10)), output.token_start(10), output.token_end(10), output.token_text(source.view(), 10), "Minus", 11, 12, "-")
    failures = failures + check_token(token_kind_name(output.token_kind(11)), output.token_start(11), output.token_end(11), output.token_text(source.view(), 11), "Plus", 12, 13, "+")
    failures = failures + check_token(token_kind_name(output.token_kind(12)), output.token_start(12), output.token_end(12), output.token_text(source.view(), 12), "Star", 13, 14, "*")
    failures = failures + check_token(token_kind_name(output.token_kind(13)), output.token_start(13), output.token_end(13), output.token_text(source.view(), 13), "Slash", 14, 15, "/")
    failures = failures + check_token(token_kind_name(output.token_kind(14)), output.token_start(14), output.token_end(14), output.token_text(source.view(), 14), "Percent", 15, 16, "%")
    failures = failures + check_token(token_kind_name(output.token_kind(15)), output.token_start(15), output.token_end(15), output.token_text(source.view(), 15), "Pipe", 16, 17, "|")
    failures = failures + check_token(token_kind_name(output.token_kind(16)), output.token_start(16), output.token_end(16), output.token_text(source.view(), 16), "Dot", 17, 18, ".")
    failures = failures + check_token(token_kind_name(output.token_kind(17)), output.token_start(17), output.token_end(17), output.token_text(source.view(), 17), "Comma", 18, 19, ",")
    failures = failures + check_token(token_kind_name(output.token_kind(18)), output.token_start(18), output.token_end(18), output.token_text(source.view(), 18), "Semi", 19, 20, ";")
    failures = failures + check_token(token_kind_name(output.token_kind(19)), output.token_start(19), output.token_end(19), output.token_text(source.view(), 19), "Colon", 20, 21, ":")
    failures = failures + check_token(token_kind_name(output.token_kind(20)), output.token_start(20), output.token_end(20), output.token_text(source.view(), 20), "At", 21, 22, "@")
    failures = failures + check_token(token_kind_name(output.token_kind(21)), output.token_start(21), output.token_end(21), output.token_text(source.view(), 21), "Caret", 22, 23, "^")
    failures = failures + check_token(token_kind_name(output.token_kind(22)), output.token_start(22), output.token_end(22), output.token_text(source.view(), 22), "Question", 23, 24, "?")
    failures = failures + check_token(token_kind_name(output.token_kind(23)), output.token_start(23), output.token_end(23), output.token_text(source.view(), 23), "Tilde", 24, 25, "~")
    failures = failures + check_token(token_kind_name(output.token_kind(24)), output.token_start(24), output.token_end(24), output.token_text(source.view(), 24), "Eof", 25, 25, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// Every escape decodes to its byte: `\n`, `\t`, `\\`, `\"`, `\x41`, `\0`.
fn check_string_escapes() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(34)
    let wrote_a: Int = builder.byte(97)
    let wrote_bs1: Int = builder.byte(92)
    let wrote_n: Int = builder.byte(110)
    let wrote_b: Int = builder.byte(98)
    let wrote_bs2: Int = builder.byte(92)
    let wrote_t: Int = builder.byte(116)
    let wrote_c: Int = builder.byte(99)
    let wrote_bs3: Int = builder.byte(92)
    let wrote_bs4: Int = builder.byte(92)
    let wrote_d: Int = builder.byte(100)
    let wrote_bs5: Int = builder.byte(92)
    let wrote_quote: Int = builder.byte(34)
    let wrote_e: Int = builder.byte(101)
    let wrote_bs6: Int = builder.byte(92)
    let wrote_x: Int = builder.byte(120)
    let wrote_4: Int = builder.byte(52)
    let wrote_1: Int = builder.byte(49)
    let wrote_bs7: Int = builder.byte(92)
    let wrote_zero: Int = builder.byte(48)
    let wrote_close: Int = builder.byte(34)
    let source: String = builder.finish()
    var text_builder: Line = line_new()
    let wrote_text_a: Int = text_builder.byte(97)
    let wrote_text_lf: Int = text_builder.byte(10)
    let wrote_text_b: Int = text_builder.byte(98)
    let wrote_text_tab: Int = text_builder.byte(9)
    let wrote_text_c: Int = text_builder.byte(99)
    let wrote_text_bs: Int = text_builder.byte(92)
    let wrote_text_d: Int = text_builder.byte(100)
    let wrote_text_quote: Int = text_builder.byte(34)
    let wrote_text_e: Int = text_builder.byte(101)
    let wrote_text_a_upper: Int = text_builder.byte(65)
    let wrote_text_nul: Int = text_builder.byte(0)
    let expected: String = text_builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 2)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "String", 0, 21, expected)
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Eof", 21, 21, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// `\xNN` must be ASCII: `\xFF` is out of range, `\x4` is incomplete.
fn check_hex_escape_errors() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(34)
    let wrote_bs: Int = builder.byte(92)
    let wrote_x: Int = builder.byte(120)
    let wrote_ff: Int = builder.text("FF")
    let wrote_close: Int = builder.byte(34)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 1)
    failures = failures + check(output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 1, 5, hex_range_expected())
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Eof", 6, 6, "")
    output.free()
    let freed_source: Int = free_string(source)
    var short_builder: Line = line_new()
    let wrote_short_open: Int = short_builder.byte(34)
    let wrote_short_bs: Int = short_builder.byte(92)
    let wrote_short_x: Int = short_builder.byte(120)
    let wrote_short_digit: Int = short_builder.byte(52)
    let wrote_short_close: Int = short_builder.byte(34)
    let short_source: String = short_builder.finish()
    var short_output: LexOutput = lex_new()
    let short_count: Int = short_output.lex_all(short_source.view())
    failures = failures + check(short_count == 1)
    failures = failures + check(short_output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), short_output.error_start(0), short_output.error_end(0), short_output.error_message(0), "E-LEX-1", 1, 4, incomplete_hex_expected())
    failures = failures + check_token(token_kind_name(short_output.token_kind(0)), short_output.token_start(0), short_output.token_end(0), short_output.token_text(short_source.view(), 0), "Eof", 5, 5, "")
    short_output.free()
    let freed_short_source: Int = free_string(short_source)
    return failures
}

/// An unknown escape is one diagnostic; the malformed literal is skipped up to
/// its closing quote, so the next literal still lexes.
fn check_unknown_escape_recovery() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(34)
    let wrote_a: Int = builder.byte(97)
    let wrote_bs: Int = builder.byte(92)
    let wrote_q: Int = builder.byte(113)
    let wrote_close: Int = builder.byte(34)
    let wrote_space: Int = builder.byte(32)
    let wrote_open2: Int = builder.byte(34)
    let wrote_ok: Int = builder.text("ok")
    let wrote_close2: Int = builder.byte(34)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 2)
    failures = failures + check(output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 2, 4, unknown_escape_expected(113))
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "String", 6, 10, "ok")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Eof", 10, 10, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// A backslash before a line break is the reference's "cannot continue across
/// a line break" diagnostic, spanning the escape only.
fn check_escape_across_line() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(34)
    let wrote_a: Int = builder.byte(97)
    let wrote_bs: Int = builder.byte(92)
    let wrote_lf: Int = builder.byte(10)
    let wrote_b: Int = builder.byte(98)
    let wrote_close: Int = builder.byte(34)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 1)
    failures = failures + check(output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 2, 4, "unknown escape sequence: a backslash cannot continue a string literal across a line break")
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Eof", 6, 6, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// `` `while` `` and `` `ab` `` are identifiers whose text drops the backticks.
fn check_escaped_identifiers() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(96)
    let wrote_while: Int = builder.text("while")
    let wrote_close: Int = builder.byte(96)
    let wrote_space: Int = builder.byte(32)
    let wrote_open2: Int = builder.byte(96)
    let wrote_ab: Int = builder.text("ab")
    let wrote_close2: Int = builder.byte(96)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 3)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Ident", 0, 7, "while")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Ident", 8, 12, "ab")
    failures = failures + check_token(token_kind_name(output.token_kind(2)), output.token_start(2), output.token_end(2), output.token_text(source.view(), 2), "Eof", 12, 12, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// A backtick that starts no identifier is its own diagnostic per backtick, and
/// the malformed spelling recovers at the next character.
fn check_escaped_identifier_errors() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(96)
    let wrote_plus: Int = builder.byte(43)
    let wrote_x: Int = builder.text("x")
    let wrote_close: Int = builder.byte(96)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 3)
    failures = failures + check(output.error_count() == 2)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Plus", 1, 2, "+")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Ident", 2, 3, "x")
    failures = failures + check_token(token_kind_name(output.token_kind(2)), output.token_start(2), output.token_end(2), output.token_text(source.view(), 2), "Eof", 4, 4, "")
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 0, 1, "escaped identifier must start with a valid identifier character")
    failures = failures + check_error(lex_error_code(1), output.error_start(1), output.error_end(1), output.error_message(1), "E-LEX-2", 3, 4, "escaped identifier must start with a valid identifier character")
    output.free()
    let freed_source: Int = free_string(source)
    var unterminated_builder: Line = line_new()
    let wrote_unterminated_open: Int = unterminated_builder.byte(96)
    let wrote_unterminated_body: Int = unterminated_builder.text("ab")
    let unterminated_source: String = unterminated_builder.finish()
    var unterminated_output: LexOutput = lex_new()
    let unterminated_count: Int = unterminated_output.lex_all(unterminated_source.view())
    failures = failures + check(unterminated_count == 1)
    failures = failures + check(unterminated_output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), unterminated_output.error_start(0), unterminated_output.error_end(0), unterminated_output.error_message(0), "E-LEX-1", 0, 3, "unterminated escaped identifier")
    unterminated_output.free()
    let freed_unterminated_source: Int = free_string(unterminated_source)
    return failures
}

/// `f"x"` is one format-string token whose text decodes escapes like a string:
/// a bare `f` stays an identifier.
fn check_format_string() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_f: Int = builder.byte(102)
    let wrote_open: Int = builder.byte(34)
    let wrote_a: Int = builder.byte(97)
    let wrote_bs: Int = builder.byte(92)
    let wrote_n: Int = builder.byte(110)
    let wrote_close: Int = builder.byte(34)
    let source: String = builder.finish()
    var text_builder: Line = line_new()
    let wrote_text_a: Int = text_builder.byte(97)
    let wrote_text_lf: Int = text_builder.byte(10)
    let expected: String = text_builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 2)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "FormatString", 0, 6, expected)
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Eof", 6, 6, "")
    output.free()
    let freed_source: Int = free_string(source)
    let bare: String = "f"
    var bare_output: LexOutput = lex_new()
    let bare_count: Int = bare_output.lex_all(bare.view())
    failures = failures + check(bare_count == 2)
    failures = failures + check_token(token_kind_name(bare_output.token_kind(0)), bare_output.token_start(0), bare_output.token_end(0), bare_output.token_text(bare.view(), 0), "Ident", 0, 1, "f")
    bare_output.free()
    let freed_bare: Int = free_string(bare)
    return failures
}

/// `\r` decodes, and `\xNN` is accepted at both ends of its ASCII range:
/// `\x00` keeps the NUL inside the text and `\x7F` is the highest allowed byte.
fn check_string_more_escapes() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(34)
    let wrote_bs_cr: Int = builder.byte(92)
    let wrote_cr: Int = builder.byte(114)
    let wrote_bs_nul: Int = builder.byte(92)
    let wrote_x_nul: Int = builder.byte(120)
    let wrote_zero_1: Int = builder.byte(48)
    let wrote_zero_2: Int = builder.byte(48)
    let wrote_bs_lf: Int = builder.byte(92)
    let wrote_x_lf: Int = builder.byte(120)
    let wrote_zero_3: Int = builder.byte(48)
    let wrote_a: Int = builder.byte(65)
    let wrote_bs_del: Int = builder.byte(92)
    let wrote_x_del: Int = builder.byte(120)
    let wrote_seven: Int = builder.byte(55)
    let wrote_f: Int = builder.byte(70)
    let wrote_close: Int = builder.byte(34)
    let source: String = builder.finish()
    var text_builder: Line = line_new()
    let wrote_text_cr: Int = text_builder.byte(13)
    let wrote_text_nul: Int = text_builder.byte(0)
    let wrote_text_lf: Int = text_builder.byte(10)
    let wrote_text_del: Int = text_builder.byte(127)
    let expected: String = text_builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 2)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "String", 0, 16, expected)
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Eof", 16, 16, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// A raw line break inside a string is content: only a backslash before a line
/// break is rejected, so both LF and CR reach `Token::text` unchanged.
fn check_string_literal_line_breaks() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(34)
    let wrote_a: Int = builder.byte(97)
    let wrote_lf: Int = builder.byte(10)
    let wrote_b: Int = builder.byte(98)
    let wrote_cr: Int = builder.byte(13)
    let wrote_c: Int = builder.byte(99)
    let wrote_close: Int = builder.byte(34)
    let source: String = builder.finish()
    var text_builder: Line = line_new()
    let wrote_text_a: Int = text_builder.byte(97)
    let wrote_text_lf: Int = text_builder.byte(10)
    let wrote_text_b: Int = text_builder.byte(98)
    let wrote_text_cr: Int = text_builder.byte(13)
    let wrote_text_c: Int = text_builder.byte(99)
    let expected: String = text_builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 2)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "String", 0, 7, expected)
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Eof", 7, 7, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// A literal that runs out of input is one unterminated diagnostic spanning the
/// whole literal: after a body, right after a backslash, behind `f`, and after
/// a truncated `\x` escape.
fn check_string_at_end_of_file() -> Int {
    var failures: Int = 0
    var body_builder: Line = line_new()
    let wrote_body_open: Int = body_builder.byte(34)
    let wrote_body_text: Int = body_builder.text("abc")
    let wrote_body_bs: Int = body_builder.byte(92)
    let body_source: String = body_builder.finish()
    var body_output: LexOutput = lex_new()
    let body_count: Int = body_output.lex_all(body_source.view())
    failures = failures + check(body_count == 1)
    failures = failures + check(body_output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), body_output.error_start(0), body_output.error_end(0), body_output.error_message(0), "E-LEX-1", 0, 5, "unterminated string literal")
    failures = failures + check_token(token_kind_name(body_output.token_kind(0)), body_output.token_start(0), body_output.token_end(0), body_output.token_text(body_source.view(), 0), "Eof", 5, 5, "")
    body_output.free()
    let freed_body_source: Int = free_string(body_source)
    var escape_builder: Line = line_new()
    let wrote_escape_open: Int = escape_builder.byte(34)
    let wrote_escape_a: Int = escape_builder.byte(97)
    let wrote_escape_bs: Int = escape_builder.byte(92)
    let escape_source: String = escape_builder.finish()
    var escape_output: LexOutput = lex_new()
    let escape_count: Int = escape_output.lex_all(escape_source.view())
    failures = failures + check(escape_count == 1)
    failures = failures + check(escape_output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), escape_output.error_start(0), escape_output.error_end(0), escape_output.error_message(0), "E-LEX-1", 0, 3, "unterminated string literal")
    failures = failures + check_token(token_kind_name(escape_output.token_kind(0)), escape_output.token_start(0), escape_output.token_end(0), escape_output.token_text(escape_source.view(), 0), "Eof", 3, 3, "")
    escape_output.free()
    let freed_escape_source: Int = free_string(escape_source)
    var format_builder: Line = line_new()
    let wrote_format_f: Int = format_builder.byte(102)
    let wrote_format_open: Int = format_builder.byte(34)
    let wrote_format_text: Int = format_builder.text("abc")
    let format_source: String = format_builder.finish()
    var format_output: LexOutput = lex_new()
    let format_count: Int = format_output.lex_all(format_source.view())
    failures = failures + check(format_count == 1)
    failures = failures + check(format_output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), format_output.error_start(0), format_output.error_end(0), format_output.error_message(0), "E-LEX-1", 0, 5, "unterminated string literal")
    failures = failures + check_token(token_kind_name(format_output.token_kind(0)), format_output.token_start(0), format_output.token_end(0), format_output.token_text(format_source.view(), 0), "Eof", 5, 5, "")
    format_output.free()
    let freed_format_source: Int = free_string(format_source)
    var hex_builder: Line = line_new()
    let wrote_hex_open: Int = hex_builder.byte(34)
    let wrote_hex_bs: Int = hex_builder.byte(92)
    let wrote_hex_x: Int = hex_builder.byte(120)
    let wrote_hex_digit: Int = hex_builder.byte(49)
    let hex_source: String = hex_builder.finish()
    var hex_output: LexOutput = lex_new()
    let hex_count: Int = hex_output.lex_all(hex_source.view())
    failures = failures + check(hex_count == 1)
    failures = failures + check(hex_output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), hex_output.error_start(0), hex_output.error_end(0), hex_output.error_message(0), "E-LEX-1", 1, 4, incomplete_hex_expected())
    failures = failures + check_token(token_kind_name(hex_output.token_kind(0)), hex_output.token_start(0), hex_output.token_end(0), hex_output.token_text(hex_source.view(), 0), "Eof", 4, 4, "")
    hex_output.free()
    let freed_hex_source: Int = free_string(hex_source)
    return failures
}

/// `/` inside a string is content: comment dispatch only sees `/` at a token
/// boundary, so `"//"` and `"/*"` are ordinary literals.
fn check_slashes_are_string_content() -> Int {
    var failures: Int = 0
    var line_builder: Line = line_new()
    let wrote_line_open: Int = line_builder.byte(34)
    let wrote_line_slash1: Int = line_builder.byte(47)
    let wrote_line_slash2: Int = line_builder.byte(47)
    let wrote_line_close: Int = line_builder.byte(34)
    let line_source: String = line_builder.finish()
    var line_output: LexOutput = lex_new()
    let line_count: Int = line_output.lex_all(line_source.view())
    failures = failures + check(line_count == 2)
    failures = failures + check(line_output.error_count() == 0)
    failures = failures + check_token(token_kind_name(line_output.token_kind(0)), line_output.token_start(0), line_output.token_end(0), line_output.token_text(line_source.view(), 0), "String", 0, 4, "//")
    line_output.free()
    let freed_line_source: Int = free_string(line_source)
    var block_builder: Line = line_new()
    let wrote_block_open: Int = block_builder.byte(34)
    let wrote_block_slash: Int = block_builder.byte(47)
    let wrote_block_star: Int = block_builder.byte(42)
    let wrote_block_close: Int = block_builder.byte(34)
    let block_source: String = block_builder.finish()
    var block_output: LexOutput = lex_new()
    let block_count: Int = block_output.lex_all(block_source.view())
    failures = failures + check(block_count == 2)
    failures = failures + check(block_output.error_count() == 0)
    failures = failures + check_token(token_kind_name(block_output.token_kind(0)), block_output.token_start(0), block_output.token_end(0), block_output.token_text(block_source.view(), 0), "String", 0, 4, "/*")
    block_output.free()
    let freed_block_source: Int = free_string(block_source)
    return failures
}

/// Literals can sit next to each other: `"a"f"b"` is a string then a format
/// string, and `af"x"` is the identifier `af` then a string (the `f` prefix
/// only counts at a token boundary).
fn check_adjacent_literals() -> Int {
    var failures: Int = 0
    var pair_builder: Line = line_new()
    let wrote_pair_open1: Int = pair_builder.byte(34)
    let wrote_pair_a: Int = pair_builder.byte(97)
    let wrote_pair_close1: Int = pair_builder.byte(34)
    let wrote_pair_f: Int = pair_builder.byte(102)
    let wrote_pair_open2: Int = pair_builder.byte(34)
    let wrote_pair_b: Int = pair_builder.byte(98)
    let wrote_pair_close2: Int = pair_builder.byte(34)
    let pair_source: String = pair_builder.finish()
    var pair_output: LexOutput = lex_new()
    let pair_count: Int = pair_output.lex_all(pair_source.view())
    failures = failures + check(pair_count == 3)
    failures = failures + check(pair_output.error_count() == 0)
    failures = failures + check_token(token_kind_name(pair_output.token_kind(0)), pair_output.token_start(0), pair_output.token_end(0), pair_output.token_text(pair_source.view(), 0), "String", 0, 3, "a")
    failures = failures + check_token(token_kind_name(pair_output.token_kind(1)), pair_output.token_start(1), pair_output.token_end(1), pair_output.token_text(pair_source.view(), 1), "FormatString", 3, 7, "b")
    failures = failures + check_token(token_kind_name(pair_output.token_kind(2)), pair_output.token_start(2), pair_output.token_end(2), pair_output.token_text(pair_source.view(), 2), "Eof", 7, 7, "")
    pair_output.free()
    let freed_pair_source: Int = free_string(pair_source)
    var ident_builder: Line = line_new()
    let wrote_ident_a: Int = ident_builder.byte(97)
    let wrote_ident_f: Int = ident_builder.byte(102)
    let wrote_ident_open: Int = ident_builder.byte(34)
    let wrote_ident_x: Int = ident_builder.byte(120)
    let wrote_ident_close: Int = ident_builder.byte(34)
    let ident_source: String = ident_builder.finish()
    var ident_output: LexOutput = lex_new()
    let ident_count: Int = ident_output.lex_all(ident_source.view())
    failures = failures + check(ident_count == 3)
    failures = failures + check(ident_output.error_count() == 0)
    failures = failures + check_token(token_kind_name(ident_output.token_kind(0)), ident_output.token_start(0), ident_output.token_end(0), ident_output.token_text(ident_source.view(), 0), "Ident", 0, 2, "af")
    failures = failures + check_token(token_kind_name(ident_output.token_kind(1)), ident_output.token_start(1), ident_output.token_end(1), ident_output.token_text(ident_source.view(), 1), "String", 2, 5, "x")
    failures = failures + check_token(token_kind_name(ident_output.token_kind(2)), ident_output.token_start(2), ident_output.token_end(2), ident_output.token_text(ident_source.view(), 2), "Eof", 5, 5, "")
    ident_output.free()
    let freed_ident_source: Int = free_string(ident_source)
    return failures
}

/// `f""` is an empty format string, and an escape error inside one spans the
/// escape only before the malformed literal is skipped.
fn check_format_string_diagnostics() -> Int {
    var failures: Int = 0
    var empty_builder: Line = line_new()
    let wrote_empty_f: Int = empty_builder.byte(102)
    let wrote_empty_open: Int = empty_builder.byte(34)
    let wrote_empty_close: Int = empty_builder.byte(34)
    let empty_source: String = empty_builder.finish()
    var empty_output: LexOutput = lex_new()
    let empty_count: Int = empty_output.lex_all(empty_source.view())
    failures = failures + check(empty_count == 2)
    failures = failures + check(empty_output.error_count() == 0)
    failures = failures + check_token(token_kind_name(empty_output.token_kind(0)), empty_output.token_start(0), empty_output.token_end(0), empty_output.token_text(empty_source.view(), 0), "FormatString", 0, 3, "")
    empty_output.free()
    let freed_empty_source: Int = free_string(empty_source)
    var bad_builder: Line = line_new()
    let wrote_bad_f: Int = bad_builder.byte(102)
    let wrote_bad_open: Int = bad_builder.byte(34)
    let wrote_bad_a: Int = bad_builder.byte(97)
    let wrote_bad_bs: Int = bad_builder.byte(92)
    let wrote_bad_q: Int = bad_builder.byte(113)
    let wrote_bad_b: Int = bad_builder.byte(98)
    let wrote_bad_close: Int = bad_builder.byte(34)
    let bad_source: String = bad_builder.finish()
    var bad_output: LexOutput = lex_new()
    let bad_count: Int = bad_output.lex_all(bad_source.view())
    failures = failures + check(bad_count == 1)
    failures = failures + check(bad_output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), bad_output.error_start(0), bad_output.error_end(0), bad_output.error_message(0), "E-LEX-1", 3, 5, unknown_escape_expected(113))
    failures = failures + check_token(token_kind_name(bad_output.token_kind(0)), bad_output.token_start(0), bad_output.token_end(0), bad_output.token_text(bad_source.view(), 0), "Eof", 7, 7, "")
    bad_output.free()
    let freed_bad_source: Int = free_string(bad_source)
    return failures
}

/// `\x00` decodes to a NUL the text keeps, and a non-hex digit ends `\xNN`
/// early as the incomplete-escape diagnostic even when more input follows.
fn check_hex_escape_edges() -> Int {
    var failures: Int = 0
    var nul_builder: Line = line_new()
    let wrote_nul_open: Int = nul_builder.byte(34)
    let wrote_nul_bs: Int = nul_builder.byte(92)
    let wrote_nul_x: Int = nul_builder.byte(120)
    let wrote_nul_zero1: Int = nul_builder.byte(48)
    let wrote_nul_zero2: Int = nul_builder.byte(48)
    let wrote_nul_close: Int = nul_builder.byte(34)
    let nul_source: String = nul_builder.finish()
    var nul_text: Line = line_new()
    let wrote_nul_text: Int = nul_text.byte(0)
    let nul_expected: String = nul_text.finish()
    var nul_output: LexOutput = lex_new()
    let nul_count: Int = nul_output.lex_all(nul_source.view())
    failures = failures + check(nul_count == 2)
    failures = failures + check(nul_output.error_count() == 0)
    failures = failures + check_token(token_kind_name(nul_output.token_kind(0)), nul_output.token_start(0), nul_output.token_end(0), nul_output.token_text(nul_source.view(), 0), "String", 0, 6, nul_expected)
    nul_output.free()
    let freed_nul_source: Int = free_string(nul_source)
    var short_builder: Line = line_new()
    let wrote_short_open: Int = short_builder.byte(34)
    let wrote_short_bs: Int = short_builder.byte(92)
    let wrote_short_x: Int = short_builder.byte(120)
    let wrote_short_digit: Int = short_builder.byte(52)
    let wrote_short_z: Int = short_builder.byte(122)
    let wrote_short_close: Int = short_builder.byte(34)
    let short_source: String = short_builder.finish()
    var short_output: LexOutput = lex_new()
    let short_count: Int = short_output.lex_all(short_source.view())
    failures = failures + check(short_count == 1)
    failures = failures + check(short_output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), short_output.error_start(0), short_output.error_end(0), short_output.error_message(0), "E-LEX-1", 1, 4, incomplete_hex_expected())
    failures = failures + check_token(token_kind_name(short_output.token_kind(0)), short_output.token_start(0), short_output.token_end(0), short_output.token_text(short_source.view(), 0), "Eof", 6, 6, "")
    short_output.free()
    let freed_short_source: Int = free_string(short_source)
    return failures
}

/// DP3 byte model: an unknown escape whose escaped byte is non-ASCII reports
/// that one byte and is cleaned up like any other malformed literal. The
/// reference decodes the codepoint, so it spans all of its UTF-8 bytes (1..4
/// here) and its message carries the character instead of the raw byte.
fn check_non_ascii_escape_bytes() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_open: Int = builder.byte(34)
    let wrote_bs: Int = builder.byte(92)
    let wrote_lead: Int = builder.byte(195)
    let wrote_continuation: Int = builder.byte(169)
    let wrote_close: Int = builder.byte(34)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 1)
    failures = failures + check(output.error_count() == 1)
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 1, 3, unknown_escape_expected(195))
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Eof", 5, 5, "")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// A small T0-shaped program: the token stream a real file starts with, plus
/// the line comment that becomes trivia.
fn check_snippet() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_fn: Int = builder.text("fn main() -> Int {")
    let wrote_lf1: Int = builder.byte(10)
    let wrote_indent: Int = builder.text("    ")
    let wrote_comment: Int = builder.text("// entry")
    let wrote_lf2: Int = builder.byte(10)
    let wrote_body: Int = builder.text("    return 0")
    let wrote_lf3: Int = builder.byte(10)
    let wrote_close: Int = builder.text("}")
    let wrote_lf4: Int = builder.byte(10)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 11)
    failures = failures + check(output.trivia_count() == 1)
    failures = failures + check(output.error_count() == 0)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Fn", 0, 2, "fn")
    failures = failures + check_token(token_kind_name(output.token_kind(1)), output.token_start(1), output.token_end(1), output.token_text(source.view(), 1), "Ident", 3, 7, "main")
    failures = failures + check_token(token_kind_name(output.token_kind(2)), output.token_start(2), output.token_end(2), output.token_text(source.view(), 2), "LParen", 7, 8, "(")
    failures = failures + check_token(token_kind_name(output.token_kind(3)), output.token_start(3), output.token_end(3), output.token_text(source.view(), 3), "RParen", 8, 9, ")")
    failures = failures + check_token(token_kind_name(output.token_kind(4)), output.token_start(4), output.token_end(4), output.token_text(source.view(), 4), "Arrow", 10, 12, "->")
    failures = failures + check_token(token_kind_name(output.token_kind(5)), output.token_start(5), output.token_end(5), output.token_text(source.view(), 5), "Ident", 13, 16, "Int")
    failures = failures + check_token(token_kind_name(output.token_kind(6)), output.token_start(6), output.token_end(6), output.token_text(source.view(), 6), "LBrace", 17, 18, "{")
    failures = failures + check_token(token_kind_name(output.token_kind(7)), output.token_start(7), output.token_end(7), output.token_text(source.view(), 7), "Return", 36, 42, "return")
    failures = failures + check_token(token_kind_name(output.token_kind(8)), output.token_start(8), output.token_end(8), output.token_text(source.view(), 8), "Int", 43, 44, "0")
    failures = failures + check_token(token_kind_name(output.token_kind(9)), output.token_start(9), output.token_end(9), output.token_text(source.view(), 9), "RBrace", 45, 46, "}")
    failures = failures + check_token(token_kind_name(output.token_kind(10)), output.token_start(10), output.token_end(10), output.token_text(source.view(), 10), "Eof", 47, 47, "")
    failures = failures + check_trivia(output.trivia_is_block(0), output.trivia_start(0), output.trivia_end(0), output.trivia_text(source.view(), 0), false, 23, 31, "// entry")
    output.free()
    let freed_source: Int = free_string(source)
    return failures
}

/// Non-ASCII outside comments and strings is one DP3 diagnostic per byte (the
/// reference sees one Unicode character); inside them bytes pass through.
fn check_non_ascii_bytes() -> Int {
    var failures: Int = 0
    var builder: Line = line_new()
    let wrote_c: Int = builder.text("caf")
    let wrote_lead: Int = builder.byte(195)
    let wrote_continuation: Int = builder.byte(169)
    let source: String = builder.finish()
    var output: LexOutput = lex_new()
    let count: Int = output.lex_all(source.view())
    failures = failures + check(count == 2)
    failures = failures + check(output.error_count() == 2)
    failures = failures + check_token(token_kind_name(output.token_kind(0)), output.token_start(0), output.token_end(0), output.token_text(source.view(), 0), "Ident", 0, 3, "caf")
    failures = failures + check_error(lex_error_code(0), output.error_start(0), output.error_end(0), output.error_message(0), "E-LEX-1", 3, 4, unexpected_expected(195))
    failures = failures + check_error(lex_error_code(1), output.error_start(1), output.error_end(1), output.error_message(1), "E-LEX-2", 4, 5, unexpected_expected(169))
    output.free()
    let freed_source: Int = free_string(source)
    var string_builder: Line = line_new()
    let wrote_string_open: Int = string_builder.byte(34)
    let wrote_string_lead: Int = string_builder.byte(195)
    let wrote_string_continuation: Int = string_builder.byte(169)
    let wrote_string_close: Int = string_builder.byte(34)
    let string_source: String = string_builder.finish()
    var string_text: Line = line_new()
    let wrote_text_lead: Int = string_text.byte(195)
    let wrote_text_continuation: Int = string_text.byte(169)
    let expected_text: String = string_text.finish()
    var string_output: LexOutput = lex_new()
    let string_count: Int = string_output.lex_all(string_source.view())
    failures = failures + check(string_count == 2)
    failures = failures + check(string_output.error_count() == 0)
    failures = failures + check_token(token_kind_name(string_output.token_kind(0)), string_output.token_start(0), string_output.token_end(0), string_output.token_text(string_source.view(), 0), "String", 0, 4, expected_text)
    string_output.free()
    let freed_string_source: Int = free_string(string_source)
    var comment_builder: Line = line_new()
    let wrote_comment_open: Int = comment_builder.text("/* ")
    let wrote_comment_lead: Int = comment_builder.byte(195)
    let wrote_comment_continuation: Int = comment_builder.byte(169)
    let wrote_comment_close: Int = comment_builder.text(" */")
    let comment_source: String = comment_builder.finish()
    var comment_text: Line = line_new()
    let wrote_comment_text_open: Int = comment_text.text("/* ")
    let wrote_comment_text_lead: Int = comment_text.byte(195)
    let wrote_comment_text_continuation: Int = comment_text.byte(169)
    let wrote_comment_text_close: Int = comment_text.text(" */")
    let expected_comment: String = comment_text.finish()
    var comment_output: LexOutput = lex_new()
    let comment_count: Int = comment_output.lex_all(comment_source.view())
    failures = failures + check(comment_count == 1)
    failures = failures + check(comment_output.error_count() == 0)
    failures = failures + check(comment_output.trivia_count() == 1)
    failures = failures + check_trivia(comment_output.trivia_is_block(0), comment_output.trivia_start(0), comment_output.trivia_end(0), comment_output.trivia_text(comment_source.view(), 0), true, 0, 8, expected_comment)
    comment_output.free()
    let freed_comment_source: Int = free_string(comment_source)
    return failures
}

/// The diagnostic code is `E-LEX-` plus the one-based error position.
fn check_error_codes() -> Int {
    var failures: Int = 0
    failures = failures + same(lex_error_code(0), "E-LEX-1")
    failures = failures + same(lex_error_code(9), "E-LEX-10")
    return failures
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_empty()
    failures = failures + check_whitespace()
    failures = failures + check_line_comment()
    failures = failures + check_line_comment_at_eof()
    failures = failures + check_block_comment()
    failures = failures + check_unterminated_block_comment()
    failures = failures + check_unterminated_string()
    failures = failures + check_numbers()
    failures = failures + check_number_errors()
    failures = failures + check_operator_pairs()
    failures = failures + check_single_operators()
    failures = failures + check_string_escapes()
    failures = failures + check_hex_escape_errors()
    failures = failures + check_unknown_escape_recovery()
    failures = failures + check_escape_across_line()
    failures = failures + check_escaped_identifiers()
    failures = failures + check_escaped_identifier_errors()
    failures = failures + check_format_string()
    failures = failures + check_string_more_escapes()
    failures = failures + check_string_literal_line_breaks()
    failures = failures + check_string_at_end_of_file()
    failures = failures + check_slashes_are_string_content()
    failures = failures + check_adjacent_literals()
    failures = failures + check_format_string_diagnostics()
    failures = failures + check_hex_escape_edges()
    failures = failures + check_non_ascii_escape_bytes()
    failures = failures + check_snippet()
    failures = failures + check_non_ascii_bytes()
    failures = failures + check_error_codes()
    return failures
}
