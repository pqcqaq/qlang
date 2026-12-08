// Self check for the P3 type / path / parameter slice (`src/parser_type.ql`).
//
// Every case builds a fresh arena and a fresh `TypeState` over a small token
// source, parses one construct and pins the A0 shape the reference parser
// produces: node kind, span, extras text, child labels and the diagnostic
// span/message. `ql test` runs this file with the package root as the working
// directory and turns a non-zero exit code into a failure; the code is the
// number of failed assertions, so `ok` means `main` returned 0.
//
// The cases mirror `crates/ql-parser/src/parser/item.rs` (`parse_type_inner`,
// `parse_params`, `parse_generic_params`, `parse_where_clause`) and
// `crates/ql-parser/src/parser/mod.rs` (`parse_path`, `expect_ident_token`).

use selfhost.frontend.{ast_arena_free, ast_arena_new, ast_flag_pointer_const, ast_node_child_at, ast_node_child_count, ast_node_child_label, ast_node_detail, ast_node_end, ast_node_has_flag, ast_node_kind_name, ast_node_name, ast_node_new, ast_node_start, ast_node_text, type_parser_error_count, type_parser_error_end, type_parser_error_message, type_parser_error_start, type_parser_free, type_parser_lex_failed, type_parser_new, type_parser_parse_bound_list, type_parser_parse_generic_params, type_parser_parse_param, type_parser_parse_param_list, type_parser_parse_path, type_parser_parse_type, type_parser_parse_where_clause, type_parser_pos, type_parser_token_count}

use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new
use std.option.Option as Option
use std.out.print_line_int

static CHECK_CALLS: Int = 0

fn check(condition: Bool) -> Int {
    CHECK_CALLS = CHECK_CALLS + 1
    if condition {
        return 0
    }
    let printed: Option[Int] = print_line_int(CHECK_CALLS)
    return 1
}

/// Compare two strings and release both: one string never outlives a check.
fn same(actual: String, expected: String) -> Int {
    let equal: Bool = actual == expected
    let freed_actual: Int = free_string(actual)
    let freed_expected: Int = free_string(expected)
    return check(equal)
}

fn span_is(arena: *mut U8, id: Int, start: Int, end: Int) -> Int {
    let ok_start: Bool = ast_node_start(arena, id) == start
    let ok_end: Bool = ast_node_end(arena, id) == end
    return check(ok_start && ok_end)
}

fn kind_is(arena: *mut U8, id: Int, expected: String) -> Int {
    return same(ast_node_kind_name(arena, id), expected)
}

/// A throw-away parent node for the `*_into(parent)` entry points.
fn root(arena: *mut U8) -> Int {
    return ast_node_new(arena, 0, 0, 0)
}

fn pos_is_done(handle: *mut U8) -> Int {
    let pos: Int = type_parser_pos(handle)
    let count: Int = type_parser_token_count(handle)
    return check(pos == count - 1)
}

// ---- type expressions -----------------------------------------------------

fn case_pointer_const() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("*const U8", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + check(node >= 0)
    failures = failures + kind_is(arena, node, "TypePointer")
    failures = failures + span_is(arena, node, 0, 9)
    failures = failures + check(ast_node_has_flag(arena, node, ast_flag_pointer_const()))
    failures = failures + check(ast_node_child_count(arena, node) == 1)
    failures = failures + same(ast_node_child_label(arena, node, 0), "inner")
    failures = failures + kind_is(arena, ast_node_child_at(arena, node, 0), "TypeNamed")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_pointer_mut() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("*mut U8", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypePointer")
    failures = failures + check(!ast_node_has_flag(arena, node, ast_flag_pointer_const()))
    failures = failures + span_is(arena, node, 0, 7)
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_array_literal() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("[U8; 16]", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypeArray")
    failures = failures + span_is(arena, node, 0, 8)
    failures = failures + same(ast_node_text(arena, node), "16")
    failures = failures + check(ast_node_child_count(arena, node) == 1)
    failures = failures + same(ast_node_child_label(arena, node, 0), "element")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_array_generic_length() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("[U8; Len]", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypeArray")
    failures = failures + same(ast_node_text(arena, node), "Len")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_paren_single() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(Int)", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypeNamed")
    failures = failures + span_is(arena, node, 1, 4)
    failures = failures + check(ast_node_child_count(arena, node) == 1)
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_tuple_one() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(Int,)", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypeTuple")
    failures = failures + span_is(arena, node, 0, 6)
    failures = failures + check(ast_node_child_count(arena, node) == 1)
    failures = failures + same(ast_node_child_label(arena, node, 0), "item.0")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_tuple_empty() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("()", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypeTuple")
    failures = failures + check(ast_node_child_count(arena, node) == 0)
    failures = failures + span_is(arena, node, 0, 2)
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_callable() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(Int, *U8) -> Bool", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypeCallable")
    failures = failures + span_is(arena, node, 0, 18)
    failures = failures + check(ast_node_child_count(arena, node) == 3)
    failures = failures + same(ast_node_child_label(arena, node, 0), "param.0")
    failures = failures + same(ast_node_child_label(arena, node, 1), "param.1")
    failures = failures + same(ast_node_child_label(arena, node, 2), "ret")
    failures = failures + kind_is(arena, ast_node_child_at(arena, node, 1), "TypePointer")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_named_generic_args() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("Vec[U8, Len]", arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypeNamed")
    failures = failures + span_is(arena, node, 0, 12)
    failures = failures + check(ast_node_child_count(arena, node) == 3)
    failures = failures + same(ast_node_child_label(arena, node, 0), "path")
    failures = failures + same(ast_node_child_label(arena, node, 1), "arg.0")
    failures = failures + same(ast_node_child_label(arena, node, 2), "arg.1")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_dotted_path() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("std.string.String", arena)
    let node: Int = type_parser_parse_type(handle)
    let path: Int = ast_node_child_at(arena, node, 0)
    var failures: Int = 0
    failures = failures + kind_is(arena, path, "Path")
    failures = failures + check(ast_node_child_count(arena, path) == 3)
    failures = failures + same(ast_node_child_label(arena, path, 0), "segment.0")
    failures = failures + same(ast_node_text(arena, ast_node_child_at(arena, path, 0)), "std")
    failures = failures + same(ast_node_text(arena, ast_node_child_at(arena, path, 2)), "String")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

/// `never` has no dedicated reference syntax or AST kind in this baseline: it
/// is an ordinary named path and must round-trip as `TypeNamed`.
fn case_never_named() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("never", arena)
    let node: Int = type_parser_parse_type(handle)
    let path: Int = ast_node_child_at(arena, node, 0)
    var failures: Int = 0
    failures = failures + kind_is(arena, node, "TypeNamed")
    failures = failures + same(ast_node_text(arena, ast_node_child_at(arena, path, 0)), "never")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_path_entry() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("a.b.c", arena)
    let path: Int = type_parser_parse_path(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, path, "Path")
    failures = failures + span_is(arena, path, 0, 5)
    failures = failures + check(ast_node_child_count(arena, path) == 3)
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

// ---- generic parameters / bounds / where ---------------------------------

fn case_generic_params() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("[T: Foo + Bar, U]", arena)
    let parent: Int = root(arena)
    let ok: Bool = type_parser_parse_generic_params(handle, parent)
    var failures: Int = 0
    failures = failures + check(ok)
    failures = failures + check(ast_node_child_count(arena, parent) == 2)
    failures = failures + same(ast_node_child_label(arena, parent, 0), "generic.0")
    let first: Int = ast_node_child_at(arena, parent, 0)
    failures = failures + kind_is(arena, first, "GenericParam")
    failures = failures + span_is(arena, first, 1, 2)
    failures = failures + same(ast_node_name(arena, first), "T")
    failures = failures + check(ast_node_child_count(arena, first) == 2)
    failures = failures + same(ast_node_child_label(arena, first, 0), "bound.0")
    failures = failures + same(ast_node_child_label(arena, first, 1), "bound.1")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_bound_list() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("Foo + Bar", arena)
    let parent: Int = root(arena)
    let ok: Bool = type_parser_parse_bound_list(handle, parent)
    var failures: Int = 0
    failures = failures + check(ok)
    failures = failures + check(ast_node_child_count(arena, parent) == 2)
    failures = failures + same(ast_node_child_label(arena, parent, 1), "bound.1")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_where_clause() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("where T: Foo, U: Bar {", arena)
    let parent: Int = root(arena)
    let ok: Bool = type_parser_parse_where_clause(handle, parent)
    let pos: Int = type_parser_pos(handle)
    var failures: Int = 0
    failures = failures + check(ok)
    failures = failures + check(ast_node_child_count(arena, parent) == 2)
    failures = failures + same(ast_node_child_label(arena, parent, 0), "where.0")
    let first: Int = ast_node_child_at(arena, parent, 0)
    failures = failures + kind_is(arena, first, "WherePredicate")
    failures = failures + span_is(arena, first, 6, 7)
    failures = failures + check(ast_node_child_count(arena, first) == 2)
    failures = failures + same(ast_node_child_label(arena, first, 0), "target")
    failures = failures + same(ast_node_child_label(arena, first, 1), "bound.0")
    failures = failures + check(pos == 8)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

// ---- parameters -----------------------------------------------------------

fn case_receivers() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(self, var self, move self, &self, &mut self)", arena)
    let parent: Int = root(arena)
    let result: Int = type_parser_parse_param_list(handle, parent)
    var failures: Int = 0
    failures = failures + check(result == 1)
    failures = failures + check(ast_node_child_count(arena, parent) == 5)
    failures = failures + kind_is(arena, ast_node_child_at(arena, parent, 0), "ParamReceiver")
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, parent, 0)) == 1)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, parent, 1)) == 2)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, parent, 2)) == 3)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, parent, 3)) == 5)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, parent, 4)) == 4)
    failures = failures + same(ast_node_name(arena, ast_node_child_at(arena, parent, 4)), "Exclusive")
    failures = failures + span_is(arena, ast_node_child_at(arena, parent, 1), 7, 15)
    failures = failures + span_is(arena, ast_node_child_at(arena, parent, 4), 35, 44)
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_regular_params() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(a: Int, b: *const U8)", arena)
    let parent: Int = root(arena)
    let result: Int = type_parser_parse_param_list(handle, parent)
    let first: Int = ast_node_child_at(arena, parent, 0)
    let second: Int = ast_node_child_at(arena, parent, 1)
    var failures: Int = 0
    failures = failures + check(result == 1)
    failures = failures + check(ast_node_child_count(arena, parent) == 2)
    failures = failures + kind_is(arena, first, "ParamRegular")
    // The reference gives `Param::Regular` the span of its name only
    // (`Param::Regular.name_span`): crates/ql-parser/src/parser/item.rs:602-607
    // builds it from `name.span`, crates/ql-ast/src/items.rs:88-101 declares it,
    // and crates/ql-frontend-oracle/src/dump.rs:498-511 dumps the node span from
    // `name_span`. The oracle therefore prints `1..2` / `9..10` for these.
    failures = failures + span_is(arena, first, 1, 2)
    failures = failures + same(ast_node_name(arena, first), "a")
    failures = failures + check(ast_node_child_count(arena, first) == 1)
    failures = failures + same(ast_node_child_label(arena, first, 0), "ty")
    failures = failures + span_is(arena, second, 9, 10)
    failures = failures + kind_is(arena, ast_node_child_at(arena, second, 0), "TypePointer")
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_param_default_stops() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(a: Int = 1)", arena)
    let parent: Int = root(arena)
    let result: Int = type_parser_parse_param_list(handle, parent)
    let pos: Int = type_parser_pos(handle)
    var failures: Int = 0
    failures = failures + check(result == 0)
    failures = failures + check(pos == 4)
    failures = failures + check(ast_node_child_count(arena, parent) == 1)
    failures = failures + check(ast_node_child_count(arena, ast_node_child_at(arena, parent, 0)) == 1)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_param_entry() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("b: *U8", arena)
    let param: Int = type_parser_parse_param(handle)
    var failures: Int = 0
    failures = failures + kind_is(arena, param, "ParamRegular")
    failures = failures + same(ast_node_name(arena, param), "b")
    // `Param::Regular` spans its name only (see `case_regular_params`):
    // the reference oracle prints `0..1` for `b: *U8`.
    failures = failures + check(ast_node_start(arena, param) == 0)
    failures = failures + check(ast_node_end(arena, param) == 1)
    failures = failures + pos_is_done(handle)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

// ---- error paths ----------------------------------------------------------

fn one_error_matches(source: String, expected_start: Int, expected_end: Int, expected_message: String) -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new(source, arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + check(node < 0)
    failures = failures + check(!type_parser_lex_failed(handle))
    failures = failures + check(type_parser_error_count(handle) >= 1)
    failures = failures + check(type_parser_error_start(handle, 0) == expected_start)
    failures = failures + check(type_parser_error_end(handle, 0) == expected_end)
    failures = failures + same(type_parser_error_message(handle, 0), expected_message)
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_error_missing_inner() -> Int {
    return one_error_matches("*", 1, 1, "expected identifier path segment")
}

fn case_error_unclosed_paren() -> Int {
    return one_error_matches("(Int", 4, 4, "expected `)` after type list, found end of file")
}

fn case_error_array_separator() -> Int {
    return one_error_matches("[U8; 2 + 1]", 7, 8, "expected `]` after array type, found `+`")
}

fn case_error_array_length_overflow() -> Int {
    return one_error_matches("[U8; 18446744073709551616]", 5, 25, "array length literal must fit in `usize`")
}

fn case_error_param_colon() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(a)", arena)
    let parent: Int = root(arena)
    let result: Int = type_parser_parse_param_list(handle, parent)
    var failures: Int = 0
    failures = failures + check(result < 0)
    failures = failures + check(type_parser_error_count(handle) == 1)
    failures = failures + check(type_parser_error_start(handle, 0) == 2)
    failures = failures + same(type_parser_error_message(handle, 0), "expected `:` after parameter name, found `)`")
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_error_receiver_amp() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(&mut)", arena)
    let parent: Int = root(arena)
    let result: Int = type_parser_parse_param_list(handle, parent)
    var failures: Int = 0
    failures = failures + check(result < 0)
    failures = failures + check(type_parser_error_count(handle) == 1)
    failures = failures + same(type_parser_error_message(handle, 0), "expected `self` after `&`, found `)`")
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_error_receiver_var() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("(var)", arena)
    let parent: Int = root(arena)
    let result: Int = type_parser_parse_param_list(handle, parent)
    var failures: Int = 0
    failures = failures + check(result < 0)
    failures = failures + same(type_parser_error_message(handle, 0), "expected `self` after `var`, found `)`")
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

fn case_error_generic_close() -> Int {
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new("[T", arena)
    let parent: Int = root(arena)
    let ok: Bool = type_parser_parse_generic_params(handle, parent)
    var failures: Int = 0
    failures = failures + check(!ok)
    failures = failures + check(type_parser_error_count(handle) == 1)
    failures = failures + same(type_parser_error_message(handle, 0), "expected `]` after generic parameters, found end of file")
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

/// 65 nested pointers must report one nesting diagnostic and never recurse past
/// the shared 64 level cap.
fn case_error_nesting_limit() -> Int {
    var builder: Line = line_new()
    var index: Int = 0
    while index < 65 {
        let wrote: Int = builder.text("*")
        index = index + 1
    }
    let wrote_u8: Int = builder.text("U8")
    let source: String = builder.finish()
    let arena: *mut U8 = ast_arena_new()
    let handle: *mut U8 = type_parser_new(source, arena)
    let node: Int = type_parser_parse_type(handle)
    var failures: Int = 0
    failures = failures + check(node < 0)
    failures = failures + check(type_parser_error_count(handle) >= 1)
    failures = failures + same(type_parser_error_message(handle, 0), "type is nested too deeply (limit 64); simplify the input")
    let freed_handle: Int = type_parser_free(handle)
    let freed_arena: Int = ast_arena_free(arena)
    return failures
}

// ---- main -----------------------------------------------------------------

fn main() -> Int {
    var failures: Int = 0
    failures = failures + case_pointer_const()
    failures = failures + case_pointer_mut()
    failures = failures + case_array_literal()
    failures = failures + case_array_generic_length()
    failures = failures + case_paren_single()
    failures = failures + case_tuple_one()
    failures = failures + case_tuple_empty()
    failures = failures + case_callable()
    failures = failures + case_named_generic_args()
    failures = failures + case_dotted_path()
    failures = failures + case_never_named()
    failures = failures + case_path_entry()
    failures = failures + case_generic_params()
    failures = failures + case_bound_list()
    failures = failures + case_where_clause()
    failures = failures + case_receivers()
    failures = failures + case_regular_params()
    failures = failures + case_param_default_stops()
    failures = failures + case_param_entry()
    failures = failures + case_error_missing_inner()
    failures = failures + case_error_unclosed_paren()
    failures = failures + case_error_array_separator()
    failures = failures + case_error_array_length_overflow()
    failures = failures + case_error_param_colon()
    failures = failures + case_error_receiver_amp()
    failures = failures + case_error_receiver_var()
    failures = failures + case_error_generic_close()
    failures = failures + case_error_nesting_limit()
    return failures
}
