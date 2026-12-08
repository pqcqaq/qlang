// Self check for the H1b lowering invariants (`src/lower.ql`) and the HIR
// record invariants (`src/hir_dump.ql`), expressed against the frozen arena
// API that `src/lib.ql` already re-exports.
//
// `ql test` runs this file with the package root as the working directory and
// maps a non-zero exit code to a failure; the code is the number of failed
// assertions.
//
// Scope note (H1b -> H2w): `src/lib.ql` does not wrap `lower_module` /
// `hir_records` yet, so this file cannot call the lowering or the dump
// end to end. Instead it pins the invariants the two new files rely on and
// must preserve, using only package-root `hir_*` wrappers:
//
//   * post-order ids: a child is allocated before its parent, so for every
//     parent slot holding a child id, `parent > child` (this is what
//     `Lower.entry` guarantees by lowering children first);
//   * span pass-through: `entry_new(..., start, end)` keeps the exact byte
//     span, and parent spans cover their children (`start <= child.start`,
//     `child.end <= end`);
//   * payload addressing: fixed-width payload slots round trip through
//     `entry_payload`, the shared pool carries id runs (`pool_append`), and
//     inline records carry contiguous bases (`inline_new`);
//   * diagnostics: `module_add_diag` appends ordered `(kind, start, end)`
//     triples, i.e. the records `hir_dump` renders as `DIAG` lines;
//   * module wiring: items/uses runs and `module_ok`.
//
// TODO(H2w): once `lower_module` and `hir_records` are exported at the package
// root, replace the hand-built arenas below with a `lower_module(parser)` per
// fixture plus expected `NODE`/`DIAG` blocks transcribed from the oracle
// (`crates/ql-frontend-oracle/src/dump.rs`, `hir_stage`).

use selfhost.frontend.{hir_arena_block, hir_arena_expr, hir_arena_item, hir_arena_local}
use selfhost.frontend.{hir_arena_none, hir_arena_pattern, hir_arena_stmt}
use selfhost.frontend.{hir_arena_type, hir_arena_width}
use selfhost.frontend.{hir_entry_add, hir_entry_add_flag, hir_entry_end, hir_entry_flags}
use selfhost.frontend.{hir_entry_get, hir_entry_has_flag, hir_entry_kind, hir_entry_len}
use selfhost.frontend.{hir_entry_new, hir_entry_payload, hir_entry_set}
use selfhost.frontend.{hir_entry_set_flags, hir_entry_set_span, hir_entry_start, hir_entry_valid}
use selfhost.frontend.{hir_inline_get, hir_inline_new, hir_inline_set}
use selfhost.frontend.{hir_module_add_diag, hir_module_add_item, hir_module_add_use}
use selfhost.frontend.{hir_module_diag_count, hir_module_diag_end, hir_module_diag_first}
use selfhost.frontend.{hir_module_diag_kind, hir_module_diag_start, hir_module_free}
use selfhost.frontend.{hir_module_item_at, hir_module_items_count, hir_module_items_first}
use selfhost.frontend.{hir_module_new, hir_module_ok, hir_module_package}
use selfhost.frontend.{hir_module_set_package, hir_module_use_at, hir_module_uses_count}
use selfhost.frontend.{hir_module_uses_first}
use selfhost.frontend.{hir_pool_append, hir_pool_get, hir_pool_len, hir_pool_set}
use selfhost.frontend.{hir_string_copy, hir_string_intern, hir_string_len}
use selfhost.frontend.{hir_diag_or_pattern_binding_mismatch, hir_diag_or_pattern_top_level}
use selfhost.frontend.{hir_diag_range_pattern_top_level, hir_diag_width}
use std.io.free_string as free_string
use std.string.String.{view}
use std.option.Option as Option
use std.out.print_line_int

/// `Expr` slots used by the fixture (mirrors `src/hir.ql` docs).
fn expr_slot_name() -> Int {
    return 0
}

fn expr_slot_left() -> Int {
    return 8
}

fn expr_slot_list_first() -> Int {
    return 5
}

fn expr_slot_list_count() -> Int {
    return 6
}

fn expr_slot_op() -> Int {
    return 3
}

/// `Stmt::Let` / `Pattern::Binding` slots used by the fixture.
fn stmt_slot_pattern() -> Int {
    return 0
}

fn pattern_slot_local() -> Int {
    return 0
}

/// `Local` slots used by the fixture.
fn local_slot_name() -> Int {
    return 0
}

fn local_slot_ty() -> Int {
    return 1
}

/// `Item::Function` slots used by the fixture.
fn item_slot_body() -> Int {
    return 11
}

fn item_slot_param_first() -> Int {
    return 6
}

fn item_slot_param_count() -> Int {
    return 7
}

static CHECK_CALLS: Int = 0

fn check(condition: Bool) -> Int {
    CHECK_CALLS = CHECK_CALLS + 1
    if condition {
        return 0
    }
    let printed: Option[Int] = print_line_int(CHECK_CALLS)
    return 1
}

/// Build the arena a lowered `fn f(): Int { return 1 + x }` publishes: the
/// children land first (name, literals, patterns), the parents last, and the
/// spans are copied from the AST without adjustment.
///
/// Returns the module handle; the failure count lands in `failures`.
fn build_fixture() -> *mut U8 {
    let hir: *mut U8 = hir_module_new()
    let empty: *mut U8 = none
    if hir == empty {
        return hir
    }

    // `Expr::Name("x")`, span 9..10.
    let name_text: Int = hir_string_intern(hir, view("x"))
    let operand: Int = hir_entry_new(hir, hir_arena_expr(), 1, 9, 10)
    hir_entry_set(hir, hir_arena_expr(), operand, expr_slot_name(), name_text)

    // `Expr::Integer("1")`, span 5..6.
    let one_text: Int = hir_string_intern(hir, view("1"))
    let left: Int = hir_entry_new(hir, hir_arena_expr(), 2, 5, 6)
    hir_entry_set(hir, hir_arena_expr(), left, expr_slot_name(), one_text)

    // `Expr::Binary`, span 5..10; the right operand is a one element id run.
    let right_first: Int = hir_pool_append(hir, operand)
    let binary: Int = hir_entry_new(hir, hir_arena_expr(), 20, 5, 10)
    hir_entry_set(hir, hir_arena_expr(), binary, expr_slot_name(), 0 - 1)
    hir_entry_set(hir, hir_arena_expr(), binary, expr_slot_op(), 4)
    hir_entry_set(hir, hir_arena_expr(), binary, expr_slot_left(), left)
    hir_entry_set(hir, hir_arena_expr(), binary, expr_slot_list_first(), right_first)
    hir_entry_set(hir, hir_arena_expr(), binary, expr_slot_list_count(), 1)

    // `Pattern::Binding` for `x`, span 9..10, binding a local allocated first.
    let pattern_entry: Int = hir_entry_new(hir, hir_arena_pattern(), 1, 9, 10)
    let local: Int = hir_entry_new(hir, hir_arena_local(), 0, 9, 10)
    hir_entry_set(hir, hir_arena_pattern(), pattern_entry, pattern_slot_local(), local)
    hir_entry_set(hir, hir_arena_local(), local, local_slot_name(), name_text)
    hir_entry_set(hir, hir_arena_local(), local, local_slot_ty(), 0 - 1)

    // `Stmt::Return`, span 2..10, wrapping the binary expression.
    let ret: Int = hir_entry_new(hir, hir_arena_stmt(), 2, 2, 10)
    hir_entry_set(hir, hir_arena_stmt(), ret, 2, binary)

    // `Item::Function` with an empty block body; span 0..17.
    let body: Int = hir_entry_new(hir, hir_arena_block(), 0, 13, 17)
    hir_entry_set(hir, hir_arena_block(), body, 0, 0 - 1)
    hir_entry_set(hir, hir_arena_block(), body, 1, 0)
    hir_entry_set(hir, hir_arena_block(), body, 2, 0 - 1)
    let item: Int = hir_entry_new(hir, hir_arena_item(), 1, 0, 17)
    hir_entry_set(hir, hir_arena_item(), item, item_slot_body(), body)
    hir_entry_set(hir, hir_arena_item(), item, item_slot_param_first(), 0 - 1)
    hir_entry_set(hir, hir_arena_item(), item, item_slot_param_count(), 0)
    hir_module_add_item(hir, item)

    // Package + one use, so the module-level runs are exercised.
    let package_index: Int = 0
    hir_module_set_package(hir, package_index)
    hir_module_add_use(hir, 0)
    return hir
}

fn check_fixture(hir: *mut U8) -> Int {
    var failures: Int = 0

    // Seven frozen arenas, all actually growable.
    failures = failures + check(hir_arena_item() == 0)
    failures = failures + check(hir_arena_type() == 1)
    failures = failures + check(hir_arena_block() == 2)
    failures = failures + check(hir_arena_stmt() == 3)
    failures = failures + check(hir_arena_pattern() == 4)
    failures = failures + check(hir_arena_expr() == 5)
    failures = failures + check(hir_arena_local() == 6)
    failures = failures + check(hir_arena_none() == 0 - 1)
    failures = failures + check(hir_arena_width(hir_arena_expr()) == 23)
    failures = failures + check(hir_arena_width(hir_arena_item()) == 22)
    failures = failures + check(hir_arena_width(hir_arena_stmt()) == 9)
    failures = failures + check(hir_arena_width(hir_arena_pattern()) == 9)
    failures = failures + check(hir_arena_width(hir_arena_block()) == 3)
    failures = failures + check(hir_arena_width(hir_arena_local()) == 4)
    failures = failures + check(hir_arena_width(hir_arena_type()) == 10)

    // Post-order: children were allocated first, so ids only ever grow and
    // every parent slot points at a strictly smaller id.
    failures = failures + check(hir_entry_len(hir, hir_arena_expr()) == 3)
    failures = failures + check(hir_entry_len(hir, hir_arena_pattern()) == 1)
    failures = failures + check(hir_entry_len(hir, hir_arena_stmt()) == 1)
    failures = failures + check(hir_entry_len(hir, hir_arena_item()) == 1)
    failures = failures + check(hir_entry_len(hir, hir_arena_block()) == 1)
    failures = failures + check(hir_entry_len(hir, hir_arena_local()) == 1)

    let left: Int = hir_entry_payload(hir, hir_arena_expr(), 2, expr_slot_left())
    let binary_kind: Int = hir_entry_kind(hir, hir_arena_expr(), 2)
    failures = failures + check(binary_kind == 20)
    failures = failures + check(left == 1)
    failures = failures + check(left < 2)
    let right_first: Int = hir_entry_payload(hir, hir_arena_expr(), 2, expr_slot_list_first())
    let right_count: Int = hir_entry_payload(hir, hir_arena_expr(), 2, expr_slot_list_count())
    failures = failures + check(right_count == 1)
    failures = failures + check(hir_pool_get(hir, right_first) == 0)
    failures = failures + check(right_first >= 0)
    failures = failures + check(hir_pool_len(hir) >= 1)
    let op: Int = hir_entry_payload(hir, hir_arena_expr(), 2, expr_slot_op())
    failures = failures + check(op == 4)

    // Span pass-through: exact bytes, and the parent covers the children.
    failures = failures + check(hir_entry_start(hir, hir_arena_expr(), 2) == 5)
    failures = failures + check(hir_entry_end(hir, hir_arena_expr(), 2) == 10)
    failures = failures + check(hir_entry_start(hir, hir_arena_expr(), 0) == 9)
    failures = failures + check(hir_entry_end(hir, hir_arena_expr(), 0) == 10)
    failures = failures + check(hir_entry_start(hir, hir_arena_expr(), 1) == 5)
    failures = failures + check(hir_entry_end(hir, hir_arena_expr(), 1) == 6)
    failures = failures + check(hir_entry_start(hir, hir_arena_stmt(), 0) == 2)
    failures = failures + check(hir_entry_end(hir, hir_arena_stmt(), 0) == 10)
    failures = failures + check(hir_entry_start(hir, hir_arena_item(), 0) == 0)
    failures = failures + check(hir_entry_end(hir, hir_arena_item(), 0) == 17)

    // Payload: interned strings, the local binding and flags.
    let name_id: Int = hir_entry_payload(hir, hir_arena_expr(), 0, expr_slot_name())
    failures = failures + check(name_id >= 1)
    failures = failures + check(hir_string_len(hir, name_id) == 1)
    let binding: Int = hir_entry_payload(hir, hir_arena_pattern(), 0, pattern_slot_local())
    failures = failures + check(binding == 0)
    let binding_name: Int = hir_entry_payload(hir, hir_arena_local(), 0, local_slot_name())
    failures = failures + check(binding_name == name_id)
    failures = failures + check(hir_entry_payload(hir, hir_arena_local(), 0, local_slot_ty()) == 0 - 1)
    hir_entry_add_flag(hir, hir_arena_item(), 0, 2)
    failures = failures + check(hir_entry_has_flag(hir, hir_arena_item(), 0, 2))
    failures = failures + check(hir_entry_flags(hir, hir_arena_item(), 0) == 2)
    hir_entry_add(hir, hir_arena_local(), 0, 2, 7)
    failures = failures + check(hir_entry_payload(hir, hir_arena_local(), 0, 2) == 7)

    // Module wiring: package, uses and items runs stay addressable.
    failures = failures + check(hir_module_ok(hir))
    failures = failures + check(hir_module_package(hir) == 0)
    // Module runs are ranges of the shared list pool. `hir_entry_new` reserves
    // a width-sized pool slot per entry (H1w), so the absolute base depends on
    // the fixture size; what has to hold is that the item run is a real pool
    // position holding the item id and that the use run starts right after it.
    failures = failures + check(hir_module_uses_count(hir) == 1)
    failures = failures + check(hir_module_use_at(hir, 0) == 0)
    failures = failures + check(hir_module_items_count(hir) == 1)
    failures = failures + check(hir_module_item_at(hir, 0) == 0)
    failures = failures + check(hir_module_items_first(hir) >= 0)
    failures = failures + check(hir_pool_get(hir, hir_module_items_first(hir)) == 0)
    failures = failures + check(hir_module_uses_first(hir) == hir_module_items_first(hir) + 1)
    let body: Int = hir_entry_payload(hir, hir_arena_item(), 0, item_slot_body())
    failures = failures + check(body == 0)
    failures = failures + check(hir_entry_valid(hir, hir_arena_block(), body))
    return failures
}

/// Inline records carry contiguous bases and a typed width.
fn check_inline_records(hir: *mut U8) -> Int {
    var failures: Int = 0
    let base: Int = hir_inline_new(hir, 3)
    failures = failures + check(base >= 0)
    failures = failures + check(hir_inline_get(hir, base, 0) == 0)
    hir_inline_set(hir, base, 0, 11)
    hir_inline_set(hir, base, 1, 22)
    hir_inline_set(hir, base, 2, 33)
    failures = failures + check(hir_inline_get(hir, base, 0) == 11)
    failures = failures + check(hir_inline_get(hir, base, 1) == 22)
    failures = failures + check(hir_inline_get(hir, base, 2) == 33)
    let append_id: Int = hir_pool_append(hir, 55)
    failures = failures + check(append_id >= 0)
    failures = failures + check(hir_pool_get(hir, append_id) == 55)
    failures = failures + check(hir_pool_set(hir, append_id, 66))
    failures = failures + check(hir_pool_get(hir, append_id) == 66)
    return failures
}

/// Diagnostics are ordered `(kind, start, end)` triples: exactly the `DIAG`
/// records `hir_dump` renders with `E-LOWER-<n>` codes.
fn check_diags(hir: *mut U8) -> Int {
    var failures: Int = 0
    failures = failures + check(hir_module_diag_count(hir) == 0)
    failures = failures + check(hir_module_diag_first(hir) == 0)
    failures = failures + check(hir_diag_width() == 3)
    let first: Int = hir_module_add_diag(hir, hir_diag_or_pattern_top_level(), 4, 7)
    let second: Int = hir_module_add_diag(hir, hir_diag_range_pattern_top_level(), 9, 12)
    let third: Int = hir_module_add_diag(hir, hir_diag_or_pattern_binding_mismatch(), 20, 24)
    failures = failures + check(first == 0)
    failures = failures + check(second == 1)
    failures = failures + check(third == 2)
    failures = failures + check(hir_module_diag_count(hir) == 3)
    failures = failures + check(hir_module_diag_kind(hir, 0) == hir_diag_or_pattern_top_level())
    failures = failures + check(hir_module_diag_start(hir, 0) == 4)
    failures = failures + check(hir_module_diag_end(hir, 0) == 7)
    failures = failures + check(hir_module_diag_kind(hir, 1) == hir_diag_range_pattern_top_level())
    failures = failures + check(hir_module_diag_kind(hir, 2) == hir_diag_or_pattern_binding_mismatch())
    failures = failures + check(hir_module_diag_start(hir, 2) == 20)
    failures = failures + check(hir_module_diag_end(hir, 2) == 24)
    return failures
}

/// Readers keep answering documented defaults for absent / invalid ids, so a
/// dump walker never traps on a `none` (-1) slot.
fn check_ipc_defaults(hir: *mut U8) -> Int {
    var failures: Int = 0
    failures = failures + check(!hir_entry_valid(hir, hir_arena_expr(), 99))
    failures = failures + check(hir_entry_kind(hir, hir_arena_expr(), 99) == 0)
    failures = failures + check(hir_entry_start(hir, hir_arena_expr(), 0 - 1) == 0)
    failures = failures + check(hir_entry_end(hir, hir_arena_expr(), 0 - 1) == 0)
    failures = failures + check(hir_entry_payload(hir, hir_arena_expr(), 0 - 1, 0) == 0)
    failures = failures + check(hir_inline_get(hir, 0 - 1, 0) == 0 - 1)
    failures = failures + check(hir_string_len(hir, 0) == 0)
    let copied: String = hir_string_copy(hir, 0 - 1)
    failures = failures + check(hir_string_len(hir, 0 - 1) == 0)
    let freed: Int = free_string(copied)
    failures = failures + check(freed == 0)
    return failures
}

/// `entry_set_span` rewrites only the span, keeping kind and payload intact.
fn check_span_rewrite(hir: *mut U8) -> Int {
    let id: Int = hir_entry_new(hir, hir_arena_type(), 3, 1, 2)
    let kind_before: Int = hir_entry_kind(hir, hir_arena_type(), id)
    let ok: Bool = hir_entry_set_span(hir, hir_arena_type(), id, 30, 31)
    var failures: Int = check(ok)
    failures = failures + check(kind_before == 3)
    failures = failures + check(hir_entry_kind(hir, hir_arena_type(), id) == 3)
    failures = failures + check(hir_entry_start(hir, hir_arena_type(), id) == 30)
    failures = failures + check(hir_entry_end(hir, hir_arena_type(), id) == 31)
    let set_flags: Bool = hir_entry_set_flags(hir, hir_arena_type(), id, 9)
    failures = failures + check(set_flags)
    failures = failures + check(hir_entry_flags(hir, hir_arena_type(), id) == 9)
    let direct: Bool = hir_entry_set(hir, hir_arena_type(), id, 7, 31)
    failures = failures + check(direct)
    failures = failures + check(hir_entry_payload(hir, hir_arena_type(), id, 7) == 31)
    let via_base: Int = hir_entry_get(hir, hir_arena_type(), id, 0)
    failures = failures + check(via_base >= 0)
    return failures
}

fn main() -> Int {
    var failures: Int = 0
    let empty: *mut U8 = none

    let hir: *mut U8 = build_fixture()
    if hir == empty {
        return 1
    }
    failures = failures + check_fixture(hir)
    failures = failures + check_inline_records(hir)
    failures = failures + check_diags(hir)
    failures = failures + check_ipc_defaults(hir)
    failures = failures + check_span_rewrite(hir)

    let freed: Int = hir_module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}
