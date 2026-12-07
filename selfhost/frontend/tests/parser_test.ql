// Self check for the P1 parser skeleton (`src/parser.ql`).
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions, so `ok` means the parser stayed bounded and panic free on every
// input below.
//
// The shape checks pin the arena the parser writes (root node kinds, labels,
// child counts and spans for the minimal module). The robustness checks mirror
// the `crates/ql-parser/tests/parser_robustness.rs` contract without the Rust
// corpus: a truncated or malformed module must return, must never grow the
// diagnostic list past `parse_error_cap()`, and must stay releasable.

use selfhost.frontend.{ast_arena_len, ast_node_child_at, ast_node_child_count, ast_node_child_label, ast_node_end, ast_node_kind_name, ast_node_name, ast_node_start, parse_arena, parse_error_cap, parse_error_count, parse_free, parse_item_at, parse_item_count, parse_lex_error_count, parse_lex_failed, parse_mark, parse_module, parse_module_interface, parse_ok, parse_overflowed, parse_pos, parse_reset, parse_run, parse_use_count}
use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new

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

/// True when the state allocation succeeded (the handle is not empty).
fn state_ok(state: *mut U8) -> Bool {
    let empty: *mut U8 = none
    return state != empty
}

/// Parse `source` in full mode; the parser copies it, so nothing is freed here.
fn parse_text(source: String) -> *mut U8 {
    let state: *mut U8 = parse_module(source)
    let parsed: Int = parse_run(state)
    return state
}

/// Parse `source` in interface mode (function bodies are optional).
fn parse_interface_text(source: String) -> *mut U8 {
    let state: *mut U8 = parse_module_interface(source)
    let parsed: Int = parse_run(state)
    return state
}

/// The diagnostic list never exceeds the cap and never goes negative.
fn bounded(state: *mut U8) -> Int {
    let count: Int = parse_error_count(state)
    var failures: Int = check(count >= 0)
    failures = failures + check(count <= parse_error_cap())
    return failures
}

/// Release the parser; releasing never traps.
fn release(state: *mut U8) -> Int {
    let freed: Int = parse_free(state)
    return check(freed >= 0)
}

/// The shared robustness contract: returns, bounded diagnostics, releasable.
fn check_robust(source: String) -> Int {
    let state: *mut U8 = parse_text(source)
    var failures: Int = check(state_ok(state))
    failures = failures + bounded(state)
    let again: Int = parse_run(state)
    failures = failures + check(again >= 0)
    failures = failures + check(parse_pos(state) >= 0)
    failures = failures + release(state)
    return failures
}

/// `fn f() { ten times { and } }` as one flat module.
fn nest_source(depth: Int) -> String {
    var builder: Line = line_new()
    let opened: Int = builder.text("fn f() {")
    var index: Int = 0
    while index < depth {
        let brace: Int = builder.text("{")
        index = index + 1
    }
    var closing: Int = 0
    while closing < depth {
        let brace: Int = builder.text("}")
        closing = closing + 1
    }
    let tail: Int = builder.text("}")
    return builder.finish()
}

/// `fn () {} fn () {} ...`: one item-level diagnostic per malformed item, so
/// forty of them overflow the diagnostic cap and keep the parser bounded.
fn overflow_source() -> String {
    var builder: Line = line_new()
    var index: Int = 0
    while index < 40 {
        let wrote: Int = builder.text("fn () {} ")
        index = index + 1
    }
    return builder.finish()
}

fn check_empty_module() -> Int {
    let state: *mut U8 = parse_text("")
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 0)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 0)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_comment_only_module() -> Int {
    let state: *mut U8 = parse_text("// nothing but this comment ")
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 0)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 0)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_minimal_module_shape() -> Int {
    let state: *mut U8 = parse_text("fn f() {}")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 2)
    // The body is parsed before the item that owns it, so the arena appends
    // `Block` first and `Function` second.
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Function")
    failures = failures + same(ast_node_name(arena, item), "f")
    failures = failures + check(ast_node_start(arena, item) == 0)
    failures = failures + check(ast_node_end(arena, item) == 9)
    failures = failures + check(ast_node_child_count(arena, item) == 1)
    failures = failures + same(ast_node_child_label(arena, item, 0), "body")
    let body: Int = ast_node_child_at(arena, item, 0)
    failures = failures + same(ast_node_kind_name(arena, body), "Block")
    failures = failures + check(ast_node_start(arena, body) == 7)
    failures = failures + check(ast_node_end(arena, body) == 9)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_signature_surface() -> Int {
    let state: *mut U8 = parse_text("fn f(a: Int) -> Int where T: Sized { let x = a; }")
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 2)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_package_module() -> Int {
    let state: *mut U8 = parse_text("package a.b fn f() {}")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 6)
    // Arena order: path segments first, then the path, then the package.
    failures = failures + same(ast_node_kind_name(arena, 0), "PathSegment")
    failures = failures + same(ast_node_kind_name(arena, 1), "PathSegment")
    failures = failures + same(ast_node_kind_name(arena, 2), "Path")
    failures = failures + same(ast_node_kind_name(arena, 3), "Package")
    failures = failures + check(ast_node_child_count(arena, 2) == 2)
    failures = failures + same(ast_node_child_label(arena, 2, 0), "segment.0")
    failures = failures + same(ast_node_child_label(arena, 2, 1), "segment.1")
    failures = failures + check(ast_node_child_count(arena, 3) == 1)
    failures = failures + same(ast_node_child_label(arena, 3, 0), "path")
    failures = failures + check(ast_node_child_at(arena, 3, 0) == 2)
    failures = failures + check(ast_node_start(arena, 3) == 8)
    failures = failures + check(ast_node_end(arena, 3) == 11)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_grouped_use() -> Int {
    let state: *mut U8 = parse_text("package a use b.{c, d as e} fn f() {}")
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_use_count(state) == 1)
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 10)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_interface_module() -> Int {
    let state: *mut U8 = parse_interface_text("fn f()")
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 1)
    failures = failures + same(ast_node_kind_name(parse_arena(state), 0), "Function")
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_deep_nesting() -> Int {
    let state: *mut U8 = parse_text(nest_source(100))
    var failures: Int = check(parse_ok(state) == false)
    failures = failures + check(parse_error_count(state) >= 1)
    failures = failures + bounded(state)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 2)
    failures = failures + release(state)
    return failures
}

fn check_truncations() -> Int {
    var failures: Int = 0
    failures = failures + check_robust("f")
    failures = failures + check_robust("fn")
    failures = failures + check_robust("fn ")
    failures = failures + check_robust("fn f")
    failures = failures + check_robust("fn f(")
    failures = failures + check_robust("fn f(,")
    failures = failures + check_robust("fn f()")
    failures = failures + check_robust("fn f() {")
    failures = failures + check_robust("fn f() { let")
    failures = failures + check_robust("fn f() { let x = 1;")
    failures = failures + check_robust("fn f() { let x = 1; }")
    failures = failures + check_robust("package")
    failures = failures + check_robust("package a.")
    failures = failures + check_robust("use")
    failures = failures + check_robust("use b.{")
    return failures
}

fn check_unclosed_lexeme() -> Int {
    var builder: Line = line_new()
    let opened: Int = builder.text("fn f() { let x = ")
    let quote: Int = builder.byte(34)
    let tail: Int = builder.text("abc }")
    let source: String = builder.finish()
    let state: *mut U8 = parse_text(source)
    var failures: Int = check(parse_lex_failed(state))
    failures = failures + check(parse_lex_error_count(state) > 0)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_bad_token_streams() -> Int {
    var failures: Int = 0
    failures = failures + check_robust("fn f() { ) }")
    failures = failures + check_robust(";;;")
    failures = failures + check_robust("}")
    failures = failures + check_robust("fn data() {}")
    failures = failures + check_robust("pub")
    failures = failures + check_robust("fn f() -> { }")
    failures = failures + check_robust("fn f(a: ) {}")
    failures = failures + check_robust("fn f[]() {}")
    return failures
}

fn check_repeated_items() -> Int {
    let state: *mut U8 = parse_text("fn a() {} fn b() {}")
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 4)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_skipped_item_kinds() -> Int {
    let state: *mut U8 = parse_text("struct Foo { a: Int } const X: Int = 1; enum E { A } trait T {} extend Foo {} extern f();")
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 0)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 0)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_impl_skip_resumes() -> Int {
    let state: *mut U8 = parse_text("impl Foo { fn f() {} } fn g() {}")
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(parse_arena(state)) == 2)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_error_cap() -> Int {
    let state: *mut U8 = parse_text(overflow_source())
    var failures: Int = check(parse_overflowed(state))
    failures = failures + check(parse_error_count(state) == parse_error_cap())
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_mark_reset() -> Int {
    let state: *mut U8 = parse_module("fn f() {}")
    var failures: Int = 0
    let mark: Int = parse_mark(state)
    failures = failures + check(mark == 0)
    let parsed: Int = parse_run(state)
    failures = failures + check(parse_pos(state) > 0)
    failures = failures + check(parse_reset(state, mark))
    failures = failures + check(parse_pos(state) == 0)
    failures = failures + check(parse_error_count(state) == 0)
    failures = failures + check(parse_reset(state, 5) == false)
    failures = failures + check(parse_free(state) >= 0)
    return failures
}

fn check_invalid_handle() -> Int {
    let empty: *mut U8 = none
    let freed: Int = parse_free(empty)
    var failures: Int = check(freed == 0 - 1)
    failures = failures + check(parse_ok(empty) == false)
    failures = failures + check(parse_error_count(empty) == 0)
    failures = failures + check(parse_pos(empty) == 0)
    failures = failures + check(parse_mark(empty) == 0 - 1)
    failures = failures + check(parse_run(empty) == 0)
    return failures
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_empty_module()
    failures = failures + check_comment_only_module()
    failures = failures + check_minimal_module_shape()
    failures = failures + check_signature_surface()
    failures = failures + check_package_module()
    failures = failures + check_grouped_use()
    failures = failures + check_interface_module()
    failures = failures + check_deep_nesting()
    failures = failures + check_truncations()
    failures = failures + check_unclosed_lexeme()
    failures = failures + check_bad_token_streams()
    failures = failures + check_repeated_items()
    failures = failures + check_skipped_item_kinds()
    failures = failures + check_impl_skip_resumes()
    failures = failures + check_error_cap()
    failures = failures + check_mark_reset()
    failures = failures + check_invalid_handle()
    return failures
}
