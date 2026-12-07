// Self check for the frozen DP2 AST arena (`src/ast.ql`).
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions, so `ok` means every arena operation behaved as frozen.
//
// The table checks pin the variant set and order against
// `ALL_NODE_KINDS` in crates/ql-frontend-oracle/src/dump.rs: 79 names, `Package`
// first, `PatternField` last. The arena checks cover growth (ids are append
// order), node field round trips (span, aux span, interned name/text, flags,
// detail), labelled child lists in insertion order, the operator/receiver
// tables, and the invalid-id arms (every reader answers a documented default
// instead of trapping).
//
// Qlang has no cross-package `pub const`, so the flag bits the tests need are
// read through the package-root functions (`flag_public()` -> `1`, ...).

use selfhost.frontend.ast_arena_free as arena_free
use selfhost.frontend.ast_arena_len as arena_len
use selfhost.frontend.ast_arena_new as arena_new
use selfhost.frontend.ast_binary_op_code as binary_op_code
use selfhost.frontend.ast_binary_op_name as binary_op_name
use selfhost.frontend.ast_flag_async as flag_async
use selfhost.frontend.ast_flag_bool_value as flag_bool_value
use selfhost.frontend.ast_flag_data as flag_data
use selfhost.frontend.ast_flag_extern as flag_extern
use selfhost.frontend.ast_flag_format_string as flag_format_string
use selfhost.frontend.ast_flag_for_await as flag_for_await
use selfhost.frontend.ast_flag_is_align as flag_is_align
use selfhost.frontend.ast_flag_move_closure as flag_move_closure
use selfhost.frontend.ast_flag_mutable as flag_mutable
use selfhost.frontend.ast_flag_opaque as flag_opaque
use selfhost.frontend.ast_flag_pointer_const as flag_pointer_const
use selfhost.frontend.ast_flag_public as flag_public
use selfhost.frontend.ast_flag_rest as flag_rest
use selfhost.frontend.ast_flag_terminated as flag_terminated
use selfhost.frontend.ast_flag_unsafe as flag_unsafe
use selfhost.frontend.ast_kind_at as kind_at
use selfhost.frontend.ast_kind_count as kind_count
use selfhost.frontend.ast_kind_name_at as kind_name_at
use selfhost.frontend.ast_node_add_flag as node_add_flag
use selfhost.frontend.ast_node_aux_end as node_aux_end
use selfhost.frontend.ast_node_aux_start as node_aux_start
use selfhost.frontend.ast_node_child_at as node_child_at
use selfhost.frontend.ast_node_child_count as node_child_count
use selfhost.frontend.ast_node_child_label as node_child_label
use selfhost.frontend.ast_node_detail as node_detail
use selfhost.frontend.ast_node_end as node_end
use selfhost.frontend.ast_node_flags as node_flags
use selfhost.frontend.ast_node_has_flag as node_has_flag
use selfhost.frontend.ast_node_kind as node_kind
use selfhost.frontend.ast_node_kind_name as node_kind_name
use selfhost.frontend.ast_node_name as node_name
use selfhost.frontend.ast_node_new as node_new
use selfhost.frontend.ast_node_push_child as node_push_child
use selfhost.frontend.ast_node_set_aux_span as node_set_aux_span
use selfhost.frontend.ast_node_set_detail as node_set_detail
use selfhost.frontend.ast_node_set_flags as node_set_flags
use selfhost.frontend.ast_node_set_name as node_set_name
use selfhost.frontend.ast_node_set_span as node_set_span
use selfhost.frontend.ast_node_set_text as node_set_text
use selfhost.frontend.ast_node_start as node_start
use selfhost.frontend.ast_node_text as node_text
use selfhost.frontend.ast_node_valid as node_valid
use selfhost.frontend.ast_receiver_name as receiver_name
use selfhost.frontend.ast_unary_op_code as unary_op_code
use selfhost.frontend.ast_unary_op_name as unary_op_name
use selfhost.frontend.ast_vis_name as vis_name
use std.io.free_string as free_string
use std.option.Option as Option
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

/// The dump name behind an optional kind index, `"None"` for the empty option.
fn some_name(index: Option[Int]) -> String {
    return match index {
        Option.Some(inner) => kind_name_at(inner),
        Option.None => "None",
    }
}

/// True when the arena allocation succeeded (the handle is not empty).
fn arena_ok(arena: *mut U8) -> Bool {
    let empty: *mut U8 = none
    return arena != empty
}

/// Builds an indexed path label the way the P1 parser will: `generic.12`.
fn indexed_label(prefix: String, index: Int) -> String {
    var builder: Line = line_new()
    builder.text(prefix)
    builder.number(index)
    return builder.finish()
}

/// Variant set, order and the out-of-range arms of the kind table.
fn check_kind_table() -> Int {
    var failures: Int = 0
    failures = failures + check(kind_count() == 79)
    failures = failures + same(kind_name_at(0), "Package")
    failures = failures + same(kind_name_at(3), "Path")
    failures = failures + same(kind_name_at(55), "ExprBinary")
    failures = failures + same(kind_name_at(78), "PatternField")
    failures = failures + same(kind_name_at(79), "")
    failures = failures + same(kind_name_at(0 - 1), "")
    failures = failures + same(some_name(kind_at(0)), "Package")
    failures = failures + same(some_name(kind_at(78)), "PatternField")
    failures = failures + same(some_name(kind_at(79)), "None")
    failures = failures + same(some_name(kind_at(0 - 1)), "None")
    return failures
}

/// Append order is id order; growth past the initial capacity keeps the ids.
fn check_arena_growth() -> Int {
    var failures: Int = 0
    let arena: *mut U8 = arena_new()
    failures = failures + check(arena_ok(arena))
    failures = failures + check(arena_len(arena) == 0)
    failures = failures + check(node_valid(arena, 0) == false)
    failures = failures + check(node_valid(arena, 0 - 1) == false)
    let first: Int = node_new(arena, 3, 0, 4)
    let second: Int = node_new(arena, 55, 5, 9)
    let third: Int = node_new(arena, 78, 10, 12)
    failures = failures + check(first == 0)
    failures = failures + check(second == 1)
    failures = failures + check(third == 2)
    failures = failures + check(arena_len(arena) == 3)
    failures = failures + check(node_valid(arena, 2))
    failures = failures + check(node_valid(arena, 3) == false)
    failures = failures + same(node_kind_name(arena, 0), "Path")
    failures = failures + same(node_kind_name(arena, 1), "ExprBinary")
    failures = failures + same(node_kind_name(arena, 2), "PatternField")
    // Grow well past the first allocation; ids must stay dense and ordered.
    var index: Int = 3
    while index < 103 {
        let created: Int = node_new(arena, index % 79, index, index + 1)
        failures = failures + check(created == index)
        index = index + 1
    }
    failures = failures + check(arena_len(arena) == 103)
    failures = failures + check(node_kind(arena, 100) == 100 % 79)
    failures = failures + check(node_start(arena, 100) == 100)
    failures = failures + check(node_end(arena, 100) == 101)
    let freed: Int = arena_free(arena)
    failures = failures + check(freed == 0)
    return failures
}

/// Span, auxiliary span, interned name/text, flags and detail round trips.
fn check_node_fields() -> Int {
    var failures: Int = 0
    let arena: *mut U8 = arena_new()
    let id: Int = node_new(arena, 5, 3, 11)
    failures = failures + check(node_kind(arena, id) == 5)
    failures = failures + check(node_start(arena, id) == 3)
    failures = failures + check(node_end(arena, id) == 11)
    failures = failures + check(node_set_span(arena, id, 4, 12))
    failures = failures + check(node_start(arena, id) == 4)
    failures = failures + check(node_end(arena, id) == 12)
    failures = failures + check(node_set_aux_span(arena, id, 6, 7))
    failures = failures + check(node_aux_start(arena, id) == 6)
    failures = failures + check(node_aux_end(arena, id) == 7)
    failures = failures + check(node_set_name(arena, id, "add"))
    failures = failures + same(node_name(arena, id), "add")
    failures = failures + check(node_set_text(arena, id, "12"))
    failures = failures + same(node_text(arena, id), "12")
    // Absent name/text are the empty string, not a trap.
    let blank: Int = node_new(arena, 36, 0, 0)
    failures = failures + same(node_name(arena, blank), "")
    failures = failures + same(node_text(arena, blank), "")
    // Flags: replace, add one bit, test bits independently.
    failures = failures + check(node_flags(arena, id) == 0)
    failures = failures + check(node_set_flags(arena, id, flag_async()))
    failures = failures + check(node_flags(arena, id) == 2)
    failures = failures + check(node_has_flag(arena, id, flag_async()))
    failures = failures + check(node_add_flag(arena, id, flag_public()))
    failures = failures + check(node_flags(arena, id) == 3)
    failures = failures + check(node_has_flag(arena, id, flag_public()))
    failures = failures + check(node_has_flag(arena, id, flag_unsafe()) == false)
    failures = failures + check(node_set_detail(arena, id, 7))
    failures = failures + check(node_detail(arena, id) == 7)
    // Mutators and readers reject invalid ids with the documented defaults.
    failures = failures + check(node_set_span(arena, 99, 0, 1) == false)
    failures = failures + check(node_set_name(arena, 99, "x") == false)
    failures = failures + same(node_kind_name(arena, 99), "")
    failures = failures + same(node_name(arena, 99), "")
    failures = failures + check(node_detail(arena, 99) == 0)
    let freed: Int = arena_free(arena)
    failures = failures + check(freed == 0)
    return failures
}

/// Labelled children keep insertion order, ids and labels; bad indices default.
fn check_children() -> Int {
    var failures: Int = 0
    let arena: *mut U8 = arena_new()
    let parent: Int = node_new(arena, 51, 0, 20)
    let callee: Int = node_new(arena, 36, 0, 3)
    let arg0: Int = node_new(arena, 37, 4, 5)
    let arg1: Int = node_new(arena, 37, 7, 8)
    failures = failures + check(node_child_count(arena, parent) == 0)
    failures = failures + check(node_push_child(arena, parent, "callee", callee) >= 0)
    failures = failures + check(node_push_child(arena, parent, "arg.0", arg0) >= 0)
    let dynamic: String = indexed_label("arg.", 1)
    failures = failures + check(node_push_child(arena, parent, dynamic, arg1) >= 0)
    let freed_dynamic: Int = free_string(dynamic)
    failures = failures + check(node_child_count(arena, parent) == 3)
    failures = failures + check(node_child_at(arena, parent, 0) == callee)
    failures = failures + check(node_child_at(arena, parent, 1) == arg0)
    failures = failures + check(node_child_at(arena, parent, 2) == arg1)
    failures = failures + same(node_child_label(arena, parent, 0), "callee")
    failures = failures + same(node_child_label(arena, parent, 1), "arg.0")
    failures = failures + same(node_child_label(arena, parent, 2), "arg.1")
    failures = failures + check(node_child_at(arena, parent, 3) == 0 - 1)
    failures = failures + check(node_child_at(arena, parent, 0 - 1) == 0 - 1)
    failures = failures + same(node_child_label(arena, parent, 3), "")
    failures = failures + check(node_push_child(arena, 99, "x", 0) == 0 - 1)
    failures = failures + check(node_child_count(arena, 99) == 0)
    let freed: Int = arena_free(arena)
    failures = failures + check(freed == 0)
    return failures
}

/// Operator, receiver and visibility tables, including the unknown arms.
fn check_tables() -> Int {
    var failures: Int = 0
    failures = failures + check(binary_op_code("=".view()) == 1)
    failures = failures + check(binary_op_code("+".view()) == 9)
    failures = failures + check(binary_op_code("==".view()) == 14)
    failures = failures + check(binary_op_code("?".view()) == 0)
    failures = failures + same(binary_op_name(1), "Assign")
    failures = failures + same(binary_op_name(9), "Add")
    failures = failures + same(binary_op_name(19), "LtEq")
    failures = failures + same(binary_op_name(0), "")
    failures = failures + same(binary_op_name(20), "")
    failures = failures + check(unary_op_code("!".view()) == 1)
    failures = failures + check(unary_op_code("await".view()) == 4)
    failures = failures + check(unary_op_code("?".view()) == 0)
    failures = failures + same(unary_op_name(4), "Await")
    failures = failures + same(unary_op_name(7), "AddressOf")
    failures = failures + same(unary_op_name(8), "")
    failures = failures + same(receiver_name(1), "readonly")
    failures = failures + same(receiver_name(3), "move")
    failures = failures + same(receiver_name(5), "shared")
    failures = failures + same(receiver_name(6), "")
    failures = failures + same(vis_name(0), "private")
    failures = failures + same(vis_name(flag_public()), "public")
    failures = failures + same(vis_name(flag_public() | flag_async()), "public")
    return failures
}

/// The flag bits are distinct powers of two and match the documented values.
fn check_flags() -> Int {
    var failures: Int = 0
    failures = failures + check(flag_public() == 1)
    failures = failures + check(flag_async() == 2)
    failures = failures + check(flag_unsafe() == 4)
    failures = failures + check(flag_mutable() == 8)
    failures = failures + check(flag_format_string() == 16)
    failures = failures + check(flag_move_closure() == 32)
    failures = failures + check(flag_terminated() == 64)
    failures = failures + check(flag_extern() == 128)
    failures = failures + check(flag_data() == 256)
    failures = failures + check(flag_opaque() == 512)
    failures = failures + check(flag_rest() == 1024)
    failures = failures + check(flag_pointer_const() == 2048)
    failures = failures + check(flag_is_align() == 4096)
    failures = failures + check(flag_for_await() == 8192)
    failures = failures + check(flag_bool_value() == 16384)
    let arena: *mut U8 = arena_new()
    let id: Int = node_new(arena, 0, 0, 0)
    failures = failures + check(node_add_flag(arena, id, flag_rest()))
    failures = failures + check(node_add_flag(arena, id, flag_for_await()))
    let freed: Int = arena_free(arena)
    failures = failures + check(freed == 0)
    return failures
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_kind_table()
    failures = failures + check_arena_growth()
    failures = failures + check_node_fields()
    failures = failures + check_children()
    failures = failures + check_tables()
    failures = failures + check_flags()
    return failures
}
