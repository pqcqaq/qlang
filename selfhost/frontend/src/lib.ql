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
use selfhost.frontend.hir_dump.hir_records as hir_dump_records
use selfhost.frontend.hir_dump.hir_stage_records as hir_dump_stage_records
use selfhost.frontend.lower.lower_module as lower_lower_module
use selfhost.frontend.dump.normalize_relative as dump_normalize_relative
use std.option.Option as Option
use std.string.StringView as StringView
use selfhost.frontend.parser.{parser_aborted as parser_impl_aborted, parser_arena as parser_impl_arena, parser_at_eof as parser_impl_at_eof, parser_budget_exhausted as parser_impl_budget_exhausted, parser_compile as parser_impl_compile, parser_error_cap as parser_impl_error_cap, parser_error_code as parser_impl_error_code, parser_error_count as parser_impl_error_count, parser_error_end as parser_impl_error_end, parser_error_kind as parser_impl_error_kind, parser_error_message as parser_impl_error_message, parser_error_start as parser_impl_error_start, parser_free as parser_impl_free, parser_guard_count as parser_impl_guard_count, parser_item_at as parser_impl_item_at, parser_item_count as parser_impl_item_count, parser_lex_error_count as parser_impl_lex_error_count, parser_lex_error_end as parser_impl_lex_error_end, parser_lex_error_message as parser_impl_lex_error_message, parser_lex_error_start as parser_impl_lex_error_start, parser_lex_failed as parser_impl_lex_failed, parser_mark as parser_impl_mark, parser_max_depth as parser_impl_max_depth, parser_max_nesting as parser_impl_max_nesting, parser_new as parser_impl_new, parser_ok as parser_impl_ok, parser_overflowed as parser_impl_overflowed, parser_package as parser_impl_package, parser_pos as parser_impl_pos, parser_reset as parser_impl_reset, parser_run as parser_impl_run, parser_use_at as parser_impl_use_at, parser_use_count as parser_impl_use_count}
use selfhost.frontend.hir.{hir_arena_block as hir_impl_arena_block, hir_arena_expr as hir_impl_arena_expr, hir_arena_item as hir_impl_arena_item, hir_arena_local as hir_impl_arena_local, hir_arena_name as hir_impl_arena_name, hir_arena_none as hir_impl_arena_none, hir_arena_pattern as hir_impl_arena_pattern, hir_arena_stmt as hir_impl_arena_stmt, hir_arena_type as hir_impl_arena_type, hir_arena_width as hir_impl_arena_width}
use selfhost.frontend.hir.{hir_module_add_diag as hir_impl_module_add_diag, hir_module_add_item as hir_impl_module_add_item, hir_module_add_use as hir_impl_module_add_use, hir_module_diag_count as hir_impl_module_diag_count, hir_module_diag_end as hir_impl_module_diag_end, hir_module_diag_first as hir_impl_module_diag_first, hir_module_diag_kind as hir_impl_module_diag_kind, hir_module_diag_start as hir_impl_module_diag_start, hir_module_free as hir_impl_module_free, hir_module_item_at as hir_impl_module_item_at, hir_module_items_count as hir_impl_module_items_count, hir_module_items_first as hir_impl_module_items_first, hir_module_new as hir_impl_module_new, hir_module_ok as hir_impl_module_ok, hir_module_package as hir_impl_module_package, hir_module_set_diags as hir_impl_module_set_diags, hir_module_set_items as hir_impl_module_set_items, hir_module_set_package as hir_impl_module_set_package, hir_module_set_uses as hir_impl_module_set_uses, hir_module_use_at as hir_impl_module_use_at, hir_module_uses_count as hir_impl_module_uses_count, hir_module_uses_first as hir_impl_module_uses_first}
use selfhost.frontend.hir.{hir_entry_add as hir_impl_entry_add, hir_entry_add_flag as hir_impl_entry_add_flag, hir_entry_end as hir_impl_entry_end, hir_entry_flags as hir_impl_entry_flags, hir_entry_get as hir_impl_entry_get, hir_entry_has_flag as hir_impl_entry_has_flag, hir_entry_kind as hir_impl_entry_kind, hir_entry_len as hir_impl_entry_len, hir_entry_new as hir_impl_entry_new, hir_entry_payload as hir_impl_entry_payload, hir_entry_set as hir_impl_entry_set, hir_entry_set_flags as hir_impl_entry_set_flags, hir_entry_set_span as hir_impl_entry_set_span, hir_entry_start as hir_impl_entry_start, hir_entry_valid as hir_impl_entry_valid}
use selfhost.frontend.hir.{hir_pool_append as hir_impl_pool_append, hir_pool_get as hir_impl_pool_get, hir_pool_len as hir_impl_pool_len, hir_pool_set as hir_impl_pool_set}
use selfhost.frontend.hir.{hir_intern as hir_impl_intern, hir_string_copy as hir_impl_string_copy, hir_string_len as hir_impl_string_len, hir_string_view as hir_impl_string_view}
use selfhost.frontend.hir.{hir_inline_get as hir_impl_inline_get, hir_inline_new as hir_impl_inline_new, hir_inline_set as hir_impl_inline_set}
use selfhost.frontend.hir.{hir_call_arg_new as hir_impl_call_arg_new, hir_arm_new as hir_impl_arm_new, hir_field_new as hir_impl_field_new, hir_generic_new as hir_impl_generic_new, hir_litfield_new as hir_impl_litfield_new, hir_param_new as hir_impl_param_new, hir_patfield_new as hir_impl_patfield_new, hir_variant_new as hir_impl_variant_new, hir_where_new as hir_impl_where_new}
use selfhost.frontend.hir.{hir_diag_or_pattern_binding_mismatch as hir_impl_diag_or_pattern_binding_mismatch, hir_diag_or_pattern_top_level as hir_impl_diag_or_pattern_top_level, hir_diag_range_pattern_top_level as hir_impl_diag_range_pattern_top_level, hir_diag_width as hir_impl_diag_width}
use selfhost.frontend.hir.{hir_call_arg_named as hir_impl_call_arg_named, hir_call_arg_positional as hir_impl_call_arg_positional, hir_param_kind_receiver as hir_impl_param_kind_receiver, hir_param_kind_regular as hir_impl_param_kind_regular, hir_variant_shape_struct as hir_impl_variant_shape_struct}
use selfhost.frontend.hir.{hir_flag_async as hir_impl_flag_async, hir_flag_public as hir_impl_flag_public, hir_flag_shorthand as hir_impl_flag_shorthand}
use selfhost.frontend.hir.{hir_arm_slot_body as hir_impl_arm_slot_body, hir_arm_slot_guard as hir_impl_arm_slot_guard, hir_call_arg_slot_kind as hir_impl_call_arg_slot_kind, hir_call_arg_slot_value as hir_impl_call_arg_slot_value, hir_field_slot_default as hir_impl_field_slot_default, hir_field_slot_flags as hir_impl_field_slot_flags, hir_generic_slot_bound_count as hir_impl_generic_slot_bound_count, hir_generic_slot_name as hir_impl_generic_slot_name, hir_generic_slot_name_end as hir_impl_generic_slot_name_end, hir_generic_slot_name_start as hir_impl_generic_slot_name_start, hir_litfield_slot_value as hir_impl_litfield_slot_value, hir_param_slot_default as hir_impl_param_slot_default, hir_param_slot_end as hir_impl_param_slot_end, hir_param_slot_kind as hir_impl_param_slot_kind, hir_param_slot_name as hir_impl_param_slot_name, hir_param_slot_start as hir_impl_param_slot_start, hir_param_slot_ty as hir_impl_param_slot_ty, hir_patfield_slot_pattern as hir_impl_patfield_slot_pattern, hir_variant_slot_name as hir_impl_variant_slot_name, hir_variant_slot_shape as hir_impl_variant_slot_shape, hir_where_slot_target as hir_impl_where_slot_target}
use selfhost.frontend.parser_type.{type_parser_error_count as pt_impl_error_count, type_parser_error_end as pt_impl_error_end, type_parser_error_message as pt_impl_error_message, type_parser_error_start as pt_impl_error_start, type_parser_free as pt_impl_free, type_parser_lex_failed as pt_impl_lex_failed, type_parser_new as pt_impl_new, type_parser_parse_bound_list as pt_impl_parse_bound_list, type_parser_parse_generic_params as pt_impl_parse_generic_params, type_parser_parse_param as pt_impl_parse_param, type_parser_parse_param_list as pt_impl_parse_param_list, type_parser_parse_path as pt_impl_parse_path, type_parser_parse_type as pt_impl_parse_type, type_parser_parse_where_clause as pt_impl_parse_where_clause, type_parser_pos as pt_impl_pos, type_parser_token_count as pt_impl_token_count}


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
// ---- HIR stage (H1a arena, H1w wiring) --------------------------------------
//
// Package-root entry points for the HIR arena module. H1b lowering and the HIR
// self check call these `hir_*` names; the arena module keeps the state and the
// post-order contract (children are pushed before their parents).

/// HIR arena tag for function/type/item group records.
pub fn hir_arena_item() -> Int {
    return hir_impl_arena_item()
}

/// HIR arena tag for type records (generics, bounds, aliases, impl headers).
pub fn hir_arena_type() -> Int {
    return hir_impl_arena_type()
}

/// HIR arena tag for block records (function bodies, loop bodies).
pub fn hir_arena_block() -> Int {
    return hir_impl_arena_block()
}

/// HIR arena tag for statement records.
pub fn hir_arena_stmt() -> Int {
    return hir_impl_arena_stmt()
}

/// HIR arena tag for pattern records.
pub fn hir_arena_pattern() -> Int {
    return hir_impl_arena_pattern()
}

/// HIR arena tag for expression records.
pub fn hir_arena_expr() -> Int {
    return hir_impl_arena_expr()
}

/// HIR arena tag for local binding records.
pub fn hir_arena_local() -> Int {
    return hir_impl_arena_local()
}

/// Absent id / unknown arena sentinel.
pub fn hir_arena_none() -> Int {
    return hir_impl_arena_none()
}

/// Number of payload slots in one record of the given arena.
pub fn hir_arena_width(arena: Int) -> Int {
    return hir_impl_arena_width(arena)
}

/// Stable arena name used by dumps and diagnostics.
pub fn hir_arena_name(arena: Int) -> String {
    return hir_impl_arena_name(arena)
}

// ---- HIR flag bits ---------------------------------------------------------

/// 条目或字段上的 `Visibility::Public` 标志位。
pub fn hir_flag_public() -> Int { return hir_impl_flag_public() }

/// `Function::is_async` 标志位。
pub fn hir_flag_async() -> Int { return hir_impl_flag_async() }

/// 结构体字面量字段与模式字段的简写（shorthand）标志位。
pub fn hir_flag_shorthand() -> Int { return hir_impl_flag_shorthand() }

/// Create a HIR module (7 arenas plus the shared payload and string pools).
pub fn hir_module_new() -> *mut U8 {
    return hir_impl_module_new()
}

/// True when the handle still refers to a live HIR module.
pub fn hir_module_ok(handle: *mut U8) -> Bool {
    return hir_impl_module_ok(handle)
}

/// Release a HIR module and every interned string; returns 0 on success.
pub fn hir_module_free(handle: *mut U8) -> Int {
    return hir_impl_module_free(handle)
}

/// AST package id this module was lowered from.
pub fn hir_module_package(handle: *mut U8) -> Int {
    return hir_impl_module_package(handle)
}

/// Record the AST package id; returns whether the handle was valid.
pub fn hir_module_set_package(handle: *mut U8, ast_package: Int) -> Bool {
    return hir_impl_module_set_package(handle, ast_package)
}

/// First item id of the module's use list.
pub fn hir_module_uses_first(handle: *mut U8) -> Int {
    return hir_impl_module_uses_first(handle)
}

/// Number of `use` entries in the module.
pub fn hir_module_uses_count(handle: *mut U8) -> Int {
    return hir_impl_module_uses_count(handle)
}

/// Set the first id and count of the module's use list.
pub fn hir_module_set_uses(handle: *mut U8, first: Int, count: Int) -> Bool {
    return hir_impl_module_set_uses(handle, first, count)
}

/// AST use id at index in the module's use list.
pub fn hir_module_use_at(handle: *mut U8, index: Int) -> Int {
    return hir_impl_module_use_at(handle, index)
}

/// Append an AST use id to the module's use list; returns its index.
pub fn hir_module_add_use(handle: *mut U8, ast_use: Int) -> Int {
    return hir_impl_module_add_use(handle, ast_use)
}

/// First item id of the module's top-level item list.
pub fn hir_module_items_first(handle: *mut U8) -> Int {
    return hir_impl_module_items_first(handle)
}

/// Number of top-level HIR items in the module.
pub fn hir_module_items_count(handle: *mut U8) -> Int {
    return hir_impl_module_items_count(handle)
}

/// Set the first id and count of the module's top-level item list.
pub fn hir_module_set_items(handle: *mut U8, first: Int, count: Int) -> Bool {
    return hir_impl_module_set_items(handle, first, count)
}

/// HIR item id at index in the module's top-level item list.
pub fn hir_module_item_at(handle: *mut U8, index: Int) -> Int {
    return hir_impl_module_item_at(handle, index)
}

/// Append a HIR item id to the module's top-level item list; returns its index.
pub fn hir_module_add_item(handle: *mut U8, item: Int) -> Int {
    return hir_impl_module_add_item(handle, item)
}

/// First payload slot of the module's diagnostic table.
pub fn hir_module_diag_first(handle: *mut U8) -> Int {
    return hir_impl_module_diag_first(handle)
}

/// Number of diagnostics recorded for the module.
pub fn hir_module_diag_count(handle: *mut U8) -> Int {
    return hir_impl_module_diag_count(handle)
}

/// Set the first slot and count of the module's diagnostic table.
pub fn hir_module_set_diags(handle: *mut U8, first: Int, count: Int) -> Bool {
    return hir_impl_module_set_diags(handle, first, count)
}

/// Append one diagnostic (kind, start, end); returns its index.
pub fn hir_module_add_diag(handle: *mut U8, kind: Int, start: Int, end: Int) -> Int {
    return hir_impl_module_add_diag(handle, kind, start, end)
}

/// Diagnostic kind at index.
pub fn hir_module_diag_kind(handle: *mut U8, index: Int) -> Int {
    return hir_impl_module_diag_kind(handle, index)
}

/// Diagnostic start offset at index.
pub fn hir_module_diag_start(handle: *mut U8, index: Int) -> Int {
    return hir_impl_module_diag_start(handle, index)
}

/// Diagnostic end offset at index.
pub fn hir_module_diag_end(handle: *mut U8, index: Int) -> Int {
    return hir_impl_module_diag_end(handle, index)
}

/// Append one HIR entry (post-order: call after its children exist); returns its id.
pub fn hir_entry_new(handle: *mut U8, arena: Int, kind: Int, start: Int, end: Int) -> Int {
    return hir_impl_entry_new(handle, arena, kind, start, end)
}

/// Number of entries currently in the given arena.
pub fn hir_entry_len(handle: *mut U8, arena: Int) -> Int {
    return hir_impl_entry_len(handle, arena)
}

/// True when id names a live entry in the given arena.
pub fn hir_entry_valid(handle: *mut U8, arena: Int, id: Int) -> Bool {
    return hir_impl_entry_valid(handle, arena, id)
}

/// Record kind of an entry.
pub fn hir_entry_kind(handle: *mut U8, arena: Int, id: Int) -> Int {
    return hir_impl_entry_kind(handle, arena, id)
}

/// Source start offset of an entry's span.
pub fn hir_entry_start(handle: *mut U8, arena: Int, id: Int) -> Int {
    return hir_impl_entry_start(handle, arena, id)
}

/// Source end offset of an entry's span.
pub fn hir_entry_end(handle: *mut U8, arena: Int, id: Int) -> Int {
    return hir_impl_entry_end(handle, arena, id)
}

/// Raw flag bits of an entry.
pub fn hir_entry_flags(handle: *mut U8, arena: Int, id: Int) -> Int {
    return hir_impl_entry_flags(handle, arena, id)
}

/// True when every bit of flag is set on the entry.
pub fn hir_entry_has_flag(handle: *mut U8, arena: Int, id: Int, flag: Int) -> Bool {
    return hir_impl_entry_has_flag(handle, arena, id, flag)
}

/// Replace the span of an entry; rejects negative or reversed offsets.
pub fn hir_entry_set_span(handle: *mut U8, arena: Int, id: Int, start: Int, end: Int) -> Bool {
    return hir_impl_entry_set_span(handle, arena, id, start, end)
}

/// Replace all flag bits of an entry.
pub fn hir_entry_set_flags(handle: *mut U8, arena: Int, id: Int, flags: Int) -> Bool {
    return hir_impl_entry_set_flags(handle, arena, id, flags)
}

/// OR one flag bit into an entry.
pub fn hir_entry_add_flag(handle: *mut U8, arena: Int, id: Int, flag: Int) -> Bool {
    return hir_impl_entry_add_flag(handle, arena, id, flag)
}

/// Raw payload slot value of an entry.
pub fn hir_entry_get(handle: *mut U8, arena: Int, id: Int, slot: Int) -> Int {
    return hir_impl_entry_get(handle, arena, id, slot)
}

/// Payload slot value with an absent-slot default of 0.
pub fn hir_entry_payload(handle: *mut U8, arena: Int, id: Int, slot: Int) -> Int {
    return hir_impl_entry_payload(handle, arena, id, slot)
}

/// Write one payload slot (child id, string id, inline handle, ...).
pub fn hir_entry_set(handle: *mut U8, arena: Int, id: Int, slot: Int, value: Int) -> Bool {
    return hir_impl_entry_set(handle, arena, id, slot, value)
}

/// Add a delta to a numeric payload slot.
pub fn hir_entry_add(handle: *mut U8, arena: Int, id: Int, slot: Int, delta: Int) -> Bool {
    return hir_impl_entry_add(handle, arena, id, slot, delta)
}

/// Number of slots in the shared payload pool.
pub fn hir_pool_len(handle: *mut U8) -> Int {
    return hir_impl_pool_len(handle)
}

/// Raw payload pool value at index.
pub fn hir_pool_get(handle: *mut U8, index: Int) -> Int {
    return hir_impl_pool_get(handle, index)
}

/// Write a payload pool slot; returns whether index was in range.
pub fn hir_pool_set(handle: *mut U8, index: Int, value: Int) -> Bool {
    return hir_impl_pool_set(handle, index, value)
}

/// Append a payload pool value; returns its index (list payload root).
pub fn hir_pool_append(handle: *mut U8, value: Int) -> Int {
    return hir_impl_pool_append(handle, value)
}

/// Intern text and return its string id; equal text returns the same id.
pub fn hir_string_intern(handle: *mut U8, text: StringView) -> Int {
    return hir_impl_intern(handle, text)
}

/// 驻留一段文本并返回其 id（`none` 句柄返回 `0 - 1`）；id `0` 保留给空串。
pub fn hir_intern(handle: *mut U8, text: StringView) -> Int { return hir_impl_intern(handle, text) }

/// Byte length of an interned string; 0 for unknown ids.
pub fn hir_string_len(handle: *mut U8, id: Int) -> Int {
    return hir_impl_string_len(handle, id)
}

/// Borrowed view of an interned string; empty view for unknown ids.
pub fn hir_string_view(handle: *mut U8, id: Int) -> StringView {
    return hir_impl_string_view(handle, id)
}

/// Owned copy of an interned string; caller frees it.
pub fn hir_string_copy(handle: *mut U8, id: Int) -> String {
    return hir_impl_string_copy(handle, id)
}

// ---- HIR inline discriminators and record slot codes ----------------------

/// `Param::Regular`：普通参数判别码。
pub fn hir_param_kind_regular() -> Int { return hir_impl_param_kind_regular() }

/// `Param::Receiver`：接收者参数判别码。
pub fn hir_param_kind_receiver() -> Int { return hir_impl_param_kind_receiver() }

/// `VariantFields::Struct`：结构体式枚举变体判别码。
pub fn hir_variant_shape_struct() -> Int { return hir_impl_variant_shape_struct() }

/// `CallArg::Positional`：位置实参判别码。
pub fn hir_call_arg_positional() -> Int { return hir_impl_call_arg_positional() }

/// `CallArg::Named`：具名实参判别码。
pub fn hir_call_arg_named() -> Int { return hir_impl_call_arg_named() }

// 泛型参数记录（`GenericParam`）的槽位。
/// 名字（字符串 id）的槽位。
pub fn hir_generic_slot_name() -> Int { return hir_impl_generic_slot_name() }

/// 名字跨度起点的槽位。
pub fn hir_generic_slot_name_start() -> Int { return hir_impl_generic_slot_name_start() }

/// 名字跨度终点的槽位。
pub fn hir_generic_slot_name_end() -> Int { return hir_impl_generic_slot_name_end() }

/// 约束 id 运行长度的槽位。
pub fn hir_generic_slot_bound_count() -> Int { return hir_impl_generic_slot_bound_count() }

// where 谓词记录（`WherePredicate`）的槽位。
/// 被约束类型 id 的槽位。
pub fn hir_where_slot_target() -> Int { return hir_impl_where_slot_target() }

// 参数记录（`Param`）的槽位。
/// 判别码（1 普通 / 2 接收者）的槽位。
pub fn hir_param_slot_kind() -> Int { return hir_impl_param_slot_kind() }

/// 跨度起点的槽位。
pub fn hir_param_slot_start() -> Int { return hir_impl_param_slot_start() }

/// 跨度终点的槽位。
pub fn hir_param_slot_end() -> Int { return hir_impl_param_slot_end() }

/// 名字（字符串 id）的槽位。
pub fn hir_param_slot_name() -> Int { return hir_impl_param_slot_name() }

/// 类型 id 的槽位。
pub fn hir_param_slot_ty() -> Int { return hir_impl_param_slot_ty() }

/// 默认值表达式 id（缺省 `-1`）的槽位。
pub fn hir_param_slot_default() -> Int { return hir_impl_param_slot_default() }

// 字段记录（`Field`）的槽位。
/// 标志字（public 位）的槽位。
pub fn hir_field_slot_flags() -> Int { return hir_impl_field_slot_flags() }

/// 默认值表达式 id（缺省 `-1`）的槽位。
pub fn hir_field_slot_default() -> Int { return hir_impl_field_slot_default() }

// 枚举变体记录（`EnumVariant`）的槽位。
/// 名字（字符串 id）的槽位。
pub fn hir_variant_slot_name() -> Int { return hir_impl_variant_slot_name() }

/// 字段形态判别码（1 unit / 2 tuple / 3 struct）的槽位。
pub fn hir_variant_slot_shape() -> Int { return hir_impl_variant_slot_shape() }

// match 分支记录（`MatchArm`）的槽位。
/// 守卫表达式 id（缺省 `-1`）的槽位。
pub fn hir_arm_slot_guard() -> Int { return hir_impl_arm_slot_guard() }

/// 分支体表达式 id 的槽位。
pub fn hir_arm_slot_body() -> Int { return hir_impl_arm_slot_body() }

// 调用实参记录（`CallArg`）的槽位。
/// 判别码（1 位置 / 2 具名）的槽位。
pub fn hir_call_arg_slot_kind() -> Int { return hir_impl_call_arg_slot_kind() }

/// 值表达式 id 的槽位。
pub fn hir_call_arg_slot_value() -> Int { return hir_impl_call_arg_slot_value() }

// 结构体字面量字段记录（`StructLiteralField`）的槽位。
/// 值表达式 id 的槽位。
pub fn hir_litfield_slot_value() -> Int { return hir_impl_litfield_slot_value() }

// 模式字段记录（`PatternField`）的槽位。
/// 子模式 id 的槽位。
pub fn hir_patfield_slot_pattern() -> Int { return hir_impl_patfield_slot_pattern() }

/// Reserve a zero-initialised inline record of width slots; returns its base handle.
pub fn hir_inline_new(handle: *mut U8, width: Int) -> Int {
    return hir_impl_inline_new(handle, width)
}

/// Slot value of an inline record.
pub fn hir_inline_get(handle: *mut U8, base: Int, index: Int) -> Int {
    return hir_impl_inline_get(handle, base, index)
}

/// Write one slot of an inline record.
pub fn hir_inline_set(handle: *mut U8, base: Int, index: Int, value: Int) -> Bool {
    return hir_impl_inline_set(handle, base, index, value)
}

/// Build a generic-parameter record (name string id plus name span).
pub fn hir_generic_new(handle: *mut U8, name: Int, name_start: Int, name_end: Int) -> Int {
    return hir_impl_generic_new(handle, name, name_start, name_end)
}

/// Build a where-clause record (target type plus a bound list in the pool).
pub fn hir_where_new(handle: *mut U8, target: Int, bound_first: Int, bound_count: Int) -> Int {
    return hir_impl_where_new(handle, target, bound_first, bound_count)
}

/// Build a parameter record (kind, span, name string id, type id).
pub fn hir_param_new(handle: *mut U8, kind: Int, start: Int, end: Int, name: Int, ty: Int) -> Int {
    return hir_impl_param_new(handle, kind, start, end, name, ty)
}

/// Build a struct field record (flags, name, name span, type id).
pub fn hir_field_new(handle: *mut U8, flags: Int, name: Int, name_start: Int, name_end: Int, ty: Int) -> Int {
    return hir_impl_field_new(handle, flags, name, name_start, name_end, ty)
}

/// Build an enum variant record (name, name span, shape discriminator).
pub fn hir_variant_new(handle: *mut U8, name: Int, name_start: Int, name_end: Int, shape: Int) -> Int {
    return hir_impl_variant_new(handle, name, name_start, name_end, shape)
}

/// Build a match arm record (pattern id, body id).
pub fn hir_arm_new(handle: *mut U8, pattern: Int, body: Int) -> Int {
    return hir_impl_arm_new(handle, pattern, body)
}

/// Build a call argument record (kind, optional name, value id).
pub fn hir_call_arg_new(handle: *mut U8, kind: Int, name: Int, name_start: Int, name_end: Int, value: Int) -> Int {
    return hir_impl_call_arg_new(handle, kind, name, name_start, name_end, value)
}

/// Build a struct-literal field record (name, name span, value, flags).
pub fn hir_litfield_new(handle: *mut U8, name: Int, name_start: Int, name_end: Int, value: Int, flags: Int) -> Int {
    return hir_impl_litfield_new(handle, name, name_start, name_end, value, flags)
}

/// Build a pattern field record (name, name span, pattern id, flags).
pub fn hir_patfield_new(handle: *mut U8, name: Int, name_start: Int, name_end: Int, pattern: Int, flags: Int) -> Int {
    return hir_impl_patfield_new(handle, name, name_start, name_end, pattern, flags)
}

/// Diagnostic kind for an ambiguous `or` pattern at top level.
pub fn hir_diag_or_pattern_top_level() -> Int {
    return hir_impl_diag_or_pattern_top_level()
}

/// Diagnostic kind for an ambiguous `..` range pattern at top level.
pub fn hir_diag_range_pattern_top_level() -> Int {
    return hir_impl_diag_range_pattern_top_level()
}

/// Diagnostic kind for a binding-name mismatch between or-pattern alternatives.
pub fn hir_diag_or_pattern_binding_mismatch() -> Int {
    return hir_impl_diag_or_pattern_binding_mismatch()
}

/// Width of one diagnostic record in the payload pool.
pub fn hir_diag_width() -> Int {
    return hir_impl_diag_width()
}

/// Normalize a command line path: drop leading `./` and spell separators as `/`.
pub fn normalize_relative(text: String) -> String {
    return dump_normalize_relative(text)
}
// ---- P3 type / path / parameter parser (slice `parser_type.ql`) -----------

/// Allocate a type parser over a private copy of `source`; `arena` stays caller-owned.
pub fn type_parser_new(source: String, arena: *mut U8) -> *mut U8 {
    return pt_impl_new(source, arena)
}

/// Release the type parser; the arena survives.
pub fn type_parser_free(handle: *mut U8) -> Int {
    return pt_impl_free(handle)
}

/// Cursor position (token index) of the type parser.
pub fn type_parser_pos(handle: *mut U8) -> Int {
    return pt_impl_pos(handle)
}

/// Token count of the private token stream (includes the end token).
pub fn type_parser_token_count(handle: *mut U8) -> Int {
    return pt_impl_token_count(handle)
}

/// True when the private lexer reported an error while building the stream.
pub fn type_parser_lex_failed(handle: *mut U8) -> Bool {
    return pt_impl_lex_failed(handle)
}

/// Parse one type expression, returning its arena node id (-1 on error).
pub fn type_parser_parse_type(handle: *mut U8) -> Int {
    return pt_impl_parse_type(handle)
}

/// Parse one `a.b.c` path, returning its arena node id (-1 on error).
pub fn type_parser_parse_path(handle: *mut U8) -> Int {
    return pt_impl_parse_path(handle)
}

/// Parse one `( ... )` parameter list, appending `param.N` children.
pub fn type_parser_parse_param_list(handle: *mut U8, parent: Int) -> Int {
    return pt_impl_parse_param_list(handle, parent)
}

/// Parse one parameter (`self` form or `name: Ty`), returning its node id.
pub fn type_parser_parse_param(handle: *mut U8) -> Int {
    return pt_impl_parse_param(handle)
}

/// Parse a `A + B` bound list, appending `bound.N` children.
pub fn type_parser_parse_bound_list(handle: *mut U8, parent: Int) -> Bool {
    return pt_impl_parse_bound_list(handle, parent)
}

/// Parse `[T: Bound, ...]` generic parameters, appending `generic.N` children.
pub fn type_parser_parse_generic_params(handle: *mut U8, parent: Int) -> Bool {
    return pt_impl_parse_generic_params(handle, parent)
}

/// Parse `where T: Bound, ...`, appending `where.N` children.
pub fn type_parser_parse_where_clause(handle: *mut U8, parent: Int) -> Bool {
    return pt_impl_parse_where_clause(handle, parent)
}

/// Stored diagnostic count.
pub fn type_parser_error_count(handle: *mut U8) -> Int {
    return pt_impl_error_count(handle)
}

/// Diagnostic start offset by index.
pub fn type_parser_error_start(handle: *mut U8, index: Int) -> Int {
    return pt_impl_error_start(handle, index)
}

/// Diagnostic end offset by index.
pub fn type_parser_error_end(handle: *mut U8, index: Int) -> Int {
    return pt_impl_error_end(handle, index)
}

/// Diagnostic message by index (caller frees it).
pub fn type_parser_error_message(handle: *mut U8, index: Int) -> String {
    return pt_impl_error_message(handle, index)
}

// ---- HIR stage（H1b：lowering 与 dump） ------------------------------------

/// 把已解析的模块 lowering 成新的 HIR 模块；解析失败或 lowering 中止时返回 `none`。
/// 调用方用 `hir_module_free` 释放结果。
pub fn lower_module(parser: *mut U8) -> *mut U8 {
    return lower_lower_module(parser)
}

/// 把已 lowering 的 HIR 模块渲染成 QLFE `NODE`/`DIAG`/`LOCAL` 记录。
/// `ast_arena` 是 HIR 引用的解析器 arena（package/use/path 子树仍是 AST id）。调用方拥有返回文本。
pub fn hir_records(hir: *mut U8, ast_arena: *mut U8, source: String) -> String {
    return hir_dump_records(hir, ast_arena, source)
}

/// 渲染 `source` 的 `hir` 阶段记录块；词法/语法被拒（诊断归 `ast` 阶段）或 lowering
/// 失败时返回空串。调用方拥有返回文本。
pub fn hir_stage_records(source: String, interface_mode: Bool) -> String {
    return hir_dump_stage_records(source, interface_mode)
}
