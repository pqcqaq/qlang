// Self check for the DP3 HIR arena (`src/hir.ql`).
//
// `ql test` runs this file with the package root as the working directory and
// turns a non-zero exit code into a failure; the code is the number of failed
// assertions, so `ok` means every arena operation behaved as frozen.
//
// The checks pin the seven arena tags and widths, the Module-level runs
// (package/uses/items/diagnostics), entry growth, field round trips (span,
// flags), payload slot addressing and growth, the shared scalar pool, string
// interning (id 0 is `""`), the raw inline-record API, and the typed inline
// constructors. Every reader's invalid-id arm must answer a documented
// default instead of trapping.
//
// Qlang has no cross-package `pub const`, so every constant the tests need is
// read through the package functions (`hir_arena_item()` -> `0`, ...). The
// imports name `selfhost.frontend.hir` members directly because `src/lib.ql`
// re-exports the HIR surface at the package root only in a later slice.

use std.io.free_string as free_string
use std.string.String.{view}
use std.string.StringView as StringView
use std.string.StringView.{order}

use selfhost.frontend.hir.hir_arena_block as arena_block
use selfhost.frontend.hir.hir_arena_expr as arena_expr
use selfhost.frontend.hir.hir_arena_item as arena_item
use selfhost.frontend.hir.hir_arena_local as arena_local
use selfhost.frontend.hir.hir_arena_name as arena_name
use selfhost.frontend.hir.hir_arena_none as arena_none
use selfhost.frontend.hir.hir_arena_pattern as arena_pattern
use selfhost.frontend.hir.hir_arena_stmt as arena_stmt
use selfhost.frontend.hir.hir_arena_type as arena_type
use selfhost.frontend.hir.hir_arena_width as arena_width
use selfhost.frontend.hir.hir_arm_new as arm_new
use selfhost.frontend.hir.hir_arm_slot_body as arm_slot_body
use selfhost.frontend.hir.hir_arm_slot_guard as arm_slot_guard
use selfhost.frontend.hir.hir_call_arg_named as call_arg_named
use selfhost.frontend.hir.hir_call_arg_new as call_arg_new
use selfhost.frontend.hir.hir_call_arg_positional as call_arg_positional
use selfhost.frontend.hir.hir_call_arg_slot_kind as call_arg_slot_kind
use selfhost.frontend.hir.hir_call_arg_slot_value as call_arg_slot_value
use selfhost.frontend.hir.hir_diag_or_pattern_top_level as diag_or_pattern_top_level
use selfhost.frontend.hir.hir_diag_range_pattern_top_level as diag_range_pattern_top_level
use selfhost.frontend.hir.hir_entry_add as entry_add
use selfhost.frontend.hir.hir_entry_add_flag as entry_add_flag
use selfhost.frontend.hir.hir_entry_end as entry_end
use selfhost.frontend.hir.hir_entry_flags as entry_flags
use selfhost.frontend.hir.hir_entry_get as entry_get
use selfhost.frontend.hir.hir_entry_has_flag as entry_has_flag
use selfhost.frontend.hir.hir_entry_kind as entry_kind
use selfhost.frontend.hir.hir_entry_len as entry_len
use selfhost.frontend.hir.hir_entry_new as entry_new
use selfhost.frontend.hir.hir_entry_payload as entry_payload
use selfhost.frontend.hir.hir_entry_set as entry_set
use selfhost.frontend.hir.hir_entry_set_flags as entry_set_flags
use selfhost.frontend.hir.hir_entry_set_span as entry_set_span
use selfhost.frontend.hir.hir_entry_start as entry_start
use selfhost.frontend.hir.hir_entry_valid as entry_valid
use selfhost.frontend.hir.hir_field_new as field_new
use selfhost.frontend.hir.hir_field_slot_default as field_slot_default
use selfhost.frontend.hir.hir_field_slot_flags as field_slot_flags
use selfhost.frontend.hir.hir_flag_async as flag_async
use selfhost.frontend.hir.hir_flag_public as flag_public
use selfhost.frontend.hir.hir_flag_shorthand as flag_shorthand
use selfhost.frontend.hir.hir_generic_new as generic_new
use selfhost.frontend.hir.hir_generic_slot_bound_count as generic_slot_bound_count
use selfhost.frontend.hir.hir_generic_slot_name as generic_slot_name
use selfhost.frontend.hir.hir_generic_slot_name_end as generic_slot_name_end
use selfhost.frontend.hir.hir_generic_slot_name_start as generic_slot_name_start
use selfhost.frontend.hir.hir_inline_get as inline_get
use selfhost.frontend.hir.hir_inline_new as inline_new
use selfhost.frontend.hir.hir_inline_set as inline_set
use selfhost.frontend.hir.hir_intern as intern
use selfhost.frontend.hir.hir_litfield_new as litfield_new
use selfhost.frontend.hir.hir_litfield_slot_value as litfield_slot_value
use selfhost.frontend.hir.hir_module_add_diag as module_add_diag
use selfhost.frontend.hir.hir_module_add_item as module_add_item
use selfhost.frontend.hir.hir_module_add_use as module_add_use
use selfhost.frontend.hir.hir_module_diag_count as module_diag_count
use selfhost.frontend.hir.hir_module_diag_end as module_diag_end
use selfhost.frontend.hir.hir_module_diag_first as module_diag_first
use selfhost.frontend.hir.hir_module_diag_kind as module_diag_kind
use selfhost.frontend.hir.hir_module_diag_start as module_diag_start
use selfhost.frontend.hir.hir_module_free as module_free
use selfhost.frontend.hir.hir_module_items_count as module_items_count
use selfhost.frontend.hir.hir_module_items_first as module_items_first
use selfhost.frontend.hir.hir_module_new as module_new
use selfhost.frontend.hir.hir_module_ok as module_ok
use selfhost.frontend.hir.hir_module_package as module_package
use selfhost.frontend.hir.hir_module_set_diags as module_set_diags
use selfhost.frontend.hir.hir_module_set_items as module_set_items
use selfhost.frontend.hir.hir_module_set_package as module_set_package
use selfhost.frontend.hir.hir_module_set_uses as module_set_uses
use selfhost.frontend.hir.hir_module_use_at as module_use_at
use selfhost.frontend.hir.hir_module_uses_count as module_uses_count
use selfhost.frontend.hir.hir_module_uses_first as module_uses_first
use selfhost.frontend.hir.hir_param_kind_receiver as param_kind_receiver
use selfhost.frontend.hir.hir_param_kind_regular as param_kind_regular
use selfhost.frontend.hir.hir_param_new as param_new
use selfhost.frontend.hir.hir_param_slot_default as param_slot_default
use selfhost.frontend.hir.hir_param_slot_end as param_slot_end
use selfhost.frontend.hir.hir_param_slot_kind as param_slot_kind
use selfhost.frontend.hir.hir_param_slot_name as param_slot_name
use selfhost.frontend.hir.hir_param_slot_start as param_slot_start
use selfhost.frontend.hir.hir_param_slot_ty as param_slot_ty
use selfhost.frontend.hir.hir_patfield_new as patfield_new
use selfhost.frontend.hir.hir_patfield_slot_pattern as patfield_slot_pattern
use selfhost.frontend.hir.hir_pool_append as pool_append
use selfhost.frontend.hir.hir_pool_get as pool_get
use selfhost.frontend.hir.hir_pool_len as pool_len
use selfhost.frontend.hir.hir_pool_set as pool_set
use selfhost.frontend.hir.hir_string_copy as string_copy
use selfhost.frontend.hir.hir_string_len as string_len
use selfhost.frontend.hir.hir_string_view as string_view
use selfhost.frontend.hir.hir_variant_new as variant_new
use selfhost.frontend.hir.hir_variant_shape_struct as variant_shape_struct
use selfhost.frontend.hir.hir_variant_slot_name as variant_slot_name
use selfhost.frontend.hir.hir_variant_slot_shape as variant_slot_shape
use selfhost.frontend.hir.hir_where_new as where_new
use selfhost.frontend.hir.hir_where_slot_target as where_slot_target

fn check(condition: Bool) -> Int {
    if condition {
        return 0
    }
    return 1
}

fn same(actual: String, expected: String) -> Int {
    let equal: Bool = actual == expected
    let freed_actual: Int = free_string(actual)
    let freed_expected: Int = free_string(expected)
    return check(equal)
}

fn check_arena_tags() -> Int {
    var failures: Int = 0
    failures = failures + check(arena_item() == 0)
    failures = failures + check(arena_type() == 1)
    failures = failures + check(arena_block() == 2)
    failures = failures + check(arena_stmt() == 3)
    failures = failures + check(arena_pattern() == 4)
    failures = failures + check(arena_expr() == 5)
    failures = failures + check(arena_local() == 6)
    failures = failures + check(arena_none() == 0 - 1)
    failures = failures + same(arena_name(arena_item()), "item")
    failures = failures + same(arena_name(arena_type()), "type")
    failures = failures + same(arena_name(arena_block()), "block")
    failures = failures + same(arena_name(arena_stmt()), "stmt")
    failures = failures + same(arena_name(arena_pattern()), "pattern")
    failures = failures + same(arena_name(arena_expr()), "expr")
    failures = failures + same(arena_name(arena_local()), "local")
    failures = failures + same(arena_name(arena_none()), "")
    failures = failures + check(arena_width(arena_item()) == 22)
    failures = failures + check(arena_width(arena_type()) == 10)
    failures = failures + check(arena_width(arena_block()) == 3)
    failures = failures + check(arena_width(arena_stmt()) == 9)
    failures = failures + check(arena_width(arena_pattern()) == 9)
    failures = failures + check(arena_width(arena_expr()) == 23)
    failures = failures + check(arena_width(arena_local()) == 4)
    failures = failures + check(arena_width(7) == 0 - 1)
    failures = failures + check(arena_width(arena_none()) == 0 - 1)
    return failures
}

fn check_module_fields() -> Int {
    var failures: Int = 0
    let hir: *mut U8 = module_new()
    failures = failures + check(module_ok(hir))
    failures = failures + check(module_package(hir) == 0 - 1)
    failures = failures + check(module_set_package(hir, 7))
    failures = failures + check(module_package(hir) == 7)
    failures = failures + check(module_uses_count(hir) == 0)
    failures = failures + check(module_uses_first(hir) == 0)
    failures = failures + check(module_items_count(hir) == 0)
    failures = failures + check(module_diag_count(hir) == 0)
    let use0: Int = module_add_use(hir, 1)
    let use1: Int = module_add_use(hir, 2)
    failures = failures + check(use0 == 0)
    failures = failures + check(use1 == 1)
    failures = failures + check(module_uses_count(hir) == 2)
    failures = failures + check(module_use_at(hir, 0) == 1)
    failures = failures + check(module_use_at(hir, 1) == 2)
    failures = failures + check(module_use_at(hir, 2) == 0 - 1)
    failures = failures + check(module_set_uses(hir, 0, 1))
    failures = failures + check(module_uses_count(hir) == 1)
    failures = failures + check(module_set_uses(hir, 0, 99) == false)
    let item0: Int = module_add_item(hir, 11)
    let item1: Int = module_add_item(hir, 12)
    failures = failures + check(item0 == 2)
    failures = failures + check(item1 == 3)
    failures = failures + check(module_items_first(hir) == 2)
    failures = failures + check(module_items_count(hir) == 2)
    failures = failures + check(module_set_items(hir, 2, 1))
    failures = failures + check(module_items_count(hir) == 1)
    failures = failures + check(module_set_items(hir, 2, 99) == false)
    let diag0: Int = module_add_diag(hir, diag_or_pattern_top_level(), 3, 9)
    let diag1: Int = module_add_diag(hir, diag_range_pattern_top_level(), 4, 6)
    failures = failures + check(diag0 == 0)
    failures = failures + check(diag1 == 1)
    failures = failures + check(module_diag_count(hir) == 2)
    failures = failures + check(module_diag_first(hir) == 4)
    failures = failures + check(module_diag_kind(hir, 0) == 1)
    failures = failures + check(module_diag_start(hir, 0) == 3)
    failures = failures + check(module_diag_end(hir, 0) == 9)
    failures = failures + check(module_diag_kind(hir, 1) == 2)
    failures = failures + check(module_diag_kind(hir, 9) == 0)
    failures = failures + check(module_diag_start(hir, 9) == 0)
    failures = failures + check(module_set_diags(hir, 0, 2))
    failures = failures + check(module_set_diags(hir, 0, 99) == false)
    let freed: Int = module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}

fn check_entry_growth() -> Int {
    var failures: Int = 0
    let hir: *mut U8 = module_new()
    failures = failures + check(entry_len(hir, arena_item()) == 0)
    failures = failures + check(entry_valid(hir, arena_item(), 0) == false)
    failures = failures + check(entry_valid(hir, arena_none(), 0) == false)
    let first: Int = entry_new(hir, arena_item(), 1, 0, 4)
    let second: Int = entry_new(hir, arena_item(), 2, 5, 9)
    failures = failures + check(first == 0)
    failures = failures + check(second == 1)
    failures = failures + check(entry_len(hir, arena_item()) == 2)
    failures = failures + check(entry_valid(hir, arena_item(), 0))
    failures = failures + check(entry_valid(hir, arena_item(), 1))
    failures = failures + check(entry_valid(hir, arena_item(), 2) == false)
    failures = failures + check(entry_valid(hir, arena_item(), 0 - 1) == false)
    failures = failures + check(entry_kind(hir, arena_item(), first) == 1)
    failures = failures + check(entry_kind(hir, arena_item(), second) == 2)
    failures = failures + check(entry_start(hir, arena_item(), second) == 5)
    failures = failures + check(entry_end(hir, arena_item(), second) == 9)
    let expr0: Int = entry_new(hir, arena_expr(), 3, 10, 20)
    failures = failures + check(expr0 == 0)
    failures = failures + check(entry_len(hir, arena_expr()) == 1)
    failures = failures + check(entry_len(hir, arena_item()) == 2)
    failures = failures + check(entry_new(hir, arena_none(), 0, 0, 0) == 0 - 1)
    failures = failures + check(entry_new(hir, 7, 0, 0, 0) == 0 - 1)
    let freed: Int = module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}

fn check_entry_fields() -> Int {
    var failures: Int = 0
    let hir: *mut U8 = module_new()
    let id: Int = entry_new(hir, arena_stmt(), 2, 4, 8)
    failures = failures + check(entry_flags(hir, arena_stmt(), id) == 0)
    failures = failures + check(entry_set_span(hir, arena_stmt(), id, 1, 9))
    failures = failures + check(entry_start(hir, arena_stmt(), id) == 1)
    failures = failures + check(entry_end(hir, arena_stmt(), id) == 9)
    failures = failures + check(entry_set_span(hir, arena_stmt(), id, 9, 1) == false)
    failures = failures + check(entry_set_span(hir, arena_stmt(), id, 0 - 1, 4) == false)
    failures = failures + check(entry_set_flags(hir, arena_stmt(), id, flag_public()))
    failures = failures + check(entry_has_flag(hir, arena_stmt(), id, flag_public()))
    failures = failures + check(entry_has_flag(hir, arena_stmt(), id, flag_async()) == false)
    failures = failures + check(entry_add_flag(hir, arena_stmt(), id, flag_async()))
    failures = failures + check(entry_flags(hir, arena_stmt(), id) == 3)
    failures = failures + check(entry_has_flag(hir, arena_stmt(), id, flag_async()))
    failures = failures + check(entry_set_flags(hir, arena_stmt(), id, 0))
    failures = failures + check(entry_flags(hir, arena_stmt(), id) == 0)
    failures = failures + check(entry_kind(hir, arena_stmt(), 99) == 0)
    failures = failures + check(entry_start(hir, arena_stmt(), 99) == 0)
    failures = failures + check(entry_end(hir, arena_stmt(), 99) == 0)
    failures = failures + check(entry_flags(hir, arena_stmt(), 99) == 0)
    failures = failures + check(entry_set_span(hir, arena_stmt(), 99, 0, 1) == false)
    failures = failures + check(entry_set_flags(hir, arena_stmt(), 99, 0) == false)
    failures = failures + check(entry_add_flag(hir, arena_stmt(), 99, flag_public()) == false)
    failures = failures + check(entry_has_flag(hir, arena_stmt(), 99, flag_public()) == false)
    let freed: Int = module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}

fn check_payload_slots() -> Int {
    var failures: Int = 0
    let hir: *mut U8 = module_new()
    let id: Int = entry_new(hir, arena_item(), 1, 0, 0)
    failures = failures + check(pool_len(hir) == arena_width(arena_item()))
    failures = failures + check(entry_payload(hir, arena_item(), id, 0) == 0)
    failures = failures + check(entry_get(hir, arena_item(), id, 0) == 0)
    failures = failures + check(entry_set(hir, arena_item(), id, 0, 42))
    failures = failures + check(entry_payload(hir, arena_item(), id, 0) == 42)
    failures = failures + check(entry_add(hir, arena_item(), id, 0, 8))
    failures = failures + check(entry_payload(hir, arena_item(), id, 0) == 50)
    failures = failures + check(entry_set(hir, arena_item(), id, 21, 7))
    failures = failures + check(entry_payload(hir, arena_item(), id, 21) == 7)
    failures = failures + check(entry_set(hir, arena_item(), id, 22, 7) == false)
    failures = failures + check(entry_set(hir, arena_item(), id, 0 - 1, 7) == false)
    failures = failures + check(entry_get(hir, arena_item(), id, 22) == 0 - 1)
    failures = failures + check(entry_get(hir, arena_item(), id, 0 - 1) == 0 - 1)
    failures = failures + check(entry_payload(hir, arena_item(), id, 22) == 0)
    failures = failures + check(entry_get(hir, arena_item(), 99, 0) == 0 - 1)
    failures = failures + check(entry_payload(hir, arena_item(), 99, 0) == 0)
    failures = failures + check(entry_set(hir, arena_item(), 99, 0, 1) == false)
    let local: Int = entry_new(hir, arena_local(), 1, 0, 0)
    failures = failures + check(entry_len(hir, arena_local()) == 1)
    failures = failures + check(entry_payload(hir, arena_local(), local, 0) == 0)
    failures = failures + check(pool_len(hir) == 22 + arena_width(arena_local()))
    let freed: Int = module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}

fn check_pool() -> Int {
    var failures: Int = 0
    let hir: *mut U8 = module_new()
    failures = failures + check(pool_len(hir) == 0)
    let first: Int = pool_append(hir, 5)
    let second: Int = pool_append(hir, 6)
    failures = failures + check(first == 0)
    failures = failures + check(second == 1)
    failures = failures + check(pool_len(hir) == 2)
    failures = failures + check(pool_get(hir, 0) == 5)
    failures = failures + check(pool_get(hir, 1) == 6)
    failures = failures + check(pool_get(hir, 2) == 0)
    failures = failures + check(pool_get(hir, 0 - 1) == 0)
    failures = failures + check(pool_set(hir, 0, 9))
    failures = failures + check(pool_get(hir, 0) == 9)
    failures = failures + check(pool_set(hir, 5, 1) == false)
    failures = failures + check(pool_set(hir, 0 - 1, 1) == false)
    let freed: Int = module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}

fn check_strings() -> Int {
    var failures: Int = 0
    let hir: *mut U8 = module_new()
    let zero: Int = intern(hir, "".view())
    failures = failures + check(zero == 0)
    failures = failures + check(string_len(hir, 0) == 0)
    let alpha: Int = intern(hir, "alpha".view())
    let again: Int = intern(hir, "alpha".view())
    let beta: Int = intern(hir, "beta".view())
    failures = failures + check(alpha == 1)
    failures = failures + check(again == 1)
    failures = failures + check(beta == 2)
    failures = failures + check(string_len(hir, beta) == 4)
    failures = failures + same(string_copy(hir, beta), "beta")
    failures = failures + same(string_copy(hir, 0), "")
    failures = failures + same(string_copy(hir, 99), "")
    failures = failures + check(string_len(hir, 99) == 0)
    let alpha_view: StringView = string_view(hir, alpha)
    let expected: StringView = "alpha".view()
    failures = failures + check(alpha_view.order(expected) == 0)
    let missing_view: StringView = string_view(hir, 99)
    let empty_view: StringView = "".view()
    failures = failures + check(missing_view.order(empty_view) == 0)
    let freed: Int = module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}

fn check_inline() -> Int {
    var failures: Int = 0
    let hir: *mut U8 = module_new()
    let record: Int = inline_new(hir, 3)
    failures = failures + check(record == 0)
    failures = failures + check(pool_len(hir) == 3)
    failures = failures + check(inline_get(hir, record, 0) == 0)
    failures = failures + check(inline_set(hir, record, 0, 7))
    failures = failures + check(inline_get(hir, record, 0) == 7)
    failures = failures + check(inline_get(hir, record, 3) == 0 - 1)
    failures = failures + check(inline_set(hir, record, 3, 1) == false)
    failures = failures + check(inline_get(hir, record, 0 - 1) == 0 - 1)
    failures = failures + check(inline_get(hir, 99, 0) == 0 - 1)
    failures = failures + check(inline_set(hir, 99, 0, 1) == false)
    let next: Int = inline_new(hir, 5)
    failures = failures + check(next == 3)
    failures = failures + check(pool_len(hir) == 8)
    let freed: Int = module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}

fn check_constructors() -> Int {
    var failures: Int = 0
    let hir: *mut U8 = module_new()
    let generic: Int = generic_new(hir, 4, 10, 15)
    failures = failures + check(generic == 0)
    failures = failures + check(inline_get(hir, generic, generic_slot_name()) == 4)
    failures = failures + check(inline_get(hir, generic, generic_slot_name_start()) == 10)
    failures = failures + check(inline_get(hir, generic, generic_slot_name_end()) == 15)
    failures = failures + check(inline_get(hir, generic, generic_slot_bound_count()) == 0)
    let predicate: Int = where_new(hir, 3, 0, 0)
    failures = failures + check(inline_get(hir, predicate, where_slot_target()) == 3)
    let regular: Int = param_new(hir, param_kind_regular(), 2, 6, 9, 12)
    failures = failures + check(inline_get(hir, regular, param_slot_kind()) == 1)
    failures = failures + check(inline_get(hir, regular, param_slot_start()) == 2)
    failures = failures + check(inline_get(hir, regular, param_slot_end()) == 6)
    failures = failures + check(inline_get(hir, regular, param_slot_name()) == 9)
    failures = failures + check(inline_get(hir, regular, param_slot_ty()) == 12)
    failures = failures + check(inline_get(hir, regular, param_slot_default()) == 0 - 1)
    let receiver: Int = param_new(hir, param_kind_receiver(), 0, 3, 0 - 1, 5)
    failures = failures + check(inline_get(hir, receiver, param_slot_kind()) == 2)
    let field: Int = field_new(hir, flag_public(), 7, 0, 3, 5)
    failures = failures + check(inline_get(hir, field, field_slot_flags()) == 1)
    failures = failures + check(inline_get(hir, field, field_slot_default()) == 0 - 1)
    let member: Int = variant_new(hir, 8, 0, 4, variant_shape_struct())
    failures = failures + check(inline_get(hir, member, variant_slot_name()) == 8)
    failures = failures + check(inline_get(hir, member, variant_slot_shape()) == 3)
    let arm: Int = arm_new(hir, 5, 6)
    failures = failures + check(inline_get(hir, arm, arm_slot_guard()) == 0 - 1)
    failures = failures + check(inline_get(hir, arm, arm_slot_body()) == 6)
    let call_arg: Int = call_arg_new(hir, call_arg_named(), 9, 1, 2, 10)
    failures = failures + check(inline_get(hir, call_arg, call_arg_slot_kind()) == 2)
    failures = failures + check(inline_get(hir, call_arg, call_arg_slot_value()) == 10)
    let positional: Int = call_arg_new(hir, call_arg_positional(), 0 - 1, 0, 0, 11)
    failures = failures + check(inline_get(hir, positional, call_arg_slot_kind()) == 1)
    let literal_field: Int = litfield_new(hir, 2, 0, 3, 12, flag_shorthand())
    failures = failures + check(inline_get(hir, literal_field, litfield_slot_value()) == 12)
    let pattern_field: Int = patfield_new(hir, 4, 0, 2, 13, 0)
    failures = failures + check(inline_get(hir, pattern_field, patfield_slot_pattern()) == 13)
    let freed: Int = module_free(hir)
    failures = failures + check(freed == 0)
    return failures
}

fn main() -> Int {
    var failures: Int = 0
    failures = failures + check_arena_tags()
    failures = failures + check_module_fields()
    failures = failures + check_entry_growth()
    failures = failures + check_entry_fields()
    failures = failures + check_payload_slots()
    failures = failures + check_pool()
    failures = failures + check_strings()
    failures = failures + check_inline()
    failures = failures + check_constructors()
    return failures
}
