package selfhost.frontend

// The B1 frontend scaffold library unit.
//
// Every QLFE primitive lives in a sibling module so later slices can grow one
// stage at a time: `dump` renders records, `span` owns byte ranges, `token`
// owns the frozen token vocabulary. This file only re-exports that surface at
// the package root, because `ql test` (and downstream packages) can only import
// `pub` items of the package's library unit.
//
// This slice deliberately contains no lexer, parser or HIR code: a file dumps
// an empty token stream (one end-of-stream token) and a line table, which keeps
// the QLFE framing byte-exact while the real stages are still missing.

use selfhost.frontend.dump.attr_bool as dump_attr_bool
use selfhost.frontend.dump.attr_num as dump_attr_num
use selfhost.frontend.dump.attr_str as dump_attr_str
use selfhost.frontend.dump.counts_summary as dump_counts_summary
use selfhost.frontend.dump.diag_record as dump_diag_record
use selfhost.frontend.dump.document as dump_document
use selfhost.frontend.dump.end_record as dump_end_record
use selfhost.frontend.dump.esc as dump_esc
use selfhost.frontend.dump.file_record as dump_file_record
use selfhost.frontend.dump.meta_record as dump_meta_record
use selfhost.frontend.dump.mode_interface as dump_mode_interface
use selfhost.frontend.dump.mode_source as dump_mode_source
use selfhost.frontend.dump.out_path as dump_out_path
use selfhost.frontend.dump.quoted as dump_quoted
use selfhost.frontend.dump.sha_placeholder as dump_sha_placeholder
use selfhost.frontend.dump.tok_record as dump_tok_record
use selfhost.frontend.dump.triv_record as dump_triv_record
use selfhost.frontend.span.Span as Span
use selfhost.frontend.span.eof_span as span_eof_span
use selfhost.frontend.span.line_record as span_line_record
use selfhost.frontend.span.span_text as span_span_text
use selfhost.frontend.span.line_col_text as span_impl_line_col
use selfhost.frontend.span.line_count as span_impl_line_count
use selfhost.frontend.span.line_start_at as span_impl_line_start
use selfhost.frontend.span.line_table as span_impl_line_table
use selfhost.frontend.span.lines_count as span_impl_lines_count
use selfhost.frontend.span.locate_text as span_impl_locate_text
use selfhost.frontend.span.slice_for_line as span_impl_slice_line
use selfhost.frontend.token.Token as Token
use selfhost.frontend.token.TokenKind as TokenKind
use selfhost.frontend.token.eof_token as token_eof_token
use selfhost.frontend.token.token_kind_name as token_token_kind_name
use selfhost.frontend.token.{is_valid_identifier as token_is_valid_identifier, keyword_kind as token_keyword_kind, punctuation_kind as token_punctuation_kind, token_kind_at as token_token_kind_at}
use selfhost.frontend.lexer.LexOutput as LexOutput
use selfhost.frontend.lexer.lex_error_code as lexer_lex_error_code
use selfhost.frontend.lexer.lex_new as lexer_lex_new
use std.option.Option as Option
use std.string.StringView as StringView

// ---- dump primitives -------------------------------------------------------

pub fn esc(text: String) -> String {
    return dump_esc(text)
}

pub fn quoted(text: String) -> String {
    return dump_quoted(text)
}

pub fn attr_str(key: String, value: String) -> String {
    return dump_attr_str(key, value)
}

pub fn attr_num(key: String, value: Int) -> String {
    return dump_attr_num(key, value)
}

pub fn attr_bool(key: String, value: Bool) -> String {
    return dump_attr_bool(key, value)
}

pub fn counts_summary(lines: Int, tokens: Int, trivia: Int, errors: Int, nodes: Int) -> String {
    return dump_counts_summary(lines, tokens, trivia, errors, nodes)
}

pub fn file_record(relative: String) -> String {
    return dump_file_record(relative)
}

pub fn meta_record(sha: String, mode: String, stage: String, counts: String) -> String {
    return dump_meta_record(sha, mode, stage, counts)
}

pub fn triv_record(kind: String, text: String, span: String) -> String {
    return dump_triv_record(kind, text, span)
}

pub fn tok_record(index: Int, kind: String, text: String, span: String, eof: Bool) -> String {
    return dump_tok_record(index, kind, text, span, eof)
}

pub fn diag_record(index: Int, code: String, span: String, msg: String) -> String {
    return dump_diag_record(index, code, span, msg)
}

pub fn end_record() -> String {
    return dump_end_record()
}

pub fn document(
    relative: String,
    sha: String,
    mode: String,
    stage: String,
    counts: String,
    records: String,
) -> String {
    return dump_document(relative, sha, mode, stage, counts, records)
}

pub fn out_path(dir: String, relative: String) -> String {
    return dump_out_path(dir, relative)
}

pub fn sha_placeholder() -> String {
    return dump_sha_placeholder()
}

pub fn mode_source() -> String {
    return dump_mode_source()
}

pub fn mode_interface() -> String {
    return dump_mode_interface()
}

// ---- span primitives -------------------------------------------------------

pub fn line_record(index: Int, start: Int) -> String {
    return span_line_record(index, start)
}

pub fn span_text_between(start: Int, end: Int) -> String {
    return span_span_text(Span.new(start, end))
}

pub fn eof_span_text(offset: Int) -> String {
    return span_span_text(span_eof_span(offset))
}

// ---- token primitives ------------------------------------------------------

pub fn eof_token(offset: Int) -> Token {
    return token_eof_token(offset)
}

pub fn token_kind_name(kind: TokenKind) -> String {
    return token_token_kind_name(kind)
}

/// The dump name of the token at end of stream, `"Eof"` for every offset.
pub fn eof_kind_name(offset: Int) -> String {
    let token: Token = token_eof_token(offset)
    return token_token_kind_name(token.kind())
}

// ---- L2 token tables -------------------------------------------------------

pub fn token_kind_at(index: Int) -> Option[TokenKind] {
    return token_token_kind_at(index)
}

pub fn keyword_kind(text: StringView) -> Option[TokenKind] {
    return token_keyword_kind(text)
}

pub fn punctuation_kind(text: StringView) -> Option[TokenKind] {
    return token_punctuation_kind(text)
}

pub fn is_valid_identifier(text: StringView) -> Bool {
    return token_is_valid_identifier(text)
}

// ---- span base layer: line tables and byte-offset positions ----------------

/// The number of tabulated line starts, the count of the span stage's `LINE`
/// rows (`1` for the empty source).
pub fn span_line_count(source: String) -> Int {
    return span_impl_line_count(source)
}

/// Byte offset at which one-based `line` starts, or `-1` when it has none.
pub fn span_line_start(source: String, line: Int) -> Int {
    return span_impl_line_start(source, line)
}

/// The `line:column` rendering of one byte offset (the oracle `span=l:c` arm).
pub fn span_line_col(source: String, offset: Int) -> String {
    return span_impl_line_col(source, offset)
}

/// The `line:column-line:column` rendering of a byte range.
pub fn span_locate_text(source: String, start: Int, end: Int) -> String {
    return span_impl_locate_text(source, start, end)
}

/// One line with Rust `str::lines` semantics; the empty string when the line
/// does not exist (the line terminator and its preceding `\r` are dropped).
pub fn span_slice_line(source: String, line: Int) -> String {
    return span_impl_slice_line(source, line)
}

/// The number of lines Rust `str::lines` would yield.
pub fn span_lines_count(source: String) -> Int {
    return span_impl_lines_count(source)
}

/// The whole span stage block: one `LINE idx=N start=OFFSET` row per line.
pub fn span_line_table(source: String) -> String {
    return span_impl_line_table(source)
}

// ---- L3 lexer: tokens, trivia and recoverable errors ------------------------

/// A fresh, empty lexer output; `lex_all` on it fills the three channels.
pub fn lex_new() -> LexOutput {
    return lexer_lex_new()
}

/// The dump diagnostic code of lex error `index` (`E-LEX-N`, one-based).
pub fn lex_error_code(index: Int) -> String {
    return lexer_lex_error_code(index)
}
