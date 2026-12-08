// Self-hosted AST stage renderer (B1 `ast` stage).
//
// This module turns the frozen A0 arena (`src/ast.ql`) into QLFE `NODE`
// records, byte-compatible with the reference `ast` stage of
// `crates/ql-frontend-oracle/src/dump.rs` (`Dump::ast_stage` and the `walk_ast*`
// family). It owns three things and nothing else:
//
//   * the record spelling `NODE path="..." kind="..." span="l:c-l:c"
//     bytes="start-end"<extras>` followed by one newline, with the extras in the
//     same order the reference walker appends them;
//   * the diagnostic spelling for a source that does not parse:
//     `DIAG idx=N code="E-LEX-N+1"|"E-PARSE-N+1" span="l:c-l:c" msg="..."`;
//   * a local line/column index (`LineMap`), because an imported struct cannot
//     be a method receiver in this toolchain; it mirrors `std.span.LineIndex`.
//
// The walker is data driven: every field comes from the arena, never from
// re-scanning the source. A later parser slice therefore upgrades the output
// without touching this file.
//
// Known gaps (P2a owns the arena writer side; see report.md):
//   * `Function.name_span`, `abi`, and the signature children (generic / param /
//     ret / where) stay empty while P1 does not write the aux span or those
//     children; the reference fills all of them.
//   * `UseItem` needs two spans (name and alias) but the arena has one span plus
//     one aux span: the node span is the name span, the aux span is the alias
//     span.
//   * node kinds P2a has not started yet fall back to a generic `NODE` + full
//     child walk: the traversal is complete, the extras are the reference
//     walker's job once the writer exists.

package selfhost.frontend.ast_dump

use selfhost.frontend.ast.arena_node_aux_span_end as arena_node_aux_span_end
use selfhost.frontend.ast.arena_node_aux_span_start as arena_node_aux_span_start
use selfhost.frontend.ast.arena_node_child_at as arena_node_child_at
use selfhost.frontend.ast.arena_node_child_count as arena_node_child_count
use selfhost.frontend.ast.arena_node_child_label as arena_node_child_label
use selfhost.frontend.ast.arena_node_flags as arena_node_flags
use selfhost.frontend.ast.arena_node_has_flag as arena_node_has_flag
use selfhost.frontend.ast.arena_node_kind_name as arena_node_kind_name
use selfhost.frontend.ast.arena_node_name as arena_node_name
use selfhost.frontend.ast.arena_node_span_end as arena_node_span_end
use selfhost.frontend.ast.arena_node_span_start as arena_node_span_start
use selfhost.frontend.ast.arena_node_text as arena_node_text
use selfhost.frontend.ast.arena_vis_name as arena_vis_name
use selfhost.frontend.ast.arena_binary_op_name as arena_binary_op_name
use selfhost.frontend.ast.arena_node_detail as arena_node_detail
use selfhost.frontend.ast.arena_receiver_name as arena_receiver_name
use selfhost.frontend.ast.arena_unary_op_name as arena_unary_op_name
use selfhost.frontend.ast.flag_bool_value as flag_bool_value
use selfhost.frontend.ast.flag_borrow as flag_borrow
use selfhost.frontend.ast.flag_data as flag_data
use selfhost.frontend.ast.flag_extern as flag_extern
use selfhost.frontend.ast.flag_for_await as flag_for_await
use selfhost.frontend.ast.flag_format_string as flag_format_string
use selfhost.frontend.ast.flag_is_align as flag_is_align
use selfhost.frontend.ast.flag_move_closure as flag_move_closure
use selfhost.frontend.ast.flag_mutable as flag_mutable
use selfhost.frontend.ast.flag_opaque as flag_opaque
use selfhost.frontend.ast.flag_pointer_const as flag_pointer_const
use selfhost.frontend.ast.flag_rest as flag_rest
use selfhost.frontend.ast.flag_terminated as flag_terminated
use selfhost.frontend.ast.flag_async as flag_async
use selfhost.frontend.ast.flag_unsafe as flag_unsafe
use selfhost.frontend.ast.flag_public as flag_public
use selfhost.frontend.dump.attr_bool as attr_bool
use selfhost.frontend.dump.attr_num as attr_num
use selfhost.frontend.dump.attr_str as attr_str
use selfhost.frontend.dump.diag_record as diag_record
use selfhost.frontend.dump.esc as esc
use selfhost.frontend.parser.parser_arena as parser_arena
use selfhost.frontend.parser.parser_error_count as parser_error_count
use selfhost.frontend.parser.parser_error_end as parser_error_end
use selfhost.frontend.parser.parser_error_message as parser_error_message
use selfhost.frontend.parser.parser_error_start as parser_error_start
use selfhost.frontend.parser.parser_free as parser_free
use selfhost.frontend.parser.parser_item_at as parser_item_at
use selfhost.frontend.parser.parser_item_count as parser_item_count
use selfhost.frontend.parser.parser_lex_error_count as parser_lex_error_count
use selfhost.frontend.parser.parser_lex_error_end as parser_lex_error_end
use selfhost.frontend.parser.parser_lex_error_message as parser_lex_error_message
use selfhost.frontend.parser.parser_lex_error_start as parser_lex_error_start
use selfhost.frontend.parser.parser_lex_failed as parser_lex_failed
use selfhost.frontend.parser.parser_new as parser_new
use selfhost.frontend.parser.parser_ok as parser_ok
use selfhost.frontend.parser.parser_package as parser_package
use selfhost.frontend.parser.parser_run as parser_run
use selfhost.frontend.parser.parser_use_at as parser_use_at
use selfhost.frontend.parser.parser_use_count as parser_use_count
use std.array.Vec as Vec
use std.io.free_string as free_string
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{byte_at, len}

// ---- byte constants -------------------------------------------------------

const BYTE_NEWLINE: Int = 10

const BYTE_QUOTE: Int = 34

const BYTE_COLON: Int = 58

const BYTE_EQUALS: Int = 61

const BYTE_MINUS: Int = 45

const BYTE_SPACE: Int = 32

// ---- line/column index ----------------------------------------------------

/// Line starts of one source, the local stand-in for `std.span.LineIndex`.
///
/// The struct has no `Drop`: a handle owns the `Vec`, and `lines_close` is the
/// only release path, exactly like the parser state.
pub struct LineMap {
    map_starts: Vec[Int],
}

impl LineMap {
    /// Zero-based line containing `offset` (clamped to the last line).
    pub fn line_of(&self, offset: Int) -> Int {
        var low: Int = 0
        var high: Int = self.map_starts.len() - 1
        var found: Int = 0
        while low <= high {
            let middle: Int = (low + high) / 2
            let start_pointer: *mut Int = self.map_starts.get(middle)
            let start: Int = unsafe { *start_pointer }
            if start <= offset {
                found = middle
                low = middle + 1
            } else {
                high = middle - 1
            }
        }
        return found
    }

    /// Byte offset of the first byte of `line`.
    pub fn line_start_of(&self, line: Int) -> Int {
        if line < 0 {
            return 0
        }
        if line >= self.map_starts.len() {
            return 0
        }
        let start_pointer: *mut Int = self.map_starts.get(line)
        return unsafe { *start_pointer }
    }

    /// `line:column-line:column`, one-based, the QLFE span spelling.
    pub fn span_text(&self, start: Int, end: Int) -> String {
        let start_line: Int = self.line_of(start)
        let end_line: Int = self.line_of(end)
        let start_base: Int = self.line_start_of(start_line)
        let end_base: Int = self.line_start_of(end_line)
        var builder: Line = line_new()
        builder.number(start_line + 1)
        builder.byte(BYTE_COLON)
        builder.number(start - start_base + 1)
        builder.byte(BYTE_MINUS)
        builder.number(end_line + 1)
        builder.byte(BYTE_COLON)
        builder.number(end - end_base + 1)
        return builder.finish()
    }
}

fn lines_typed(handle: *mut U8) -> *mut LineMap {
    return unsafe { handle as *mut LineMap }
}

/// Build a line index over `source`; free it with `lines_close`.
pub fn lines_open(source: String) -> *mut U8 {
    let raw: *mut U8 = alloc_bytes(sizeof(LineMap))
    var starts: Vec[Int] = Vec.new(0)
    starts.push(0)
    let width: Int = source.len()
    var index: Int = 0
    while index < width {
        let byte: Int = byte_at_or(source, index)
        if byte == BYTE_NEWLINE {
            starts.push(index + 1)
        }
        index = index + 1
    }
    let typed: *mut LineMap = lines_typed(raw)
    unsafe { *typed = LineMap { map_starts: starts } }
    return raw
}

/// Release a line index built by `lines_open`.
pub fn lines_close(handle: *mut U8) -> Int {
    let typed: *mut LineMap = lines_typed(handle)
    let map: LineMap = unsafe { *typed }
    let starts: Vec[Int] = map.map_starts
    starts.free()
    return release_bytes(handle)
}

/// The byte at `index`, or 0 past the end.
pub fn byte_at_or(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(value) => value,
        Option.None => 0,
    }
}

/// The `line:column-line:column` spelling of a byte range.
pub fn span_text(handle: *mut U8, start: Int, end: Int) -> String {
    let map: LineMap = unsafe { *lines_typed(handle) }
    return map.span_text(start, end)
}

// ---- record primitives ----------------------------------------------------

fn index_label(prefix: String, index: Int) -> String {
    var builder: Line = line_new()
    builder.text(prefix)
    builder.number(index)
    return builder.finish()
}

/// A fresh empty extras string, for the leaf records.
fn empty_extras() -> String {
    var builder: Line = line_new()
    return builder.finish()
}

/// Concatenate two owned strings, releasing both.
fn join_text(left: String, right: String) -> String {
    var builder: Line = line_new()
    builder.text(left)
    builder.text(right)
    free_string(left)
    free_string(right)
    return builder.finish()
}

/// Concatenate two record chunks, releasing both; empty chunks drop out.
fn join_records(left: String, right: String) -> String {
    if left.len() == 0 {
        free_string(left)
        return right
    }
    if right.len() == 0 {
        free_string(right)
        return left
    }
    return join_text(left, right)
}

/// `key="<esc(value)>"`, releasing the owned `value`.
fn take(key: String, value: String) -> String {
    let attribute: String = attr_str(key, value)
    free_string(value)
    return attribute
}

/// Optional string attribute: absent renders as `key=""` (empty value).
fn take_opt(key: String, value: String) -> String {
    return take(key, value)
}

/// `key="l:c-l:c"` for a byte range.
fn take_span(handle: *mut U8, key: String, start: Int, end: Int) -> String {
    let value: String = span_text(handle, start, end)
    return take(key, value)
}

/// Optional span attribute: an absent span (0 .. 0) renders as `key=""`.
fn take_opt_span(handle: *mut U8, key: String, start: Int, end: Int) -> String {
    if start == 0 && end == 0 {
        return attr_str(key, "")
    }
    return take_span(handle, key, start, end)
}

/// The `NODE ... bytes="start-end"` head, extras left to the caller.
///
/// `kind` is a borrowed arena literal and is never released. `path` stays valid
/// for the caller so the same value can walk the children; `walk_children`
/// releases it.
fn node_head(handle: *mut U8, kind: String, path: String, start: Int, end: Int) -> String {
    let escaped_kind: String = esc(kind)
    let escaped_path: String = esc(path)
    let span: String = span_text(handle, start, end)
    var builder: Line = line_new()
    builder.text("NODE path=")
    builder.byte(BYTE_QUOTE)
    builder.text(escaped_path)
    builder.byte(BYTE_QUOTE)
    builder.text(" kind=")
    builder.byte(BYTE_QUOTE)
    builder.text(escaped_kind)
    builder.byte(BYTE_QUOTE)
    builder.text(" span=")
    builder.byte(BYTE_QUOTE)
    builder.text(span)
    builder.byte(BYTE_QUOTE)
    builder.text(" bytes=")
    builder.byte(BYTE_QUOTE)
    builder.number(start)
    builder.byte(BYTE_MINUS)
    builder.number(end)
    builder.byte(BYTE_QUOTE)
    free_string(escaped_kind)
    free_string(escaped_path)
    free_string(span)
    return builder.finish()
}

/// Close a record that has no extras: the head plus one newline.
fn close_leaf(head: String) -> String {
    var builder: Line = line_new()
    builder.text(head)
    builder.byte(BYTE_NEWLINE)
    free_string(head)
    return builder.finish()
}

/// Close a record that has extras: head + extras + one newline.
fn close_node(head: String, extras: String) -> String {
    var builder: Line = line_new()
    builder.text(head)
    builder.text(extras)
    builder.byte(BYTE_NEWLINE)
    free_string(head)
    free_string(extras)
    return builder.finish()
}

// ---- arena queries --------------------------------------------------------

/// Whether `text` begins with `prefix`, compared bytewise.
///
/// Hand-rolled because importing `String.starts_with` only makes the
/// `StringView` overload resolvable in this module and poisons the rest of the
/// `String` method table.
fn starts_with_prefix(text: String, prefix: String) -> Bool {
    let prefix_len: Int = prefix.len()
    if prefix_len > text.len() {
        return false
    }
    var index: Int = 0
    while index < prefix_len {
        if byte_at_or(text, index) != byte_at_or(prefix, index) {
            return false
        }
        index = index + 1
    }
    return true
}

/// Number of children whose label starts with `prefix`.
fn count_children_in(arena: *mut U8, id: Int, prefix: String) -> Int {
    let total: Int = arena_node_child_count(arena, id)
    var count: Int = 0
    var index: Int = 0
    while index < total {
        let label: String = arena_node_child_label(arena, id, index)
        if starts_with_prefix(label, prefix) {
            count = count + 1
        }
        free_string(label)
        index = index + 1
    }
    return count
}

/// The id of the first child labelled exactly `label`, or `-1`.
fn first_child(arena: *mut U8, id: Int, label: String) -> Int {
    let total: Int = arena_node_child_count(arena, id)
    var index: Int = 0
    while index < total {
        let child_label: String = arena_node_child_label(arena, id, index)
        let matches: Bool = child_label == label
        free_string(child_label)
        if matches {
            return arena_node_child_at(arena, id, index)
        }
        index = index + 1
    }
    return 0 - 1
}

/// Start of the child labelled `label`, else the node's own span start.
fn start_at_child(arena: *mut U8, id: Int, label: String) -> Int {
    let child: Int = first_child(arena, id, label)
    if child >= 0 {
        return arena_node_span_start(arena, child)
    }
    return arena_node_span_start(arena, id)
}

/// End of the child labelled `label`, else the node's own span end.
fn end_at_child(arena: *mut U8, id: Int, label: String) -> Int {
    let child: Int = first_child(arena, id, label)
    if child >= 0 {
        return arena_node_span_end(arena, child)
    }
    return arena_node_span_end(arena, id)
}

// ---- AST walk -------------------------------------------------------------

/// Walk every child in insertion order, rendering one record per child and
/// releasing `parent` (the caller's path) at the end.
///
/// Insertion order is the reference walker order because the parser pushes the
/// children in the reference order (`generic`, `param`, ..., `body`).
fn walk_children(arena: *mut U8, lines: *mut U8, id: Int, parent: String) -> String {
    var builder: Line = line_new()
    let total: Int = arena_node_child_count(arena, id)
    var index: Int = 0
    while index < total {
        let label: String = arena_node_child_label(arena, id, index)
        let child: Int = arena_node_child_at(arena, id, index)
        let child_path: String = sub_path(parent, label)
        let records: String = walk_node(arena, lines, child, child_path)
        builder.text(records)
        free_string(records)
        free_string(label)
        index = index + 1
    }
    free_string(parent)
    return builder.finish()
}

/// `parent.label`, a fresh owned path; `parent` stays valid.
fn sub_path(parent: String, label: String) -> String {
    var builder: Line = line_new()
    builder.text(parent)
    builder.text(".")
    builder.text(label)
    return builder.finish()
}

/// Render one arena node and its subtree.
///
/// `kind` is an arena literal and is never released; `path` is owned and is
/// released by the child walk.
fn walk_node(arena: *mut U8, lines: *mut U8, id: Int, path: String) -> String {
    let kind: String = arena_node_kind_name(arena, id)
    if kind == "Package" {
        return walk_package(arena, lines, id, path, kind)
    }
    if kind == "Use" {
        return walk_use(arena, lines, id, path, kind)
    }
    if kind == "UseItem" {
        return walk_use_item(arena, lines, id, path, kind)
    }
    if kind == "Path" {
        return walk_path(arena, lines, id, path, kind)
    }
    if kind == "PathSegment" {
        return walk_path_segment(arena, lines, id, path, kind)
    }
    if kind == "Function" {
        return walk_function(arena, lines, id, path, kind)
    }
    if kind == "ParamRegular" {
        return walk_param_regular(arena, lines, id, path, kind)
    }
    if kind == "ParamReceiver" {
        return walk_param_receiver(arena, lines, id, path, kind)
    }
    if kind == "GenericParam" {
        return walk_generic_param(arena, lines, id, path, kind)
    }
    if kind == "WherePredicate" {
        return walk_where_predicate(arena, lines, id, path, kind)
    }
    if kind == "Const" || kind == "Static" {
        return walk_global(arena, lines, id, path, kind)
    }
    if kind == "Struct" {
        return walk_struct(arena, lines, id, path, kind)
    }
    if kind == "Field" {
        return walk_field(arena, lines, id, path, kind)
    }
    if kind == "Enum" {
        return walk_enum(arena, lines, id, path, kind)
    }
    if kind == "EnumVariant" {
        return walk_enum_variant(arena, lines, id, path, kind)
    }
    if kind == "Trait" {
        return walk_trait(arena, lines, id, path, kind)
    }
    if kind == "Impl" || kind == "Extend" {
        return walk_impl(arena, lines, id, path, kind)
    }
    if kind == "TypeAlias" {
        return walk_type_alias(arena, lines, id, path, kind)
    }
    if kind == "ExternBlock" {
        return walk_extern_block(arena, lines, id, path, kind)
    }
    if kind == "TypePointer" || kind == "TypeArray" || kind == "TypeNamed" || kind == "TypeTuple" || kind == "TypeCallable" {
        return walk_type(arena, lines, id, path, kind)
    }
    if kind == "Block" {
        return walk_block(arena, lines, id, path, kind)
    }
    if kind == "StmtLet" {
        return walk_stmt_let(arena, lines, id, path, kind)
    }
    if kind == "StmtFor" {
        return walk_stmt_for(arena, lines, id, path, kind)
    }
    if kind == "StmtExpr" {
        return walk_stmt_expr(arena, lines, id, path, kind)
    }
    if kind == "StmtReturn" || kind == "StmtDefer" || kind == "StmtBreak" || kind == "StmtContinue" || kind == "StmtWhile" || kind == "StmtLoop" {
        return walk_leaf_kind(arena, lines, id, path, kind)
    }
    if kind == "MatchArm" {
        return walk_leaf_kind(arena, lines, id, path, kind)
    }
    if kind == "CallArgPositional" {
        return walk_leaf_kind(arena, lines, id, path, kind)
    }
    if kind == "CallArgNamed" {
        return walk_call_arg_named(arena, lines, id, path, kind)
    }
    if kind == "StructLiteralField" {
        return walk_struct_literal_field(arena, lines, id, path, kind)
    }
    if kind == "ClosureParam" {
        return walk_closure_param(arena, lines, id, path, kind)
    }
    if kind == "ExprNone" {
        return walk_leaf_kind(arena, lines, id, path, kind)
    }
    if kind == "ExprBlock" || kind == "ExprUnsafe" || kind == "ExprGo" || kind == "ExprScope" || kind == "ExprIf" || kind == "ExprQuestion" || kind == "ExprCast" {
        return walk_leaf_kind(arena, lines, id, path, kind)
    }
    if kind == "ExprName" {
        return walk_expr_name(arena, lines, id, path, kind)
    }
    if kind == "ExprInteger" {
        return walk_expr_integer(arena, lines, id, path, kind)
    }
    if kind == "ExprString" {
        return walk_expr_string(arena, lines, id, path, kind)
    }
    if kind == "ExprBool" {
        return walk_expr_bool(arena, lines, id, path, kind)
    }
    if kind == "ExprTuple" || kind == "ExprArray" {
        return walk_expr_items(arena, lines, id, path, kind, "items")
    }
    if kind == "ExprRepeatArray" {
        return walk_expr_repeat_array(arena, lines, id, path, kind)
    }
    if kind == "ExprMatch" {
        return walk_expr_count(arena, lines, id, path, kind, "arms", "arm.")
    }
    if kind == "ExprClosure" {
        return walk_expr_closure(arena, lines, id, path, kind)
    }
    if kind == "ExprCall" {
        return walk_expr_count(arena, lines, id, path, kind, "args", "arg.")
    }
    if kind == "ExprMember" {
        return walk_expr_member(arena, lines, id, path, kind)
    }
    if kind == "ExprBracket" {
        return walk_expr_items(arena, lines, id, path, kind, "items")
    }
    if kind == "ExprStructLiteral" {
        return walk_expr_count(arena, lines, id, path, kind, "fields", "field.")
    }
    if kind == "ExprBinary" {
        return walk_expr_binary(arena, lines, id, path, kind)
    }
    if kind == "ExprUnary" {
        return walk_expr_unary(arena, lines, id, path, kind)
    }
    if kind == "ExprSizeOf" {
        return walk_expr_size_of(arena, lines, id, path, kind)
    }
    if kind == "PatternName" {
        return walk_pattern_name(arena, lines, id, path, kind)
    }
    if kind == "PatternOr" || kind == "PatternTuple" || kind == "PatternArray" {
        return walk_expr_items(arena, lines, id, path, kind, "items")
    }
    if kind == "PatternPath" || kind == "PatternNone" || kind == "PatternWildcard" {
        return walk_leaf_kind(arena, lines, id, path, kind)
    }
    if kind == "PatternTupleStruct" {
        return walk_pattern_tuple_struct(arena, lines, id, path, kind)
    }
    if kind == "PatternStruct" {
        return walk_pattern_struct(arena, lines, id, path, kind)
    }
    if kind == "PatternInteger" {
        return walk_pattern_text(arena, lines, id, path, kind)
    }
    if kind == "PatternRange" {
        return walk_pattern_range(arena, lines, id, path, kind)
    }
    if kind == "PatternString" {
        return walk_pattern_text(arena, lines, id, path, kind)
    }
    if kind == "PatternBool" {
        return walk_pattern_bool(arena, lines, id, path, kind)
    }
    if kind == "PatternField" {
        return walk_pattern_field(arena, lines, id, path, kind)
    }
    return walk_generic(arena, lines, id, path, kind)
}

fn walk_package(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    // The reference node span is the declared path's span, not the whole
    // declaration: `package a.b` reports `a.b`.
    let start: Int = start_at_child(arena, id, "path")
    let end: Int = end_at_child(arena, id, "path")
    let head: String = node_head(lines, kind, path, start, end)
    let record: String = close_leaf(head)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_use(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take_opt("alias", arena_node_name(arena, id))
    extras = join_text(extras, take_opt_span(lines, "alias_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    extras = join_text(extras, attr_num("group", count_children_in(arena, id, "group.")))
    let prefix: Int = first_child(arena, id, "prefix")
    var prefix_segments: Int = 0
    if prefix >= 0 {
        prefix_segments = count_children_in(arena, prefix, "segment.")
    }
    extras = join_text(extras, attr_num("prefix_segments", prefix_segments))
    let start: Int = start_at_child(arena, id, "prefix")
    let end: Int = end_at_child(arena, id, "prefix")
    let head: String = node_head(lines, kind, path, start, end)
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_use_item(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("name", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    extras = join_text(extras, take_opt("alias", arena_node_text(arena, id)))
    extras = join_text(extras, take_opt_span(lines, "alias_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_path(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_num("segments", count_children_in(arena, id, "segment."))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_path_segment(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("text", arena_node_text(arena, id))
    let has_span: Bool = arena_node_span_start(arena, id) < arena_node_span_end(arena, id)
    extras = join_text(extras, attr_bool("has_span", has_span))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_function(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_str("vis", arena_vis_name(arena_node_flags(arena, id)))
    extras = join_text(extras, attr_bool("is_async", arena_node_has_flag(arena, id, flag_async())))
    extras = join_text(extras, attr_bool("is_unsafe", arena_node_has_flag(arena, id, flag_unsafe())))
    extras = join_text(extras, take_opt("abi", arena_node_text(arena, id)))
    extras = join_text(extras, take("name", arena_node_name(arena, id)))
    extras = join_text(extras, take_opt_span(lines, "name_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    extras = join_text(extras, attr_num("generics", count_children_in(arena, id, "generic.")))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_param_regular(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("name", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    if arena_node_has_flag(arena, id, flag_borrow()) {
        extras = join_text(extras, attr_bool("is_borrow", true))
    }
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_param_receiver(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_str("receiver", arena_receiver_name(arena_node_detail(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_generic_param(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("name", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_where_predicate(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    return walk_leaf_kind(arena, lines, id, path, kind)
}

fn walk_global(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_str("vis", arena_vis_name(arena_node_flags(arena, id)))
    extras = join_text(extras, take("name", arena_node_name(arena, id)))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_struct(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_str("vis", arena_vis_name(arena_node_flags(arena, id)))
    extras = join_text(extras, attr_bool("is_extern", arena_node_has_flag(arena, id, flag_extern())))
    extras = join_text(extras, attr_bool("is_data", arena_node_has_flag(arena, id, flag_data())))
    extras = join_text(extras, take("name", arena_node_name(arena, id)))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    extras = join_text(extras, attr_num("fields", count_children_in(arena, id, "field.")))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_field(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_bool("is_pub", arena_node_has_flag(arena, id, flag_public()))
    extras = join_text(extras, take("name", arena_node_name(arena, id)))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_enum(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_str("vis", arena_vis_name(arena_node_flags(arena, id)))
    extras = join_text(extras, attr_bool("is_extern", arena_node_has_flag(arena, id, flag_extern())))
    extras = join_text(extras, take("name", arena_node_name(arena, id)))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    extras = join_text(extras, attr_num("variants", count_children_in(arena, id, "variant.")))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_enum_variant(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("name", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    extras = join_text(extras, attr_str("fields", variant_shape_name(arena_node_detail(arena, id))))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn variant_shape_name(detail: Int) -> String {
    var builder: Line = line_new()
    if detail == 2 {
        builder.text("tuple")
    } else if detail == 3 {
        builder.text("struct")
    } else {
        builder.text("unit")
    }
    return builder.finish()
}

fn walk_trait(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_str("vis", arena_vis_name(arena_node_flags(arena, id)))
    extras = join_text(extras, take("name", arena_node_name(arena, id)))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    extras = join_text(extras, attr_num("methods", count_children_in(arena, id, "method.")))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_impl(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_num("generics", count_children_in(arena, id, "generic."))
    extras = join_text(extras, attr_num("methods", count_children_in(arena, id, "method.")))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_type_alias(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_str("vis", arena_vis_name(arena_node_flags(arena, id)))
    extras = join_text(extras, attr_bool("is_opaque", arena_node_has_flag(arena, id, flag_opaque())))
    extras = join_text(extras, take("name", arena_node_name(arena, id)))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    extras = join_text(extras, attr_num("generics", count_children_in(arena, id, "generic.")))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_extern_block(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_str("vis", arena_vis_name(arena_node_flags(arena, id)))
    extras = join_text(extras, take("abi", arena_node_text(arena, id)))
    extras = join_text(extras, attr_num("functions", count_children_in(arena, id, "function.")))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_type(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let detail: Int = arena_node_detail(arena, id)
    var extras: String = empty_extras()
    if kind == "TypePointer" {
        extras = attr_bool("is_const", arena_node_has_flag(arena, id, flag_pointer_const()))
    } else if kind == "TypeArray" {
        extras = take("len", arena_node_text(arena, id))
    } else if kind == "TypeNamed" {
        extras = attr_num("args", count_children_in(arena, id, "arg."))
    } else if kind == "TypeTuple" {
        extras = attr_num("items", count_children_in(arena, id, "item."))
    } else if kind == "TypeCallable" {
        extras = attr_num("params", count_children_in(arena, id, "param."))
    }
    let unused_detail: Int = detail
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_block(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    return walk_leaf_kind(arena, lines, id, path, kind)
}

fn walk_stmt_let(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_bool("mutable", arena_node_has_flag(arena, id, flag_mutable()))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_stmt_for(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_bool("is_await", arena_node_has_flag(arena, id, flag_for_await()))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_stmt_expr(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_bool("terminated", arena_node_has_flag(arena, id, flag_terminated()))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_name(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = take("name", arena_node_name(arena, id))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_integer(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = take("text", arena_node_text(arena, id))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_string(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("value", arena_node_text(arena, id))
    extras = join_text(extras, attr_bool("is_format", arena_node_has_flag(arena, id, flag_format_string())))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_bool(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_bool("value", arena_node_has_flag(arena, id, flag_bool_value()))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_items(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String, key: String) -> String {
    let extras: String = attr_num(key, count_children_in(arena, id, "item."))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_repeat_array(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("len", arena_node_text(arena, id))
    extras = join_text(extras, take_opt_span(lines, "len_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_count(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String, key: String, prefix: String) -> String {
    let extras: String = attr_num(key, count_children_in(arena, id, prefix))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_closure(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_bool("is_move", arena_node_has_flag(arena, id, flag_move_closure()))
    extras = join_text(extras, attr_num("params", count_children_in(arena, id, "param.")))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_member(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("field", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "field_span", arena_node_aux_span_start(arena, id), arena_node_aux_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_binary(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_str("op", arena_binary_op_name(arena_node_detail(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_unary(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_str("op", arena_unary_op_name(arena_node_detail(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_expr_size_of(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_bool("is_align", arena_node_has_flag(arena, id, flag_is_align()))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_call_arg_named(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("name", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_struct_literal_field(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("name", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_closure_param(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("name", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "decl_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_pattern_name(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = take("name", arena_node_name(arena, id))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_pattern_tuple_struct(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_num("items", count_children_in(arena, id, "item."))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_pattern_struct(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = attr_num("fields", count_children_in(arena, id, "field."))
    extras = join_text(extras, attr_bool("has_rest", arena_node_has_flag(arena, id, flag_rest())))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_pattern_text(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = take("text", arena_node_text(arena, id))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_pattern_range(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take_opt("start", arena_node_name(arena, id))
    extras = join_text(extras, take_opt("end", arena_node_text(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_pattern_bool(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let extras: String = attr_bool("value", arena_node_has_flag(arena, id, flag_bool_value()))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

fn walk_pattern_field(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    var extras: String = take("name", arena_node_name(arena, id))
    extras = join_text(extras, take_span(lines, "name_span", arena_node_span_start(arena, id), arena_node_span_end(arena, id)))
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_node(head, extras)
    return join_records(record, walk_children(arena, lines, id, path))
}

/// A record with no extras: head, newline, then the full child walk.
fn walk_leaf_kind(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_leaf(head)
    return join_records(record, walk_children(arena, lines, id, path))
}

/// Kinds whose reference extras are not arena-backed yet: emit the node head
/// and walk every child, without inventing fields.
fn walk_generic(arena: *mut U8, lines: *mut U8, id: Int, path: String, kind: String) -> String {
    let head: String = node_head(lines, kind, path, arena_node_span_start(arena, id), arena_node_span_end(arena, id))
    let record: String = close_leaf(head)
    return join_records(record, walk_children(arena, lines, id, path))
}

// ---- module walk ----------------------------------------------------------

/// Render the module roots in reference order: package, uses, items.
fn walk_module(parser: *mut U8, arena: *mut U8, lines: *mut U8) -> String {
    var builder: Line = line_new()
    let package_id: Int = parser_package(parser)
    if package_id >= 0 {
        var package_builder: Line = line_new()
        package_builder.text("package")
        let package_path: String = package_builder.finish()
        let records: String = walk_node(arena, lines, package_id, package_path)
        builder.text(records)
        free_string(records)
    }
    let use_total: Int = parser_use_count(parser)
    var use_index: Int = 0
    while use_index < use_total {
        let use_id: Int = parser_use_at(parser, use_index)
        let use_path: String = index_label("use.", use_index)
        let records: String = walk_node(arena, lines, use_id, use_path)
        builder.text(records)
        free_string(records)
        use_index = use_index + 1
    }
    let item_total: Int = parser_item_count(parser)
    var item_index: Int = 0
    while item_index < item_total {
        let item_id: Int = parser_item_at(parser, item_index)
        let item_path: String = index_label("item.", item_index)
        let records: String = walk_node(arena, lines, item_id, item_path)
        builder.text(records)
        free_string(records)
        item_index = item_index + 1
    }
    return builder.finish()
}

// ---- diagnostics ----------------------------------------------------------

/// The lexer diagnostics as `DIAG` records, in order.
fn lex_diagnostics(parser: *mut U8, lines: *mut U8) -> String {
    var builder: Line = line_new()
    let total: Int = parser_lex_error_count(parser)
    var index: Int = 0
    while index < total {
        let start: Int = parser_lex_error_start(parser, index)
        let end: Int = parser_lex_error_end(parser, index)
        let span: String = span_text(lines, start, end)
        let code: String = index_label("E-LEX-", index + 1)
        let message: String = parser_lex_error_message(parser, index)
        let record: String = diag_record(index, code, span, message)
        builder.text(record)
        free_string(code)
        free_string(span)
        free_string(message)
        free_string(record)
        index = index + 1
    }
    return builder.finish()
}

/// The parser diagnostics as `DIAG` records, in order.
fn parse_diagnostics(parser: *mut U8, lines: *mut U8) -> String {
    var builder: Line = line_new()
    let total: Int = parser_error_count(parser)
    var index: Int = 0
    while index < total {
        let start: Int = parser_error_start(parser, index)
        let end: Int = parser_error_end(parser, index)
        let span: String = span_text(lines, start, end)
        let code: String = index_label("E-PARSE-", index + 1)
        let message: String = parser_error_message(parser, index)
        let record: String = diag_record(index, code, span, message)
        builder.text(record)
        free_string(code)
        free_string(span)
        free_string(message)
        free_string(record)
        index = index + 1
    }
    return builder.finish()
}

// ---- stage entry points ---------------------------------------------------

/// Render the `ast` stage records for `source`.
///
/// The returned string holds `NODE` records for a parsed module, or `DIAG`
/// records when the lexer or parser rejected the source; it never holds the
/// `FILE` / `META` / `END` framing (the driver in `main.ql` owns that). The
/// caller owns the result.
pub fn ast_stage_records(source: String, interface_mode: Bool) -> String {
    let parser: *mut U8 = parser_new(source, interface_mode)
    parser_run(parser)
    let lines: *mut U8 = lines_open(source)
    if parser_lex_failed(parser) {
        let records: String = lex_diagnostics(parser, lines)
        lines_close(lines)
        parser_free(parser)
        return records
    }
    if !parser_ok(parser) {
        let records: String = parse_diagnostics(parser, lines)
        lines_close(lines)
        parser_free(parser)
        return records
    }
    let arena: *mut U8 = parser_arena(parser)
    let records: String = walk_module(parser, arena, lines)
    lines_close(lines)
    parser_free(parser)
    return records
}

/// Render one arena subtree, for tests that build the arena directly.
///
/// `id` is the root id and `path` its QLFE path (`item.0`, ...); the caller owns
/// both `source` and `path`.
pub fn node_records(arena: *mut U8, source: String, id: Int, path: String) -> String {
    let lines: *mut U8 = lines_open(source)
    let records: String = walk_node(arena, lines, id, path)
    lines_close(lines)
    return records
}

/// Number of records in `records` (one trailing newline each).
pub fn record_lines(records: String) -> Int {
    let width: Int = records.len()
    var count: Int = 0
    var index: Int = 0
    while index < width {
        if byte_at_or(records, index) == BYTE_NEWLINE {
            count = count + 1
        }
        index = index + 1
    }
    return count
}

/// Whether `records` is the `DIAG` form (the first byte is `D`).
pub fn records_are_diags(records: String) -> Bool {
    if records.len() == 0 {
        return false
    }
    return byte_at_or(records, 0) == 68
}

/// Number of lines in `records` that start with `prefix`.
///
/// The `hir` stage renders `NODE` / `LOCAL` / `DIAG` rows in one body, so the
/// driver classifies them by their leading record word.
pub fn prefix_line_count(records: String, prefix: String) -> Int {
    let width: Int = records.len()
    let prefix_width: Int = prefix.len()
    var count: Int = 0
    var index: Int = 0
    var line_start: Bool = true
    while index < width {
        let byte: Int = byte_at_or(records, index)
        if byte == BYTE_NEWLINE {
            line_start = true
        } else if line_start {
            line_start = false
            if index + prefix_width <= width {
                var matched: Bool = true
                var step: Int = 0
                while step < prefix_width {
                    if byte_at_or(records, index + step) != byte_at_or(prefix, step) {
                        matched = false
                        step = prefix_width
                    } else {
                        step = step + 1
                    }
                }
                if matched {
                    count = count + 1
                }
            }
        }
        index = index + 1
    }
    return count
}
