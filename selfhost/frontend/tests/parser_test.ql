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

use selfhost.frontend.{ast_arena_len, ast_flag_data, ast_flag_extern, ast_flag_opaque, ast_flag_public, ast_node_aux_end, ast_node_aux_start, ast_node_child_at, ast_node_child_count, ast_node_child_label, ast_node_detail, ast_node_end, ast_node_has_flag, ast_node_kind_name, ast_node_name, ast_node_start, ast_node_text, parse_arena, parse_error_cap, parse_error_count, parse_error_message, parse_free, parse_item_at, parse_item_count, parse_lex_error_count, parse_lex_failed, parse_mark, parse_module, parse_module_interface, parse_ok, parse_overflowed, parse_pos, parse_reset, parse_run, parse_use_count}
use std.option.Option as Option
use std.out.print_line_int
use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new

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
    // The `Function` node is created after the name, so it is appended before
    // its `Block` body.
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
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    // Function, the `a` parameter, the return type, the where predicate and its
    // bound path, and the body block.
    failures = failures + check(ast_arena_len(arena) == 18)
    let item: Int = parse_item_at(state, 0)
    failures = failures + check(ast_node_child_count(arena, item) == 4)
    failures = failures + same(ast_node_child_label(arena, item, 0), "param.0")
    failures = failures + same(ast_node_child_label(arena, item, 1), "ret")
    failures = failures + same(ast_node_child_label(arena, item, 2), "where.0")
    failures = failures + same(ast_node_child_label(arena, item, 3), "body")
    let param: Int = ast_node_child_at(arena, item, 0)
    failures = failures + same(ast_node_kind_name(arena, param), "ParamRegular")
    failures = failures + same(ast_node_name(arena, param), "a")
    failures = failures + check(ast_node_start(arena, param) == 5)
    failures = failures + check(ast_node_end(arena, param) == 6)
    let predicate: Int = ast_node_child_at(arena, item, 2)
    failures = failures + same(ast_node_kind_name(arena, predicate), "WherePredicate")
    failures = failures + check(ast_node_start(arena, predicate) == 26)
    failures = failures + check(ast_node_end(arena, predicate) == 27)
    failures = failures + check(ast_node_child_count(arena, predicate) == 2)
    let bound: Int = ast_node_child_at(arena, predicate, 1)
    failures = failures + same(ast_node_kind_name(arena, bound), "Path")
    let segment: Int = ast_node_child_at(arena, bound, 0)
    failures = failures + same(ast_node_kind_name(arena, segment), "PathSegment")
    failures = failures + same(ast_node_text(arena, segment), "Sized")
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
    // The depth-cap bailout path does not produce a well-formed arena: the
    // reference dump reports a diagnostic instead of nodes for this rejected
    // source, so pin an upper bound on the allocated arena rather than a count.
    failures = failures + check(ast_arena_len(parse_arena(state)) < 512)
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

fn check_item_kinds_built() -> Int {
    // struct / data struct / enum / trait / impl / extend are the P2b kinds:
    // each one now records its item node instead of being skipped.
    let state: *mut U8 = parse_text("struct Foo { a: Int } enum E { A } trait T {} extend Foo {} impl Foo {}")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 5)
    failures = failures + check(ast_arena_len(arena) == 16)
    failures = failures + same(ast_node_kind_name(arena, parse_item_at(state, 0)), "Struct")
    failures = failures + same(ast_node_name(arena, parse_item_at(state, 0)), "Foo")
    failures = failures + same(ast_node_kind_name(arena, parse_item_at(state, 1)), "Enum")
    failures = failures + same(ast_node_name(arena, parse_item_at(state, 1)), "E")
    failures = failures + same(ast_node_kind_name(arena, parse_item_at(state, 2)), "Trait")
    failures = failures + same(ast_node_name(arena, parse_item_at(state, 2)), "T")
    failures = failures + same(ast_node_kind_name(arena, parse_item_at(state, 3)), "Extend")
    failures = failures + same(ast_node_kind_name(arena, parse_item_at(state, 4)), "Impl")
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_global_decls() -> Int {
    // const and static are both `ItemKind::GlobalDecl` in the Rust front end:
    // kind, item span (with visibility), name, name span and the public flag.
    let state: *mut U8 = parse_text("const X: Int = 1; pub static S: Int = 2;")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    failures = failures + check(ast_arena_len(arena) == 10)
    let constant: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, constant), "Const")
    failures = failures + same(ast_node_name(arena, constant), "X")
    failures = failures + check(ast_node_start(arena, constant) == 0)
    failures = failures + check(ast_node_end(arena, constant) == 17)
    failures = failures + check(ast_node_aux_start(arena, constant) == 6)
    failures = failures + check(ast_node_aux_end(arena, constant) == 7)
    failures = failures + check(ast_node_has_flag(arena, constant, ast_flag_public()) == false)
    failures = failures + check(ast_node_child_count(arena, constant) == 2)
    let statik: Int = parse_item_at(state, 1)
    failures = failures + same(ast_node_kind_name(arena, statik), "Static")
    failures = failures + same(ast_node_name(arena, statik), "S")
    failures = failures + check(ast_node_start(arena, statik) == 18)
    failures = failures + check(ast_node_end(arena, statik) == 40)
    failures = failures + check(ast_node_aux_start(arena, statik) == 29)
    failures = failures + check(ast_node_aux_end(arena, statik) == 30)
    failures = failures + check(ast_node_has_flag(arena, statik, ast_flag_public()))
    failures = failures + check(ast_node_child_count(arena, statik) == 2)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_type_aliases() -> Int {
    let state: *mut U8 = parse_text("type A = Int; opaque type B = Int; pub type C = Int;")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 3)
    failures = failures + check(ast_arena_len(arena) == 12)
    let first: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, first), "TypeAlias")
    failures = failures + same(ast_node_name(arena, first), "A")
    failures = failures + check(ast_node_start(arena, first) == 0)
    failures = failures + check(ast_node_end(arena, first) == 13)
    failures = failures + check(ast_node_aux_start(arena, first) == 5)
    failures = failures + check(ast_node_aux_end(arena, first) == 6)
    failures = failures + check(ast_node_has_flag(arena, first, ast_flag_opaque()) == false)
    failures = failures + check(ast_node_has_flag(arena, first, ast_flag_public()) == false)
    let second: Int = parse_item_at(state, 1)
    failures = failures + same(ast_node_kind_name(arena, second), "TypeAlias")
    failures = failures + same(ast_node_name(arena, second), "B")
    failures = failures + check(ast_node_start(arena, second) == 14)
    failures = failures + check(ast_node_end(arena, second) == 34)
    failures = failures + check(ast_node_aux_start(arena, second) == 26)
    failures = failures + check(ast_node_has_flag(arena, second, ast_flag_opaque()))
    failures = failures + check(ast_node_has_flag(arena, second, ast_flag_public()) == false)
    let third: Int = parse_item_at(state, 2)
    failures = failures + same(ast_node_name(arena, third), "C")
    failures = failures + check(ast_node_start(arena, third) == 35)
    failures = failures + check(ast_node_end(arena, third) == 52)
    failures = failures + check(ast_node_has_flag(arena, third, ast_flag_opaque()) == false)
    failures = failures + check(ast_node_has_flag(arena, third, ast_flag_public()))
    failures = failures + check(ast_node_child_count(arena, first) == 1)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_extern_block() -> Int {
    let state: *mut U8 = parse_text("extern \"C\" { fn f(); pub unsafe fn g(); } pub extern \"system\" { }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    failures = failures + check(ast_arena_len(arena) == 4)
    let first: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, first), "ExternBlock")
    failures = failures + same(ast_node_text(arena, first), "C")
    failures = failures + check(ast_node_detail(arena, first) == 2)
    failures = failures + check(ast_node_start(arena, first) == 0)
    failures = failures + check(ast_node_end(arena, first) == 41)
    failures = failures + check(ast_node_has_flag(arena, first, ast_flag_public()) == false)
    failures = failures + check(ast_node_child_count(arena, first) == 2)
    let second: Int = parse_item_at(state, 1)
    failures = failures + same(ast_node_kind_name(arena, second), "ExternBlock")
    failures = failures + same(ast_node_text(arena, second), "system")
    failures = failures + check(ast_node_detail(arena, second) == 0)
    failures = failures + check(ast_node_start(arena, second) == 42)
    failures = failures + check(ast_node_end(arena, second) == 65)
    failures = failures + check(ast_node_has_flag(arena, second, ast_flag_public()))
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_extern_function_item() -> Int {
    // `extern "C" fn f();` is a `Function` item in the Rust front end: it keeps
    // the ABI string in `text` and has no body child (a forbidden body).
    //
    // NOTE: the Rust reference actually rejects an ABI function item at top
    // level (`expected item declaration`); the port accepts it, so this test
    // pins port behaviour. Tracked as a known deviation in the R2 report.
    let state: *mut U8 = parse_text("extern \"C\" fn f(); fn g() {}")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    let first: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, first), "Function")
    failures = failures + same(ast_node_name(arena, first), "f")
    failures = failures + same(ast_node_text(arena, first), "C")
    failures = failures + check(ast_node_start(arena, first) == 0)
    failures = failures + check(ast_node_end(arena, first) == 17)
    failures = failures + check(ast_node_child_count(arena, first) == 0)
    let second: Int = parse_item_at(state, 1)
    failures = failures + same(ast_node_name(arena, second), "g")
    failures = failures + check(ast_node_child_count(arena, second) == 1)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_p2a_interface_mode() -> Int {
    // Interface mode has no trailing `;` on a global: the next item keyword
    // ends the type and the declaration still records its name and span.
    let state: *mut U8 = parse_interface_text("const X: Int static S: Int")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    failures = failures + check(ast_arena_len(arena) == 10)
    let constant: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, constant), "Const")
    failures = failures + same(ast_node_name(arena, constant), "X")
    failures = failures + check(ast_node_end(arena, constant) == 12)
    failures = failures + same(ast_node_kind_name(arena, parse_item_at(state, 1)), "Static")
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_p2a_error_recovery() -> Int {
    var failures: Int = 0
    // Malformed const: one diagnostic, then the following `fn` still parses.
    let constant_state: *mut U8 = parse_text("const : Int = 1; fn good() {}")
    let constant_arena: *mut U8 = parse_arena(constant_state)
    failures = failures + check(parse_ok(constant_state) == false)
    failures = failures + check(parse_error_count(constant_state) >= 1)
    failures = failures + check(parse_item_count(constant_state) == 1)
    failures = failures + same(ast_node_kind_name(constant_arena, parse_item_at(constant_state, 0)), "Function")
    failures = failures + same(ast_node_name(constant_arena, parse_item_at(constant_state, 0)), "good")
    failures = failures + bounded(constant_state)
    failures = failures + release(constant_state)
    // Malformed type alias (missing `=`): recovers at the next item.
    let alias_state: *mut U8 = parse_text("type A Int; fn g() {}")
    failures = failures + check(parse_ok(alias_state) == false)
    failures = failures + check(parse_error_count(alias_state) >= 1)
    failures = failures + check(parse_item_count(alias_state) == 1)
    failures = failures + same(ast_node_name(parse_arena(alias_state), parse_item_at(alias_state, 0)), "g")
    failures = failures + bounded(alias_state)
    failures = failures + release(alias_state)
    // `extern` without an ABI string: one diagnostic, then recovery.
    let abi_state: *mut U8 = parse_text("extern { } fn h() {}")
    failures = failures + check(parse_ok(abi_state) == false)
    failures = failures + check(parse_item_count(abi_state) == 1)
    failures = failures + same(ast_node_name(parse_arena(abi_state), parse_item_at(abi_state, 0)), "h")
    failures = failures + bounded(abi_state)
    failures = failures + release(abi_state)
    // `extern "C" { fn f() }`: the missing `;` before the block's `}` is not
    // fatal in the Rust front end (`eat(Semi)` is lenient after a Forbidden
    // body), so the block still parses and nothing is swallowed past it.
    let semi_state: *mut U8 = parse_text("extern \"C\" { fn f() }")
    let semi_arena: *mut U8 = parse_arena(semi_state)
    failures = failures + check(parse_ok(semi_state))
    failures = failures + check(parse_error_count(semi_state) == 0)
    failures = failures + check(parse_item_count(semi_state) == 1)
    failures = failures + check(ast_node_end(semi_arena, parse_item_at(semi_state, 0)) == 21)
    failures = failures + same(ast_node_kind_name(semi_arena, parse_item_at(semi_state, 0)), "ExternBlock")
    failures = failures + same(ast_node_text(semi_arena, parse_item_at(semi_state, 0)), "C")
    failures = failures + check(ast_node_detail(semi_arena, parse_item_at(semi_state, 0)) == 1)
    failures = failures + bounded(semi_state)
    failures = failures + release(semi_state)
    return failures
}

fn check_impl_resumes() -> Int {
    let state: *mut U8 = parse_text("impl Foo { fn f() {} } fn g() {}")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    let impl_node: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, impl_node), "Impl")
    failures = failures + check(ast_node_child_count(arena, impl_node) == 2)
    failures = failures + same(ast_node_child_label(arena, impl_node, 0), "target")
    failures = failures + same(ast_node_child_label(arena, impl_node, 1), "method.0")
    let method: Int = ast_node_child_at(arena, impl_node, 1)
    failures = failures + same(ast_node_kind_name(arena, method), "Function")
    failures = failures + same(ast_node_name(arena, method), "f")
    failures = failures + same(ast_node_name(arena, parse_item_at(state, 1)), "g")
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_struct_item() -> Int {
    // Transfer of the Rust struct field list: generics, `pub` / `opaque` fields,
    // `[T: Copy]` bounds as `Path` children and field spans on the name token.
    let state: *mut U8 = parse_text("pub struct S[T: Copy] { pub x: Int, opaque y: Int }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 12)
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Struct")
    failures = failures + same(ast_node_name(arena, item), "S")
    failures = failures + check(ast_node_start(arena, item) == 0)
    failures = failures + check(ast_node_end(arena, item) == 51)
    failures = failures + check(ast_node_aux_start(arena, item) == 11)
    failures = failures + check(ast_node_aux_end(arena, item) == 12)
    failures = failures + check(ast_node_has_flag(arena, item, ast_flag_public()))
    failures = failures + check(ast_node_has_flag(arena, item, ast_flag_data()) == false)
    failures = failures + check(ast_node_has_flag(arena, item, ast_flag_extern()) == false)
    failures = failures + check(ast_node_child_count(arena, item) == 3)
    failures = failures + same(ast_node_child_label(arena, item, 0), "generic.0")
    failures = failures + same(ast_node_child_label(arena, item, 1), "field.0")
    failures = failures + same(ast_node_child_label(arena, item, 2), "field.1")
    let generic: Int = ast_node_child_at(arena, item, 0)
    failures = failures + same(ast_node_kind_name(arena, generic), "GenericParam")
    failures = failures + same(ast_node_name(arena, generic), "T")
    failures = failures + check(ast_node_child_count(arena, generic) == 1)
    failures = failures + same(ast_node_child_label(arena, generic, 0), "bound.0")
    let bound: Int = ast_node_child_at(arena, generic, 0)
    failures = failures + same(ast_node_kind_name(arena, bound), "Path")
    let segment: Int = ast_node_child_at(arena, bound, 0)
    failures = failures + same(ast_node_text(arena, segment), "Copy")
    let first: Int = ast_node_child_at(arena, item, 1)
    failures = failures + same(ast_node_kind_name(arena, first), "Field")
    failures = failures + same(ast_node_name(arena, first), "x")
    failures = failures + check(ast_node_start(arena, first) == 28)
    failures = failures + check(ast_node_end(arena, first) == 29)
    failures = failures + check(ast_node_has_flag(arena, first, ast_flag_public()))
    failures = failures + check(ast_node_has_flag(arena, first, ast_flag_opaque()) == false)
    let second: Int = ast_node_child_at(arena, item, 2)
    failures = failures + same(ast_node_name(arena, second), "y")
    failures = failures + check(ast_node_start(arena, second) == 43)
    failures = failures + check(ast_node_end(arena, second) == 44)
    failures = failures + check(ast_node_has_flag(arena, second, ast_flag_public()) == false)
    // The reference encodes an `opaque` field only as `is_pub = false`; a
    // field node carries no opaque flag.
    failures = failures + check(ast_node_has_flag(arena, second, ast_flag_opaque()) == false)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_struct_modifiers() -> Int {
    // `data struct` and `extern struct` both stay `Struct` items, with the
    // `data` / `extern` modifier flags from the Rust `StructDecl`.
    let state: *mut U8 = parse_text("data struct P { x: Int } extern struct E { y: Int }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    failures = failures + check(ast_arena_len(arena) == 10)
    let decl: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, decl), "Struct")
    failures = failures + same(ast_node_name(arena, decl), "P")
    failures = failures + check(ast_node_start(arena, decl) == 0)
    failures = failures + check(ast_node_end(arena, decl) == 24)
    failures = failures + check(ast_node_has_flag(arena, decl, ast_flag_data()))
    failures = failures + check(ast_node_has_flag(arena, decl, ast_flag_extern()) == false)
    let external: Int = parse_item_at(state, 1)
    failures = failures + same(ast_node_name(arena, external), "E")
    failures = failures + check(ast_node_start(arena, external) == 25)
    failures = failures + check(ast_node_end(arena, external) == 51)
    failures = failures + check(ast_node_has_flag(arena, external, ast_flag_extern()))
    failures = failures + check(ast_node_has_flag(arena, external, ast_flag_data()) == false)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_enum_item() -> Int {
    // The three Rust variant shapes: unit, tuple and struct; struct payload
    // fields are real `Field` nodes; tuple payload types are children (two for `B(Int, Int)`).
    let state: *mut U8 = parse_text("pub enum E { A, B(Int, Int), C { x: Int } }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 14)
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Enum")
    failures = failures + same(ast_node_name(arena, item), "E")
    failures = failures + check(ast_node_start(arena, item) == 0)
    failures = failures + check(ast_node_end(arena, item) == 43)
    failures = failures + check(ast_node_aux_start(arena, item) == 9)
    failures = failures + check(ast_node_aux_end(arena, item) == 10)
    failures = failures + check(ast_node_has_flag(arena, item, ast_flag_public()))
    failures = failures + check(ast_node_child_count(arena, item) == 3)
    failures = failures + same(ast_node_child_label(arena, item, 0), "variant.0")
    failures = failures + same(ast_node_child_label(arena, item, 2), "variant.2")
    let first: Int = ast_node_child_at(arena, item, 0)
    failures = failures + same(ast_node_kind_name(arena, first), "EnumVariant")
    failures = failures + same(ast_node_name(arena, first), "A")
    failures = failures + check(ast_node_detail(arena, first) == 1)
    failures = failures + check(ast_node_child_count(arena, first) == 0)
    let second: Int = ast_node_child_at(arena, item, 1)
    failures = failures + same(ast_node_name(arena, second), "B")
    failures = failures + check(ast_node_detail(arena, second) == 2)
    failures = failures + check(ast_node_child_count(arena, second) == 2)
    let third: Int = ast_node_child_at(arena, item, 2)
    failures = failures + same(ast_node_name(arena, third), "C")
    failures = failures + check(ast_node_detail(arena, third) == 3)
    failures = failures + check(ast_node_child_count(arena, third) == 1)
    failures = failures + same(ast_node_child_label(arena, third, 0), "field.0")
    let field: Int = ast_node_child_at(arena, third, 0)
    failures = failures + same(ast_node_kind_name(arena, field), "Field")
    failures = failures + same(ast_node_name(arena, field), "x")
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_trait_item() -> Int {
    // `fn f();` interface methods and bodiless `fn g() -> Int;` methods: both
    // are `Function` children (body is forbidden/optional) with the method span
    // starting at `fn`.
    let state: *mut U8 = parse_text("pub trait T { fn f(); pub fn g() -> Int; }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 6)
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Trait")
    failures = failures + same(ast_node_name(arena, item), "T")
    failures = failures + check(ast_node_end(arena, item) == 42)
    failures = failures + check(ast_node_has_flag(arena, item, ast_flag_public()))
    failures = failures + check(ast_node_child_count(arena, item) == 2)
    failures = failures + same(ast_node_child_label(arena, item, 0), "method.0")
    failures = failures + same(ast_node_child_label(arena, item, 1), "method.1")
    let first: Int = ast_node_child_at(arena, item, 0)
    failures = failures + same(ast_node_kind_name(arena, first), "Function")
    failures = failures + same(ast_node_name(arena, first), "f")
    failures = failures + check(ast_node_start(arena, first) == 14)
    failures = failures + check(ast_node_end(arena, first) == 20)
    failures = failures + check(ast_node_child_count(arena, first) == 0)
    failures = failures + check(ast_node_has_flag(arena, first, ast_flag_public()) == false)
    let second: Int = ast_node_child_at(arena, item, 1)
    failures = failures + same(ast_node_name(arena, second), "g")
    failures = failures + check(ast_node_start(arena, second) == 26)
    failures = failures + check(ast_node_end(arena, second) == 39)
    failures = failures + check(ast_node_has_flag(arena, second, ast_flag_public()))
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_impl_item() -> Int {
    // Receiver methods: `ParamReceiver` detail 1 = `self`, span over the
    // receiver tokens; the impl `target` is recorded as child 0.
    let state: *mut U8 = parse_text("impl Foo { fn f(self) {} }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 7)
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Impl")
    failures = failures + check(ast_node_start(arena, item) == 0)
    failures = failures + check(ast_node_end(arena, item) == 26)
    failures = failures + check(ast_node_child_count(arena, item) == 2)
    failures = failures + same(ast_node_child_label(arena, item, 0), "target")
    failures = failures + same(ast_node_child_label(arena, item, 1), "method.0")
    let method: Int = ast_node_child_at(arena, item, 1)
    failures = failures + same(ast_node_name(arena, method), "f")
    failures = failures + check(ast_node_child_count(arena, method) == 2)
    failures = failures + same(ast_node_child_label(arena, method, 0), "param.0")
    failures = failures + same(ast_node_child_label(arena, method, 1), "body")
    let param: Int = ast_node_child_at(arena, method, 0)
    failures = failures + same(ast_node_kind_name(arena, param), "ParamReceiver")
    failures = failures + check(ast_node_detail(arena, param) == 1)
    failures = failures + check(ast_node_start(arena, param) == 16)
    failures = failures + check(ast_node_end(arena, param) == 20)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_impl_header() -> Int {
    // `impl[T: Sized] Show for Foo where T: Copy`: generics, the where
    // predicate (span on the bounded type) and a `var self` receiver.
    let state: *mut U8 = parse_text("impl[T: Sized] Show for Foo where T: Copy { pub fn f(var self) -> Int { 1 } }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 23)
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Impl")
    failures = failures + check(ast_node_end(arena, item) == 77)
    failures = failures + check(ast_node_child_count(arena, item) == 5)
    failures = failures + same(ast_node_child_label(arena, item, 0), "generic.0")
    failures = failures + same(ast_node_child_label(arena, item, 1), "trait_ty")
    failures = failures + same(ast_node_child_label(arena, item, 2), "target")
    failures = failures + same(ast_node_child_label(arena, item, 3), "where.0")
    failures = failures + same(ast_node_child_label(arena, item, 4), "method.0")
    let generic: Int = ast_node_child_at(arena, item, 0)
    failures = failures + same(ast_node_name(arena, generic), "T")
    let bound: Int = ast_node_child_at(arena, generic, 0)
    failures = failures + same(ast_node_text(arena, ast_node_child_at(arena, bound, 0)), "Sized")
    let predicate: Int = ast_node_child_at(arena, item, 3)
    failures = failures + same(ast_node_kind_name(arena, predicate), "WherePredicate")
    failures = failures + check(ast_node_start(arena, predicate) == 34)
    failures = failures + check(ast_node_end(arena, predicate) == 35)
    failures = failures + check(ast_node_child_count(arena, predicate) == 2)
    let predicate_bound: Int = ast_node_child_at(arena, ast_node_child_at(arena, predicate, 0), 0)
    failures = failures + same(ast_node_text(arena, ast_node_child_at(arena, predicate_bound, 0)), "T")
    let method: Int = ast_node_child_at(arena, item, 4)
    failures = failures + same(ast_node_name(arena, method), "f")
    failures = failures + check(ast_node_has_flag(arena, method, ast_flag_public()))
    let param: Int = ast_node_child_at(arena, method, 0)
    failures = failures + check(ast_node_detail(arena, param) == 2)
    failures = failures + check(ast_node_start(arena, param) == 53)
    failures = failures + check(ast_node_end(arena, param) == 61)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_extend_item() -> Int {
    let state: *mut U8 = parse_text("extend Foo { fn get(&self) -> Int { 1 } }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 11)
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Extend")
    failures = failures + check(ast_node_start(arena, item) == 0)
    failures = failures + check(ast_node_end(arena, item) == 41)
    failures = failures + check(ast_node_child_count(arena, item) == 2)
    failures = failures + same(ast_node_child_label(arena, item, 0), "target")
    failures = failures + same(ast_node_child_label(arena, item, 1), "method.0")
    let method: Int = ast_node_child_at(arena, item, 1)
    failures = failures + same(ast_node_name(arena, method), "get")
    let param: Int = ast_node_child_at(arena, method, 0)
    failures = failures + same(ast_node_kind_name(arena, param), "ParamReceiver")
    failures = failures + check(ast_node_detail(arena, param) == 5)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_receiver_forms() -> Int {
    // The five Rust receiver kinds: self / var self / move self / &self / &mut self.
    let state: *mut U8 = parse_text("impl Foo { fn a(self) {} fn b(var self) {} fn c(move self) {} fn d(&self) {} fn e(&mut self) {} }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 19)
    let item: Int = parse_item_at(state, 0)
    failures = failures + check(ast_node_child_count(arena, item) == 6)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, ast_node_child_at(arena, item, 1), 0)) == 1)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, ast_node_child_at(arena, item, 2), 0)) == 2)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, ast_node_child_at(arena, item, 3), 0)) == 3)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, ast_node_child_at(arena, item, 4), 0)) == 5)
    failures = failures + check(ast_node_detail(arena, ast_node_child_at(arena, ast_node_child_at(arena, item, 5), 0)) == 4)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_extern_forms() -> Int {
    // Mixed extern shapes: ABI function (no body), `extern struct` and
    // `extern enum`. The `ExternBlock` shape itself is a P2a test.
    // The top-level ABI function is a known port/reference deviation: the Rust
    // reference rejects it, the port accepts it (see check_extern_function_item).
    let state: *mut U8 = parse_text("extern \"C\" fn f(); extern struct E { x: Int } extern enum X { A }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 3)
    failures = failures + check(ast_arena_len(arena) == 8)
    let function: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, function), "Function")
    failures = failures + same(ast_node_name(arena, function), "f")
    failures = failures + same(ast_node_text(arena, function), "C")
    failures = failures + check(ast_node_start(arena, function) == 0)
    failures = failures + check(ast_node_end(arena, function) == 17)
    failures = failures + check(ast_node_child_count(arena, function) == 0)
    let structure: Int = parse_item_at(state, 1)
    failures = failures + same(ast_node_kind_name(arena, structure), "Struct")
    failures = failures + same(ast_node_name(arena, structure), "E")
    failures = failures + check(ast_node_start(arena, structure) == 19)
    failures = failures + check(ast_node_end(arena, structure) == 45)
    failures = failures + check(ast_node_has_flag(arena, structure, ast_flag_extern()))
    let enumeration: Int = parse_item_at(state, 2)
    failures = failures + same(ast_node_kind_name(arena, enumeration), "Enum")
    failures = failures + same(ast_node_name(arena, enumeration), "X")
    failures = failures + check(ast_node_end(arena, enumeration) == 65)
    failures = failures + check(ast_node_has_flag(arena, enumeration, ast_flag_extern()))
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_fn_generics() -> Int {
    let state: *mut U8 = parse_text("fn f[T: Copy, U]() {}")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 6)
    let item: Int = parse_item_at(state, 0)
    failures = failures + check(ast_node_child_count(arena, item) == 3)
    failures = failures + same(ast_node_child_label(arena, item, 0), "generic.0")
    failures = failures + same(ast_node_child_label(arena, item, 1), "generic.1")
    failures = failures + same(ast_node_child_label(arena, item, 2), "body")
    let first: Int = ast_node_child_at(arena, item, 0)
    failures = failures + same(ast_node_name(arena, first), "T")
    failures = failures + check(ast_node_start(arena, first) == 5)
    failures = failures + check(ast_node_end(arena, first) == 6)
    failures = failures + check(ast_node_child_count(arena, first) == 1)
    let bound: Int = ast_node_child_at(arena, first, 0)
    failures = failures + same(ast_node_text(arena, ast_node_child_at(arena, bound, 0)), "Copy")
    let second: Int = ast_node_child_at(arena, item, 1)
    failures = failures + same(ast_node_name(arena, second), "U")
    failures = failures + check(ast_node_start(arena, second) == 14)
    failures = failures + check(ast_node_end(arena, second) == 15)
    failures = failures + check(ast_node_child_count(arena, second) == 0)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_field_type_scan() -> Int {
    // Field/local types are token-scanned in P2b: `(Int, Int)`, `[Int; 2]` and
    // `*mut U8` all end at the right `,` so the following fields keep their
    // names and spans; their type nodes are recorded in the arena.
    let state: *mut U8 = parse_text("struct S { a: (Int, Int), b: [Int; 2], c: *mut U8 }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 19)
    let item: Int = parse_item_at(state, 0)
    failures = failures + check(ast_node_child_count(arena, item) == 3)
    failures = failures + same(ast_node_name(arena, ast_node_child_at(arena, item, 0)), "a")
    failures = failures + check(ast_node_start(arena, ast_node_child_at(arena, item, 0)) == 11)
    failures = failures + same(ast_node_name(arena, ast_node_child_at(arena, item, 1)), "b")
    failures = failures + check(ast_node_start(arena, ast_node_child_at(arena, item, 1)) == 26)
    failures = failures + same(ast_node_name(arena, ast_node_child_at(arena, item, 2)), "c")
    failures = failures + check(ast_node_start(arena, ast_node_child_at(arena, item, 2)) == 39)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_param_type_scan() -> Int {
    let state: *mut U8 = parse_text("fn f(a: (Int, Int), b: Int) {}")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 1)
    failures = failures + check(ast_arena_len(arena) == 14)
    let item: Int = parse_item_at(state, 0)
    failures = failures + check(ast_node_child_count(arena, item) == 3)
    failures = failures + same(ast_node_child_label(arena, item, 0), "param.0")
    failures = failures + same(ast_node_child_label(arena, item, 1), "param.1")
    failures = failures + same(ast_node_name(arena, ast_node_child_at(arena, item, 0)), "a")
    failures = failures + same(ast_node_name(arena, ast_node_child_at(arena, item, 1)), "b")
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_p2b_interface_mode() -> Int {
    let state: *mut U8 = parse_interface_text("trait T { fn f(); } fn g();")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    failures = failures + check(ast_arena_len(arena) == 3)
    failures = failures + same(ast_node_kind_name(arena, parse_item_at(state, 0)), "Trait")
    failures = failures + same(ast_node_kind_name(arena, parse_item_at(state, 1)), "Function")
    failures = failures + same(ast_node_name(arena, parse_item_at(state, 1)), "g")
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_p2b_error_recovery() -> Int {
    // Recovery cases: one bounded diagnostic per malformed construct and the
    // next item still parses (no panic, no silent loss of the rest of the file).
    var failures: Int = 0
    let r1: *mut U8 = parse_text("struct S { a: } fn tail() {}")
    let r1_arena: *mut U8 = parse_arena(r1)
    failures = failures + check(parse_ok(r1) == false)
    failures = failures + check(parse_error_count(r1) >= 1)
    failures = failures + check(parse_item_count(r1) == 1)
    failures = failures + same(ast_node_kind_name(r1_arena, parse_item_at(r1, 0)), "Function")
    failures = failures + same(ast_node_name(r1_arena, parse_item_at(r1, 0)), "tail")
    failures = failures + bounded(r1)
    failures = failures + release(r1)
    let r2: *mut U8 = parse_text("impl Foo { bob } fn tail() {}")
    let r2_arena: *mut U8 = parse_arena(r2)
    failures = failures + check(parse_ok(r2) == false)
    failures = failures + check(parse_error_count(r2) >= 1)
    failures = failures + check(parse_item_count(r2) == 2)
    failures = failures + same(ast_node_kind_name(r2_arena, parse_item_at(r2, 0)), "Impl")
    failures = failures + same(ast_node_name(r2_arena, parse_item_at(r2, 1)), "tail")
    failures = failures + bounded(r2)
    failures = failures + release(r2)
    let r3: *mut U8 = parse_text("fn f() where T: { } fn g() {}")
    let r3_arena: *mut U8 = parse_arena(r3)
    failures = failures + check(parse_ok(r3) == false)
    failures = failures + check(parse_error_count(r3) >= 1)
    failures = failures + check(parse_item_count(r3) == 1)
    failures = failures + same(ast_node_name(r3_arena, parse_item_at(r3, 0)), "g")
    failures = failures + bounded(r3)
    failures = failures + release(r3)
    let r4: *mut U8 = parse_text("enum E { 1 } fn t() {}")
    let r4_arena: *mut U8 = parse_arena(r4)
    failures = failures + check(parse_ok(r4) == false)
    failures = failures + check(parse_error_count(r4) >= 1)
    failures = failures + check(parse_item_count(r4) == 1)
    failures = failures + same(ast_node_name(r4_arena, parse_item_at(r4, 0)), "t")
    failures = failures + bounded(r4)
    failures = failures + release(r4)
    let r5: *mut U8 = parse_text("trait T { fn (); } fn g() {}")
    let r5_arena: *mut U8 = parse_arena(r5)
    failures = failures + check(parse_ok(r5) == false)
    failures = failures + check(parse_error_count(r5) >= 1)
    failures = failures + check(parse_item_count(r5) == 1)
    failures = failures + same(ast_node_name(r5_arena, parse_item_at(r5, 0)), "g")
    failures = failures + bounded(r5)
    failures = failures + release(r5)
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

fn check_bodyless_fn_span() -> Int {
    // A body-less declaration (trait method, extern-block member) ends at its
    // last signature token: the optional trailing `;` is outside the span.
    let state: *mut U8 = parse_text("trait T { fn a(); fn b() -> Int; }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_error_count(state) == 0)
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Trait")
    failures = failures + check(ast_node_child_count(arena, item) == 2)
    let first: Int = ast_node_child_at(arena, item, 0)
    failures = failures + same(ast_node_name(arena, first), "a")
    failures = failures + check(ast_node_start(arena, first) == 10)
    failures = failures + check(ast_node_end(arena, first) == 16)
    failures = failures + check(ast_node_child_count(arena, first) == 0)
    let second: Int = ast_node_child_at(arena, item, 1)
    failures = failures + same(ast_node_name(arena, second), "b")
    failures = failures + check(ast_node_start(arena, second) == 18)
    failures = failures + check(ast_node_end(arena, second) == 31)
    failures = failures + bounded(state)
    failures = failures + release(state)
    // An extern-block member is the same rule with a forbidden body.
    let block_state: *mut U8 = parse_text("extern \"C\" { fn c(); }")
    let block_arena: *mut U8 = parse_arena(block_state)
    failures = failures + check(parse_ok(block_state))
    let block: Int = parse_item_at(block_state, 0)
    failures = failures + same(ast_node_kind_name(block_arena, block), "ExternBlock")
    failures = failures + check(ast_node_child_count(block_arena, block) == 1)
    failures = failures + same(ast_node_child_label(block_arena, block, 0), "function.0")
    let member: Int = ast_node_child_at(block_arena, block, 0)
    failures = failures + check(ast_node_start(block_arena, member) == 13)
    failures = failures + check(ast_node_end(block_arena, member) == 19)
    failures = failures + bounded(block_state)
    failures = failures + release(block_state)
    // An interface declaration has no `;` at all (`stdlib/*.qi`): the span
    // still ends at the last type token.
    let iface_state: *mut U8 = parse_interface_text("pub fn f() -> Int")
    let iface_arena: *mut U8 = parse_arena(iface_state)
    failures = failures + check(parse_ok(iface_state))
    let iface_item: Int = parse_item_at(iface_state, 0)
    failures = failures + same(ast_node_kind_name(iface_arena, iface_item), "Function")
    failures = failures + check(ast_node_start(iface_arena, iface_item) == 0)
    failures = failures + check(ast_node_end(iface_arena, iface_item) == 17)
    failures = failures + bounded(iface_state)
    failures = failures + release(iface_state)
    return failures
}

fn check_defer_statement_span() -> Int {
    // `defer expr;` is a statement, never a tail expression: the reference
    // eats an optional `;` after the expression, so the span includes the `;`
    // when present and ends at the expression otherwise.
    let state: *mut U8 = parse_text("fn a() { defer f(); defer g() }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_error_count(state) == 0)
    let item: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, item), "Function")
    failures = failures + same(ast_node_child_label(arena, item, 0), "body")
    let body: Int = ast_node_child_at(arena, item, 0)
    failures = failures + check(ast_node_child_count(arena, body) == 2)
    let first: Int = ast_node_child_at(arena, body, 0)
    failures = failures + same(ast_node_child_label(arena, body, 0), "stmt.0")
    failures = failures + same(ast_node_kind_name(arena, first), "StmtDefer")
    failures = failures + check(ast_node_start(arena, first) == 9)
    failures = failures + check(ast_node_end(arena, first) == 19)
    failures = failures + check(ast_node_child_count(arena, first) == 1)
    failures = failures + same(ast_node_child_label(arena, first, 0), "expr")
    let second: Int = ast_node_child_at(arena, body, 1)
    failures = failures + same(ast_node_child_label(arena, body, 1), "stmt.1")
    failures = failures + same(ast_node_kind_name(arena, second), "StmtDefer")
    failures = failures + check(ast_node_start(arena, second) == 20)
    failures = failures + check(ast_node_end(arena, second) == 29)
    failures = failures + bounded(state)
    failures = failures + release(state)
    return failures
}

fn check_interface_type_extern() -> Int {
    // In interface mode the reference marks every struct/enum declaration
    // `extern`: an interface artifact is what another package sees.
    let state: *mut U8 = parse_interface_text("struct S { x: Int } enum E { A }")
    let arena: *mut U8 = parse_arena(state)
    var failures: Int = check(parse_ok(state))
    failures = failures + check(parse_item_count(state) == 2)
    let structure: Int = parse_item_at(state, 0)
    failures = failures + same(ast_node_kind_name(arena, structure), "Struct")
    failures = failures + check(ast_node_has_flag(arena, structure, ast_flag_extern()))
    let enumeration: Int = parse_item_at(state, 1)
    failures = failures + same(ast_node_kind_name(arena, enumeration), "Enum")
    failures = failures + check(ast_node_has_flag(arena, enumeration, ast_flag_extern()))
    failures = failures + bounded(state)
    failures = failures + release(state)
    // Source mode keeps the declaration as written (no implied `extern`).
    let source_state: *mut U8 = parse_text("struct S { x: Int } enum E { A }")
    let source_arena: *mut U8 = parse_arena(source_state)
    failures = failures + check(parse_ok(source_state))
    failures = failures + check(ast_node_has_flag(source_arena, parse_item_at(source_state, 0), ast_flag_extern()) == false)
    failures = failures + check(ast_node_has_flag(source_arena, parse_item_at(source_state, 1), ast_flag_extern()) == false)
    failures = failures + bounded(source_state)
    failures = failures + release(source_state)
    return failures
}

fn check_path_diagnostic_text() -> Int {
    // A path segment that is not an identifier reports the reference wording
    // verbatim: `expected identifier path segment`, with no `, found ...`.
    let state: *mut U8 = parse_text("fn f() { let = 1; }")
    var failures: Int = check(parse_ok(state) == false)
    failures = failures + check(parse_error_count(state) >= 1)
    failures = failures + same(parse_error_message(state, 0), "expected identifier path segment")
    failures = failures + bounded(state)
    failures = failures + release(state)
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
    failures = failures + check_item_kinds_built()
    failures = failures + check_global_decls()
    failures = failures + check_type_aliases()
    failures = failures + check_extern_block()
    failures = failures + check_extern_function_item()
    failures = failures + check_p2a_interface_mode()
    failures = failures + check_p2a_error_recovery()
    failures = failures + check_impl_resumes()
    failures = failures + check_struct_item()
    failures = failures + check_struct_modifiers()
    failures = failures + check_enum_item()
    failures = failures + check_trait_item()
    failures = failures + check_impl_item()
    failures = failures + check_impl_header()
    failures = failures + check_extend_item()
    failures = failures + check_receiver_forms()
    failures = failures + check_extern_forms()
    failures = failures + check_fn_generics()
    failures = failures + check_field_type_scan()
    failures = failures + check_param_type_scan()
    failures = failures + check_p2b_interface_mode()
    failures = failures + check_p2b_error_recovery()
    failures = failures + check_error_cap()
    failures = failures + check_mark_reset()
    failures = failures + check_invalid_handle()
    failures = failures + check_bodyless_fn_span()
    failures = failures + check_defer_statement_span()
    failures = failures + check_interface_type_extern()
    failures = failures + check_path_diagnostic_text()
    return failures
}
