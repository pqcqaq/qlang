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
use selfhost.frontend.dump.sha256_hex as dump_sha256_hex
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
use selfhost.frontend.ast.{arena_binary_op_code as ast_impl_binary_op_code, arena_binary_op_name as ast_impl_binary_op_name, arena_kind_count as ast_impl_kind_count, arena_kind_name_at as ast_impl_kind_name_at, arena_len as ast_impl_arena_len, arena_new as ast_impl_arena_new, arena_release as ast_impl_arena_release, arena_receiver_name as ast_impl_receiver_name, arena_unary_op_code as ast_impl_unary_op_code, arena_unary_op_name as ast_impl_unary_op_name, arena_vis_name as ast_impl_vis_name}
use selfhost.frontend.ast.{arena_node_add_flag as ast_impl_node_add_flag, arena_node_aux_span_end as ast_impl_node_aux_span_end, arena_node_aux_span_start as ast_impl_node_aux_span_start, arena_node_child_at as ast_impl_node_child_at, arena_node_child_count as ast_impl_node_child_count, arena_node_child_label as ast_impl_node_child_label, arena_node_detail as ast_impl_node_detail, arena_node_flags as ast_impl_node_flags, arena_node_has_flag as ast_impl_node_has_flag, arena_node_kind_index as ast_impl_node_kind_index, arena_node_kind_name as ast_impl_node_kind_name, arena_node_name as ast_impl_node_name, arena_node_new as ast_impl_node_new, arena_node_push_child as ast_impl_node_push_child, arena_node_set_aux_span as ast_impl_node_set_aux_span, arena_node_set_detail as ast_impl_node_set_detail, arena_node_set_flags as ast_impl_node_set_flags, arena_node_set_name as ast_impl_node_set_name, arena_node_set_span as ast_impl_node_set_span, arena_node_set_text as ast_impl_node_set_text, arena_node_span_end as ast_impl_node_span_end, arena_node_span_start as ast_impl_node_span_start, arena_node_text as ast_impl_node_text, arena_node_valid as ast_impl_node_valid}
use selfhost.frontend.ast.{flag_async as ast_impl_flag_async, flag_bool_value as ast_impl_flag_bool_value, flag_data as ast_impl_flag_data, flag_extern as ast_impl_flag_extern, flag_for_await as ast_impl_flag_for_await, flag_format_string as ast_impl_flag_format_string, flag_is_align as ast_impl_flag_is_align, flag_move_closure as ast_impl_flag_move_closure, flag_mutable as ast_impl_flag_mutable, flag_opaque as ast_impl_flag_opaque, flag_pointer_const as ast_impl_flag_pointer_const, flag_public as ast_impl_flag_public, flag_rest as ast_impl_flag_rest, flag_terminated as ast_impl_flag_terminated, flag_unsafe as ast_impl_flag_unsafe}
use selfhost.frontend.lexer.LexOutput as LexOutput
use selfhost.frontend.lexer.lex_error_code as lexer_lex_error_code
use selfhost.frontend.lexer.lex_new as lexer_lex_new
use selfhost.frontend.ast_dump.ast_stage_records as ast_dump_ast_stage_records
use selfhost.frontend.ast_dump.node_records as ast_dump_node_records
use selfhost.frontend.ast_dump.record_lines as ast_dump_record_lines
use selfhost.frontend.ast_dump.records_are_diags as ast_dump_records_are_diags
use std.option.Option as Option
use std.string.StringView as StringView
use selfhost.frontend.parser.{parser_aborted as parser_impl_aborted, parser_arena as parser_impl_arena, parser_at_eof as parser_impl_at_eof, parser_budget_exhausted as parser_impl_budget_exhausted, parser_compile as parser_impl_compile, parser_error_cap as parser_impl_error_cap, parser_error_code as parser_impl_error_code, parser_error_count as parser_impl_error_count, parser_error_end as parser_impl_error_end, parser_error_kind as parser_impl_error_kind, parser_error_message as parser_impl_error_message, parser_error_start as parser_impl_error_start, parser_free as parser_impl_free, parser_guard_count as parser_impl_guard_count, parser_item_at as parser_impl_item_at, parser_item_count as parser_impl_item_count, parser_lex_error_count as parser_impl_lex_error_count, parser_lex_error_end as parser_impl_lex_error_end, parser_lex_error_message as parser_impl_lex_error_message, parser_lex_error_start as parser_impl_lex_error_start, parser_lex_failed as parser_impl_lex_failed, parser_mark as parser_impl_mark, parser_max_depth as parser_impl_max_depth, parser_max_nesting as parser_impl_max_nesting, parser_new as parser_impl_new, parser_ok as parser_impl_ok, parser_overflowed as parser_impl_overflowed, parser_package as parser_impl_package, parser_pos as parser_impl_pos, parser_reset as parser_impl_reset, parser_run as parser_impl_run, parser_use_at as parser_impl_use_at, parser_use_count as parser_impl_use_count}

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

pub fn document(relative: String, sha: String, mode: String, stage: String, counts: String, records: String) -> String {
    return dump_document(relative, sha, mode, stage, counts, records)
}

pub fn out_path(dir: String, relative: String) -> String {
    return dump_out_path(dir, relative)
}

pub fn sha256_hex(text: String) -> String {
    return dump_sha256_hex(text)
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

// ---- ast arena layer: frozen DP2 arena and node accessors ------------------
//
// The arena is allocated by `ast_arena_new` and exposed as an opaque handle so
// the package root never has to name the arena struct (it stays private to
// `selfhost.frontend.ast`, which is frozen once P1 lands). Ids are `Int`; `-1`
// is the "none" id. Every mutator returns the value it set (`Bool`) or the id
// it created (`Int`).

/// Allocates an empty arena; empty pointer when the allocation failed.
pub fn ast_arena_new() -> *mut U8 {
    return ast_impl_arena_new()
}

/// Releases every block the arena owns. `0` on success, `-1` for an empty
/// handle.
pub fn ast_arena_free(arena: *mut U8) -> Int {
    return ast_impl_arena_release(arena)
}

/// Number of allocated node slots (also the id the next node will get).
pub fn ast_arena_len(arena: *mut U8) -> Int {
    return ast_impl_arena_len(arena)
}

/// Whether `id` names a live node slot.
pub fn ast_node_valid(arena: *mut U8, id: Int) -> Bool {
    return ast_impl_node_valid(arena, id)
}

/// Appends a node of kind-table index `kind`; returns its id, `-1` on failure.
pub fn ast_node_new(arena: *mut U8, kind: Int, start: Int, end: Int) -> Int {
    return ast_impl_node_new(arena, kind, start, end)
}

/// Kind-table index of the node's kind; `-1` when the id is invalid.
pub fn ast_node_kind(arena: *mut U8, id: Int) -> Int {
    return ast_impl_node_kind_index(arena, id)
}

/// Dump spelling of the node's kind (`Path`, `ExprBinary`, ...).
pub fn ast_node_kind_name(arena: *mut U8, id: Int) -> String {
    return ast_impl_node_kind_name(arena, id)
}

/// Byte start of the node's span.
pub fn ast_node_start(arena: *mut U8, id: Int) -> Int {
    return ast_impl_node_span_start(arena, id)
}

/// Byte end of the node's span.
pub fn ast_node_end(arena: *mut U8, id: Int) -> Int {
    return ast_impl_node_span_end(arena, id)
}

/// Rewrites the node's byte span.
pub fn ast_node_set_span(arena: *mut U8, id: Int, start: Int, end: Int) -> Bool {
    return ast_impl_node_set_span(arena, id, start, end)
}

/// Byte start of the node's auxiliary span (name/field/alias position).
pub fn ast_node_aux_start(arena: *mut U8, id: Int) -> Int {
    return ast_impl_node_aux_span_start(arena, id)
}

/// Byte end of the node's auxiliary span.
pub fn ast_node_aux_end(arena: *mut U8, id: Int) -> Int {
    return ast_impl_node_aux_span_end(arena, id)
}

/// Rewrites the node's auxiliary span.
pub fn ast_node_set_aux_span(arena: *mut U8, id: Int, start: Int, end: Int) -> Bool {
    return ast_impl_node_set_aux_span(arena, id, start, end)
}

/// Interned name (`""` when absent): identifier, field name, op spelling.
pub fn ast_node_name(arena: *mut U8, id: Int) -> String {
    return ast_impl_node_name(arena, id)
}

/// Interned text (`""` when absent): literal text, ABI, array length.
pub fn ast_node_text(arena: *mut U8, id: Int) -> String {
    return ast_impl_node_text(arena, id)
}

/// Sets the interned name from `name`; the arena keeps its own copy.
pub fn ast_node_set_name(arena: *mut U8, id: Int, name: String) -> Bool {
    return ast_impl_node_set_name(arena, id, name)
}

/// Sets the interned text from `text`; the arena keeps its own copy.
pub fn ast_node_set_text(arena: *mut U8, id: Int, text: String) -> Bool {
    return ast_impl_node_set_text(arena, id, text)
}

/// Raw flag word of the node.
pub fn ast_node_flags(arena: *mut U8, id: Int) -> Int {
    return ast_impl_node_flags(arena, id)
}

/// Replaces the whole flag word.
pub fn ast_node_set_flags(arena: *mut U8, id: Int, flags: Int) -> Bool {
    return ast_impl_node_set_flags(arena, id, flags)
}

/// Sets one flag bit, keeping the others.
pub fn ast_node_add_flag(arena: *mut U8, id: Int, flag: Int) -> Bool {
    return ast_impl_node_add_flag(arena, id, flag)
}

/// Whether one flag bit is set.
pub fn ast_node_has_flag(arena: *mut U8, id: Int, flag: Int) -> Bool {
    return ast_impl_node_has_flag(arena, id, flag)
}

/// Small non-boolean payload (group size, segment count, variant count).
pub fn ast_node_detail(arena: *mut U8, id: Int) -> Int {
    return ast_impl_node_detail(arena, id)
}

/// Replaces the small non-boolean payload.
pub fn ast_node_set_detail(arena: *mut U8, id: Int, detail: Int) -> Bool {
    return ast_impl_node_set_detail(arena, id, detail)
}

/// Number of direct children in insertion order.
pub fn ast_node_child_count(arena: *mut U8, id: Int) -> Int {
    return ast_impl_node_child_count(arena, id)
}

/// Child node id at `index`; `-1` when out of range.
pub fn ast_node_child_at(arena: *mut U8, id: Int, index: Int) -> Int {
    return ast_impl_node_child_at(arena, id, index)
}

/// Child path label at `index` (`path`, `generic.0`, ...); `""` out of range.
pub fn ast_node_child_label(arena: *mut U8, id: Int, index: Int) -> String {
    return ast_impl_node_child_label(arena, id, index)
}

/// Appends a labelled child edge; returns the edge id, `-1` on failure.
pub fn ast_node_push_child(arena: *mut U8, id: Int, label: String, child: Int) -> Int {
    return ast_impl_node_push_child(arena, id, label, child)
}

/// Variant count of the frozen node-kind table (79).
pub fn ast_kind_count() -> Int {
    return ast_impl_kind_count()
}

/// Whether `index` names a kind in the frozen table.
pub fn ast_kind_at(index: Int) -> Option[Int] {
    if index < 0 {
        return Option.None
    }
    if index >= ast_impl_kind_count() {
        return Option.None
    }
    return Option.Some(index)
}

/// Dump spelling at table `index`; `""` outside the table.
pub fn ast_kind_name_at(index: Int) -> String {
    return ast_impl_kind_name_at(index)
}

/// Code of binary operator spelling `text`; `0` when unknown.
pub fn ast_binary_op_code(text: StringView) -> Int {
    return ast_impl_binary_op_code(text)
}

/// Dump spelling of binary operator code; `""` when unknown.
pub fn ast_binary_op_name(code: Int) -> String {
    return ast_impl_binary_op_name(code)
}

/// Code of unary operator spelling `text`; `0` when unknown.
pub fn ast_unary_op_code(text: StringView) -> Int {
    return ast_impl_unary_op_code(text)
}

/// Dump spelling of unary operator code; `""` when unknown.
pub fn ast_unary_op_name(code: Int) -> String {
    return ast_impl_unary_op_name(code)
}

/// Receiver dump spelling (1..5); `""` when unknown.
pub fn ast_receiver_name(code: Int) -> String {
    return ast_impl_receiver_name(code)
}

/// `public`/`private` from the public bit.
pub fn ast_vis_name(flags: Int) -> String {
    return ast_impl_vis_name(flags)
}

/// Flag bit: `pub` item or field.
pub fn ast_flag_public() -> Int {
    return ast_impl_flag_public()
}

/// Flag bit: `async fn`.
pub fn ast_flag_async() -> Int {
    return ast_impl_flag_async()
}

/// Flag bit: `unsafe` item or constructor.
pub fn ast_flag_unsafe() -> Int {
    return ast_impl_flag_unsafe()
}

/// Flag bit: `let mut` / `var` statement.
pub fn ast_flag_mutable() -> Int {
    return ast_impl_flag_mutable()
}

/// Flag bit: format-string literal.
pub fn ast_flag_format_string() -> Int {
    return ast_impl_flag_format_string()
}

/// Flag bit: `move` closure.
pub fn ast_flag_move_closure() -> Int {
    return ast_impl_flag_move_closure()
}

/// Flag bit: terminated expression statement (`;`).
pub fn ast_flag_terminated() -> Int {
    return ast_impl_flag_terminated()
}

/// Flag bit: `extern` struct/enum.
pub fn ast_flag_extern() -> Int {
    return ast_impl_flag_extern()
}

/// Flag bit: `data` struct/enum.
pub fn ast_flag_data() -> Int {
    return ast_impl_flag_data()
}

/// Flag bit: opaque type alias.
pub fn ast_flag_opaque() -> Int {
    return ast_impl_flag_opaque()
}

/// Flag bit: struct pattern with `..`.
pub fn ast_flag_rest() -> Int {
    return ast_impl_flag_rest()
}

/// Flag bit: `const` pointer type.
pub fn ast_flag_pointer_const() -> Int {
    return ast_impl_flag_pointer_const()
}

/// Flag bit: `align_of` instead of `size_of`.
pub fn ast_flag_is_align() -> Int {
    return ast_impl_flag_is_align()
}

/// Flag bit: `for ... await`.
pub fn ast_flag_for_await() -> Int {
    return ast_impl_flag_for_await()
}

/// Flag bit: boolean literal / pattern value.
pub fn ast_flag_bool_value() -> Int {
    return ast_impl_flag_bool_value()
}

// ---- parser surface --------------------------------------------------------

/// Parse `source` in full mode and return the parser state handle.
pub fn parse_module(source: String) -> *mut U8 {
    return parser_impl_new(source, false)
}

/// Parse `source` in interface mode: function bodies are optional.
pub fn parse_module_interface(source: String) -> *mut U8 {
    return parser_impl_new(source, true)
}

/// Parse `source` and return the state handle in one call.
pub fn parse_compile(source: String, interface_mode: Bool) -> *mut U8 {
    return parser_impl_compile(source, interface_mode)
}

/// Run the parser; returns the number of items it retained.
pub fn parse_run(state: *mut U8) -> Int {
    return parser_impl_run(state)
}

/// Release the parser, its token stream, its arena and owned strings.
pub fn parse_free(state: *mut U8) -> Int {
    return parser_impl_free(state)
}

/// True when the module parsed with no diagnostics.
pub fn parse_ok(state: *mut U8) -> Bool {
    return parser_impl_ok(state)
}

/// True when lexing failed and parsing was skipped.
pub fn parse_lex_failed(state: *mut U8) -> Bool {
    return parser_impl_lex_failed(state)
}

/// True when a package/use failure aborted the parse.
pub fn parse_aborted(state: *mut U8) -> Bool {
    return parser_impl_aborted(state)
}

/// True when the diagnostic list hit its cap and dropped messages.
pub fn parse_overflowed(state: *mut U8) -> Bool {
    return parser_impl_overflowed(state)
}

/// True when the item/recovery guard stopped the driver.
pub fn parse_budget_exhausted(state: *mut U8) -> Bool {
    return parser_impl_budget_exhausted(state)
}

/// Number of stored parse diagnostics (bounded by `parse_error_cap`).
pub fn parse_error_count(state: *mut U8) -> Int {
    return parser_impl_error_count(state)
}

/// Source start of stored diagnostic `index`.
pub fn parse_error_start(state: *mut U8, index: Int) -> Int {
    return parser_impl_error_start(state, index)
}

/// Source end of stored diagnostic `index`.
pub fn parse_error_end(state: *mut U8, index: Int) -> Int {
    return parser_impl_error_end(state, index)
}

/// Numeric code of stored diagnostic `index`.
pub fn parse_error_kind(state: *mut U8, index: Int) -> Int {
    return parser_impl_error_kind(state, index)
}

/// Stable text code of stored diagnostic `index`, for example `E-PARSE-1`.
pub fn parse_error_code(state: *mut U8, index: Int) -> String {
    return parser_impl_error_code(state, index)
}

/// Message of stored diagnostic `index`; the caller owns the copy.
pub fn parse_error_message(state: *mut U8, index: Int) -> String {
    return parser_impl_error_message(state, index)
}

/// Largest number of diagnostics a parser keeps.
pub fn parse_error_cap() -> Int {
    return parser_impl_error_cap()
}

/// Largest nesting depth the parser recurses to.
pub fn parse_max_nesting() -> Int {
    return parser_impl_max_nesting()
}

/// Number of forced-progress guard hits.
pub fn parse_guard_count(state: *mut U8) -> Int {
    return parser_impl_guard_count(state)
}

/// Deepest nesting level the parser reached.
pub fn parse_max_depth(state: *mut U8) -> Int {
    return parser_impl_max_depth(state)
}

/// Current token index.
pub fn parse_pos(state: *mut U8) -> Int {
    return parser_impl_pos(state)
}

/// True when the cursor sits on the end-of-file token.
pub fn parse_at_eof(state: *mut U8) -> Bool {
    return parser_impl_at_eof(state)
}

/// The arena the parser writes into.
pub fn parse_arena(state: *mut U8) -> *mut U8 {
    return parser_impl_arena(state)
}

/// Node id of the package item, or `-1` when the module has none.
pub fn parse_package(state: *mut U8) -> Int {
    return parser_impl_package(state)
}

/// Number of `use` items the parser retained.
pub fn parse_use_count(state: *mut U8) -> Int {
    return parser_impl_use_count(state)
}

/// Node id of `use` item `index`.
pub fn parse_use_at(state: *mut U8, index: Int) -> Int {
    return parser_impl_use_at(state, index)
}

/// Number of top-level items the parser retained.
pub fn parse_item_count(state: *mut U8) -> Int {
    return parser_impl_item_count(state)
}

/// Node id of retained item `index`.
pub fn parse_item_at(state: *mut U8, index: Int) -> Int {
    return parser_impl_item_at(state, index)
}

/// Record a backtracking save point; returns its index or `-1`.
pub fn parse_mark(state: *mut U8) -> Int {
    return parser_impl_mark(state)
}

/// Restore a save point recorded by `parse_mark`.
pub fn parse_reset(state: *mut U8, mark_index: Int) -> Bool {
    return parser_impl_reset(state, mark_index)
}

/// Number of lexer diagnostics recorded so far.
pub fn parse_lex_error_count(state: *mut U8) -> Int {
    return parser_impl_lex_error_count(state)
}

/// Source start of lexer diagnostic `index`.
pub fn parse_lex_error_start(state: *mut U8, index: Int) -> Int {
    return parser_impl_lex_error_start(state, index)
}

/// Source end of lexer diagnostic `index`.
pub fn parse_lex_error_end(state: *mut U8, index: Int) -> Int {
    return parser_impl_lex_error_end(state, index)
}

/// Message of lexer diagnostic `index`; the caller owns the copy.
pub fn parse_lex_error_message(state: *mut U8, index: Int) -> String {
    return parser_impl_lex_error_message(state, index)
}

// ---- AST stage -------------------------------------------------------------

/// Render the AST stage record block for source.
///
/// interface_mode selects the dump mode of a .qi source. The caller owns
/// the returned record text.
pub fn ast_stage_records(source: String, interface_mode: Bool) -> String {
    return ast_dump_ast_stage_records(source, interface_mode)
}

/// Render arena node id and its subtree as NODE records.
pub fn ast_node_records(arena: *mut U8, source: String, id: Int, path: String) -> String {
    return ast_dump_node_records(arena, source, id, path)
}

/// Number of record lines in an AST stage record block.
pub fn ast_record_lines(records: String) -> Int {
    return ast_dump_record_lines(records)
}

/// True when an AST stage record block holds diagnostics (not NODE lines).
pub fn ast_records_are_diags(records: String) -> Bool {
    return ast_dump_records_are_diags(records)
}