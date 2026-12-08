// QFW 1 encoder for the self-hosted frontend (`hir` stage).
//
// This module turns a lowered HIR arena into the QFW 1 binary payload the Rust
// side (`crates/ql-ast/src/wire.rs`, `crates/ql-hir/src/wire.rs`) decodes with
// `hir_qfw_decode`. The Rust encoder in `crates/ql-frontend-oracle/src/dump.rs`
// is the reference: the two implementations must produce byte-identical
// payloads for the same source, so the byte layout below mirrors that encoder
// field by field (see `report.md` for the wire grammar).
//
// Layout:
//   header: "QFW1" | stage u8 (2 = HIR) | format version u16 | sha256(32B) |
//           payload length u32
//   payload: version u16 | seven arena counts | package | uses | diagnostics |
//            item ids | item/type/block/stmt/pattern/expr/local entries
//
// The writer is a `Wire` wrapper around `std.out.Line`: `Line` writes through a
// record pointer, so passing it by value never loses appends, and the numeric
// helpers below write little-endian bytes directly instead of formatting text.
//
// Known scope: S1a covers the `hir` envelope only. The `ast` envelope, the qlf
// `--stage ast --emit wire` path and the token/span envelopes stay on the Rust
// side for now (S1b).

package selfhost.frontend.wire

use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{byte_at, len}
use selfhost.frontend.ast.arena_node_aux_span_end as arena_node_aux_span_end
use selfhost.frontend.ast.arena_node_aux_span_start as arena_node_aux_span_start
use selfhost.frontend.ast.arena_node_child_at as arena_node_child_at
use selfhost.frontend.ast.arena_node_child_count as arena_node_child_count
use selfhost.frontend.ast.arena_node_child_label as arena_node_child_label
use selfhost.frontend.ast.arena_node_detail as arena_node_detail
use selfhost.frontend.ast.arena_node_has_flag as arena_node_has_flag
use selfhost.frontend.ast.arena_node_kind_index as arena_node_kind_index
use selfhost.frontend.ast.arena_node_name as arena_node_name
use selfhost.frontend.ast.arena_node_span_end as arena_node_span_end
use selfhost.frontend.ast.arena_node_span_start as arena_node_span_start
use selfhost.frontend.ast.arena_node_text as arena_node_text
use selfhost.frontend.ast.flag_async as flag_async
use selfhost.frontend.ast.flag_bool_value as flag_bool_value
use selfhost.frontend.ast.flag_borrow as flag_borrow
use selfhost.frontend.ast.flag_data as flag_data
use selfhost.frontend.ast.flag_extern as flag_extern
use selfhost.frontend.ast.flag_for_await as flag_for_await
use selfhost.frontend.ast.flag_format_string as flag_format_string
use selfhost.frontend.ast.flag_rest as flag_rest
use selfhost.frontend.ast.flag_is_align as flag_is_align
use selfhost.frontend.ast.flag_move_closure as flag_move_closure
use selfhost.frontend.ast.flag_mutable as flag_mutable
use selfhost.frontend.ast.flag_opaque as flag_opaque
use selfhost.frontend.ast.flag_pointer_const as flag_pointer_const
use selfhost.frontend.ast.flag_public as flag_public
use selfhost.frontend.ast.flag_terminated as flag_terminated
use selfhost.frontend.ast.flag_unsafe as flag_unsafe
use selfhost.frontend.dump.sha256_hex as sha256_hex
use selfhost.frontend.hir.hir_arena_block as hir_arena_block
use selfhost.frontend.hir.hir_arena_expr as hir_arena_expr
use selfhost.frontend.hir.hir_arena_item as hir_arena_item
use selfhost.frontend.hir.hir_arena_local as hir_arena_local
use selfhost.frontend.hir.hir_arena_pattern as hir_arena_pattern
use selfhost.frontend.hir.hir_arena_stmt as hir_arena_stmt
use selfhost.frontend.hir.hir_arena_type as hir_arena_type
use selfhost.frontend.hir.hir_array_len_generic as hir_array_len_generic
use selfhost.frontend.hir.hir_array_len_known as hir_array_len_known
use selfhost.frontend.hir.hir_arm_slot_body as hir_arm_slot_body
use selfhost.frontend.hir.hir_arm_slot_guard as hir_arm_slot_guard
use selfhost.frontend.hir.hir_arm_slot_pattern as hir_arm_slot_pattern
use selfhost.frontend.hir.hir_arm_width as hir_arm_width
use selfhost.frontend.hir.hir_block_slot_stmt_count as hir_block_slot_stmt_count
use selfhost.frontend.hir.hir_block_slot_stmt_first as hir_block_slot_stmt_first
use selfhost.frontend.hir.hir_block_slot_tail as hir_block_slot_tail
use selfhost.frontend.hir.hir_call_arg_named as hir_call_arg_named
use selfhost.frontend.hir.hir_call_arg_slot_kind as hir_call_arg_slot_kind
use selfhost.frontend.hir.hir_call_arg_slot_name as hir_call_arg_slot_name
use selfhost.frontend.hir.hir_call_arg_slot_name_end as hir_call_arg_slot_name_end
use selfhost.frontend.hir.hir_call_arg_slot_name_start as hir_call_arg_slot_name_start
use selfhost.frontend.hir.hir_call_arg_slot_value as hir_call_arg_slot_value
use selfhost.frontend.hir.hir_call_arg_width as hir_call_arg_width
use selfhost.frontend.hir.hir_diag_or_pattern_binding_mismatch as hir_diag_or_pattern_binding_mismatch
use selfhost.frontend.hir.hir_diag_or_pattern_top_level as hir_diag_or_pattern_top_level
use selfhost.frontend.hir.hir_diag_range_pattern_top_level as hir_diag_range_pattern_top_level
use selfhost.frontend.hir.hir_entry_end as hir_entry_end
use selfhost.frontend.hir.hir_entry_has_flag as hir_entry_has_flag
use selfhost.frontend.hir.hir_entry_kind as hir_entry_kind
use selfhost.frontend.hir.hir_entry_len as hir_entry_len
use selfhost.frontend.hir.hir_entry_payload as hir_entry_payload
use selfhost.frontend.hir.hir_entry_start as hir_entry_start
use selfhost.frontend.hir.hir_expr_kind_array as hir_expr_kind_array
use selfhost.frontend.hir.hir_expr_kind_binary as hir_expr_kind_binary
use selfhost.frontend.hir.hir_expr_kind_block as hir_expr_kind_block
use selfhost.frontend.hir.hir_expr_kind_bool as hir_expr_kind_bool
use selfhost.frontend.hir.hir_expr_kind_bracket as hir_expr_kind_bracket
use selfhost.frontend.hir.hir_expr_kind_call as hir_expr_kind_call
use selfhost.frontend.hir.hir_expr_kind_cast as hir_expr_kind_cast
use selfhost.frontend.hir.hir_expr_kind_closure as hir_expr_kind_closure
use selfhost.frontend.hir.hir_expr_kind_go as hir_expr_kind_go
use selfhost.frontend.hir.hir_expr_kind_if as hir_expr_kind_if
use selfhost.frontend.hir.hir_expr_kind_integer as hir_expr_kind_integer
use selfhost.frontend.hir.hir_expr_kind_match as hir_expr_kind_match
use selfhost.frontend.hir.hir_expr_kind_member as hir_expr_kind_member
use selfhost.frontend.hir.hir_expr_kind_name as hir_expr_kind_name
use selfhost.frontend.hir.hir_expr_kind_none as hir_expr_kind_none
use selfhost.frontend.hir.hir_expr_kind_question as hir_expr_kind_question
use selfhost.frontend.hir.hir_expr_kind_repeat_array as hir_expr_kind_repeat_array
use selfhost.frontend.hir.hir_expr_kind_scope as hir_expr_kind_scope
use selfhost.frontend.hir.hir_expr_kind_size_of as hir_expr_kind_size_of
use selfhost.frontend.hir.hir_expr_kind_string as hir_expr_kind_string
use selfhost.frontend.hir.hir_expr_kind_struct_literal as hir_expr_kind_struct_literal
use selfhost.frontend.hir.hir_expr_kind_tuple as hir_expr_kind_tuple
use selfhost.frontend.hir.hir_expr_kind_unary as hir_expr_kind_unary
use selfhost.frontend.hir.hir_expr_kind_unsafe as hir_expr_kind_unsafe
use selfhost.frontend.hir.hir_expr_slot_arg_count as hir_expr_slot_arg_count
use selfhost.frontend.hir.hir_expr_slot_arg_first as hir_expr_slot_arg_first
use selfhost.frontend.hir.hir_expr_slot_arm_count as hir_expr_slot_arm_count
use selfhost.frontend.hir.hir_expr_slot_arm_first as hir_expr_slot_arm_first
use selfhost.frontend.hir.hir_expr_slot_block as hir_expr_slot_block
use selfhost.frontend.hir.hir_expr_slot_field as hir_expr_slot_field
use selfhost.frontend.hir.hir_expr_slot_field_count as hir_expr_slot_field_count
use selfhost.frontend.hir.hir_expr_slot_field_end as hir_expr_slot_field_end
use selfhost.frontend.hir.hir_expr_slot_field_first as hir_expr_slot_field_first
use selfhost.frontend.hir.hir_expr_slot_field_start as hir_expr_slot_field_start
use selfhost.frontend.hir.hir_expr_slot_left as hir_expr_slot_left
use selfhost.frontend.hir.hir_expr_slot_len_end as hir_expr_slot_len_end
use selfhost.frontend.hir.hir_expr_slot_len_kind as hir_expr_slot_len_kind
use selfhost.frontend.hir.hir_expr_slot_len_start as hir_expr_slot_len_start
use selfhost.frontend.hir.hir_expr_slot_len_value as hir_expr_slot_len_value
use selfhost.frontend.hir.hir_expr_slot_list_count as hir_expr_slot_list_count
use selfhost.frontend.hir.hir_expr_slot_list_first as hir_expr_slot_list_first
use selfhost.frontend.hir.hir_expr_slot_name as hir_expr_slot_name
use selfhost.frontend.hir.hir_expr_slot_op as hir_expr_slot_op
use selfhost.frontend.hir.hir_expr_slot_path as hir_expr_slot_path
use selfhost.frontend.hir.hir_expr_slot_text as hir_expr_slot_text
use selfhost.frontend.hir.hir_expr_slot_ty as hir_expr_slot_ty
use selfhost.frontend.hir.hir_field_slot_default as hir_field_slot_default
use selfhost.frontend.hir.hir_field_slot_flags as hir_field_slot_flags
use selfhost.frontend.hir.hir_field_slot_name as hir_field_slot_name
use selfhost.frontend.hir.hir_field_slot_name_end as hir_field_slot_name_end
use selfhost.frontend.hir.hir_field_slot_name_start as hir_field_slot_name_start
use selfhost.frontend.hir.hir_field_slot_ty as hir_field_slot_ty
use selfhost.frontend.hir.hir_field_width as hir_field_width
use selfhost.frontend.hir.hir_flag_async as hir_flag_async
use selfhost.frontend.hir.hir_flag_bool_value as hir_flag_bool_value
use selfhost.frontend.hir.hir_flag_data as hir_flag_data
use selfhost.frontend.hir.hir_flag_extern as hir_flag_extern
use selfhost.frontend.hir.hir_flag_for_await as hir_flag_for_await
use selfhost.frontend.hir.hir_flag_format_string as hir_flag_format_string
use selfhost.frontend.hir.hir_flag_has_rest as hir_flag_has_rest
use selfhost.frontend.hir.hir_flag_is_align as hir_flag_is_align
use selfhost.frontend.hir.hir_flag_move_closure as hir_flag_move_closure
use selfhost.frontend.hir.hir_flag_mutable as hir_flag_mutable
use selfhost.frontend.hir.hir_flag_opaque as hir_flag_opaque
use selfhost.frontend.hir.hir_flag_pointer_const as hir_flag_pointer_const
use selfhost.frontend.hir.hir_flag_public as hir_flag_public
use selfhost.frontend.hir.hir_flag_shorthand as hir_flag_shorthand
use selfhost.frontend.hir.hir_flag_terminated as hir_flag_terminated
use selfhost.frontend.hir.hir_flag_unsafe as hir_flag_unsafe
use selfhost.frontend.hir.hir_generic_slot_bound_count as hir_generic_slot_bound_count
use selfhost.frontend.hir.hir_generic_slot_bound_first as hir_generic_slot_bound_first
use selfhost.frontend.hir.hir_generic_slot_name as hir_generic_slot_name
use selfhost.frontend.hir.hir_generic_slot_name_end as hir_generic_slot_name_end
use selfhost.frontend.hir.hir_generic_slot_name_start as hir_generic_slot_name_start
use selfhost.frontend.hir.hir_generic_width as hir_generic_width
use selfhost.frontend.hir.hir_inline_get as hir_inline_get
use selfhost.frontend.hir.hir_item_kind_const as hir_item_kind_const
use selfhost.frontend.hir.hir_item_kind_enum as hir_item_kind_enum
use selfhost.frontend.hir.hir_item_kind_extend as hir_item_kind_extend
use selfhost.frontend.hir.hir_item_kind_extern_block as hir_item_kind_extern_block
use selfhost.frontend.hir.hir_item_kind_function as hir_item_kind_function
use selfhost.frontend.hir.hir_item_kind_impl as hir_item_kind_impl
use selfhost.frontend.hir.hir_item_kind_static as hir_item_kind_static
use selfhost.frontend.hir.hir_item_kind_struct as hir_item_kind_struct
use selfhost.frontend.hir.hir_item_kind_trait as hir_item_kind_trait
use selfhost.frontend.hir.hir_item_kind_type_alias as hir_item_kind_type_alias
use selfhost.frontend.hir.hir_item_slot_abi as hir_item_slot_abi
use selfhost.frontend.hir.hir_item_slot_body as hir_item_slot_body
use selfhost.frontend.hir.hir_item_slot_field_count as hir_item_slot_field_count
use selfhost.frontend.hir.hir_item_slot_field_first as hir_item_slot_field_first
use selfhost.frontend.hir.hir_item_slot_generic_count as hir_item_slot_generic_count
use selfhost.frontend.hir.hir_item_slot_generic_first as hir_item_slot_generic_first
use selfhost.frontend.hir.hir_item_slot_method_count as hir_item_slot_method_count
use selfhost.frontend.hir.hir_item_slot_method_first as hir_item_slot_method_first
use selfhost.frontend.hir.hir_item_slot_decl_start as hir_item_slot_decl_start
use selfhost.frontend.hir.hir_item_slot_name as hir_item_slot_name
use selfhost.frontend.hir.hir_item_slot_name_end as hir_item_slot_name_end
use selfhost.frontend.hir.hir_item_slot_name_start as hir_item_slot_name_start
use selfhost.frontend.hir.hir_item_slot_param_count as hir_item_slot_param_count
use selfhost.frontend.hir.hir_item_slot_param_first as hir_item_slot_param_first
use selfhost.frontend.hir.hir_item_slot_ret_ty as hir_item_slot_ret_ty
use selfhost.frontend.hir.hir_item_slot_target_ty as hir_item_slot_target_ty
use selfhost.frontend.hir.hir_item_slot_trait_ty as hir_item_slot_trait_ty
use selfhost.frontend.hir.hir_item_slot_value_expr as hir_item_slot_value_expr
use selfhost.frontend.hir.hir_item_slot_value_ty as hir_item_slot_value_ty
use selfhost.frontend.hir.hir_item_slot_variant_count as hir_item_slot_variant_count
use selfhost.frontend.hir.hir_item_slot_variant_first as hir_item_slot_variant_first
use selfhost.frontend.hir.hir_item_slot_where_count as hir_item_slot_where_count
use selfhost.frontend.hir.hir_item_slot_where_first as hir_item_slot_where_first
use selfhost.frontend.hir.hir_litfield_slot_flags as hir_litfield_slot_flags
use selfhost.frontend.hir.hir_litfield_slot_name as hir_litfield_slot_name
use selfhost.frontend.hir.hir_litfield_slot_name_end as hir_litfield_slot_name_end
use selfhost.frontend.hir.hir_litfield_slot_name_start as hir_litfield_slot_name_start
use selfhost.frontend.hir.hir_litfield_slot_value as hir_litfield_slot_value
use selfhost.frontend.hir.hir_litfield_width as hir_litfield_width
use selfhost.frontend.hir.hir_local_slot_name as hir_local_slot_name
use selfhost.frontend.hir.hir_local_slot_ty as hir_local_slot_ty
use selfhost.frontend.hir.hir_module_diag_count as hir_module_diag_count
use selfhost.frontend.hir.hir_module_diag_end as hir_module_diag_end
use selfhost.frontend.hir.hir_module_diag_kind as hir_module_diag_kind
use selfhost.frontend.hir.hir_module_diag_start as hir_module_diag_start
use selfhost.frontend.hir.hir_module_free as hir_module_free
use selfhost.frontend.hir.hir_module_item_at as hir_module_item_at
use selfhost.frontend.hir.hir_module_items_count as hir_module_items_count
use selfhost.frontend.hir.hir_module_package as hir_module_package
use selfhost.frontend.hir.hir_module_use_at as hir_module_use_at
use selfhost.frontend.hir.hir_module_uses_count as hir_module_uses_count
use selfhost.frontend.hir.hir_param_kind_receiver as hir_param_kind_receiver
use selfhost.frontend.hir.hir_param_kind_regular as hir_param_kind_regular
use selfhost.frontend.hir.hir_param_slot_aux0 as hir_param_slot_aux0
use selfhost.frontend.hir.hir_param_slot_default as hir_param_slot_default
use selfhost.frontend.hir.hir_param_slot_end as hir_param_slot_end
use selfhost.frontend.hir.hir_param_slot_kind as hir_param_slot_kind
use selfhost.frontend.hir.hir_param_slot_name as hir_param_slot_name
use selfhost.frontend.hir.hir_param_slot_receiver_kind as hir_param_slot_receiver_kind
use selfhost.frontend.hir.hir_param_slot_start as hir_param_slot_start
use selfhost.frontend.hir.hir_param_slot_ty as hir_param_slot_ty
use selfhost.frontend.hir.hir_param_width as hir_param_width
use selfhost.frontend.hir.hir_patfield_slot_flags as hir_patfield_slot_flags
use selfhost.frontend.hir.hir_patfield_slot_name as hir_patfield_slot_name
use selfhost.frontend.hir.hir_patfield_slot_name_end as hir_patfield_slot_name_end
use selfhost.frontend.hir.hir_patfield_slot_name_start as hir_patfield_slot_name_start
use selfhost.frontend.hir.hir_patfield_slot_pattern as hir_patfield_slot_pattern
use selfhost.frontend.hir.hir_patfield_width as hir_patfield_width
use selfhost.frontend.hir.hir_pattern_kind_array as hir_pattern_kind_array
use selfhost.frontend.hir.hir_pattern_kind_binding as hir_pattern_kind_binding
use selfhost.frontend.hir.hir_pattern_kind_bool as hir_pattern_kind_bool
use selfhost.frontend.hir.hir_pattern_kind_integer as hir_pattern_kind_integer
use selfhost.frontend.hir.hir_pattern_kind_none as hir_pattern_kind_none
use selfhost.frontend.hir.hir_pattern_kind_path as hir_pattern_kind_path
use selfhost.frontend.hir.hir_pattern_kind_string as hir_pattern_kind_string
use selfhost.frontend.hir.hir_pattern_kind_struct as hir_pattern_kind_struct
use selfhost.frontend.hir.hir_pattern_kind_tuple as hir_pattern_kind_tuple
use selfhost.frontend.hir.hir_pattern_kind_tuple_struct as hir_pattern_kind_tuple_struct
use selfhost.frontend.hir.hir_pattern_kind_wildcard as hir_pattern_kind_wildcard
use selfhost.frontend.hir.hir_pattern_slot_field_count as hir_pattern_slot_field_count
use selfhost.frontend.hir.hir_pattern_slot_field_first as hir_pattern_slot_field_first
use selfhost.frontend.hir.hir_pattern_slot_item_count as hir_pattern_slot_item_count
use selfhost.frontend.hir.hir_pattern_slot_item_first as hir_pattern_slot_item_first
use selfhost.frontend.hir.hir_pattern_slot_local as hir_pattern_slot_local
use selfhost.frontend.hir.hir_pattern_slot_path as hir_pattern_slot_path
use selfhost.frontend.hir.hir_pattern_slot_text as hir_pattern_slot_text
use selfhost.frontend.hir.hir_pool_get as hir_pool_get
use selfhost.frontend.hir.hir_stmt_kind_break as hir_stmt_kind_break
use selfhost.frontend.hir.hir_stmt_kind_continue as hir_stmt_kind_continue
use selfhost.frontend.hir.hir_stmt_kind_defer as hir_stmt_kind_defer
use selfhost.frontend.hir.hir_stmt_kind_expr as hir_stmt_kind_expr
use selfhost.frontend.hir.hir_stmt_kind_for as hir_stmt_kind_for
use selfhost.frontend.hir.hir_stmt_kind_let as hir_stmt_kind_let
use selfhost.frontend.hir.hir_stmt_kind_loop as hir_stmt_kind_loop
use selfhost.frontend.hir.hir_stmt_kind_return as hir_stmt_kind_return
use selfhost.frontend.hir.hir_stmt_kind_while as hir_stmt_kind_while
use selfhost.frontend.hir.hir_stmt_slot_body as hir_stmt_slot_body
use selfhost.frontend.hir.hir_stmt_slot_condition as hir_stmt_slot_condition
use selfhost.frontend.hir.hir_stmt_slot_expr as hir_stmt_slot_expr
use selfhost.frontend.hir.hir_stmt_slot_iterable as hir_stmt_slot_iterable
use selfhost.frontend.hir.hir_stmt_slot_pattern as hir_stmt_slot_pattern
use selfhost.frontend.hir.hir_stmt_slot_ty as hir_stmt_slot_ty
use selfhost.frontend.hir.hir_stmt_slot_value as hir_stmt_slot_value
use selfhost.frontend.hir.hir_string_copy as hir_string_copy
use selfhost.frontend.hir.hir_type_kind_array as hir_type_kind_array
use selfhost.frontend.hir.hir_type_kind_callable as hir_type_kind_callable
use selfhost.frontend.hir.hir_type_kind_named as hir_type_kind_named
use selfhost.frontend.hir.hir_type_kind_pointer as hir_type_kind_pointer
use selfhost.frontend.hir.hir_type_kind_tuple as hir_type_kind_tuple
use selfhost.frontend.hir.hir_type_slot_arg_count as hir_type_slot_arg_count
use selfhost.frontend.hir.hir_type_slot_arg_first as hir_type_slot_arg_first
use selfhost.frontend.hir.hir_type_slot_element as hir_type_slot_element
use selfhost.frontend.hir.hir_type_slot_inner as hir_type_slot_inner
use selfhost.frontend.hir.hir_type_slot_item_count as hir_type_slot_item_count
use selfhost.frontend.hir.hir_type_slot_item_first as hir_type_slot_item_first
use selfhost.frontend.hir.hir_type_slot_len_kind as hir_type_slot_len_kind
use selfhost.frontend.hir.hir_type_slot_len_value as hir_type_slot_len_value
use selfhost.frontend.hir.hir_type_slot_path as hir_type_slot_path
use selfhost.frontend.hir.hir_type_slot_ret as hir_type_slot_ret
use selfhost.frontend.hir.hir_variant_shape_struct as hir_variant_shape_struct
use selfhost.frontend.hir.hir_variant_shape_tuple as hir_variant_shape_tuple
use selfhost.frontend.hir.hir_variant_shape_unit as hir_variant_shape_unit
use selfhost.frontend.hir.hir_variant_slot_field_count as hir_variant_slot_field_count
use selfhost.frontend.hir.hir_variant_slot_field_first as hir_variant_slot_field_first
use selfhost.frontend.hir.hir_variant_slot_name as hir_variant_slot_name
use selfhost.frontend.hir.hir_variant_slot_name_end as hir_variant_slot_name_end
use selfhost.frontend.hir.hir_variant_slot_name_start as hir_variant_slot_name_start
use selfhost.frontend.hir.hir_variant_slot_shape as hir_variant_slot_shape
use selfhost.frontend.hir.hir_variant_slot_tuple_count as hir_variant_slot_tuple_count
use selfhost.frontend.hir.hir_variant_slot_tuple_first as hir_variant_slot_tuple_first
use selfhost.frontend.hir.hir_variant_width as hir_variant_width
use selfhost.frontend.hir.hir_where_slot_bound_count as hir_where_slot_bound_count
use selfhost.frontend.hir.hir_where_slot_bound_first as hir_where_slot_bound_first
use selfhost.frontend.hir.hir_where_slot_target as hir_where_slot_target
use selfhost.frontend.hir.hir_where_width as hir_where_width
use selfhost.frontend.lower.lower_module as lower_module
use selfhost.frontend.parser.parser_arena as parser_arena
use selfhost.frontend.parser.parser_free as parser_free
use selfhost.frontend.parser.parser_item_at as parser_item_at
use selfhost.frontend.parser.parser_item_count as parser_item_count
use selfhost.frontend.parser.parser_new as parser_new
use selfhost.frontend.parser.parser_ok as parser_ok
use selfhost.frontend.parser.parser_package as parser_package
use selfhost.frontend.parser.parser_run as parser_run
use selfhost.frontend.parser.parser_use_at as parser_use_at
use selfhost.frontend.parser.parser_use_count as parser_use_count

// ---- byte helpers ----------------------------------------------------------

/// The byte at `index`, or 0 past the end.
fn byte_at_or(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(value) => value,
        Option.None => 0,
    }
}

/// Whether `text` begins with `prefix`, compared bytewise.
///
/// Hand-rolled because importing `String.starts_with` only makes the
/// `StringView` overload resolvable in this module and poisons the rest of the
/// `String` method table (see `ast_dump.ql`).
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

// ---- QFW constants ---------------------------------------------------------

/// QFW magic, as four raw bytes.
const QFW_MAGIC_0: Int = 81
const QFW_MAGIC_1: Int = 70
const QFW_MAGIC_2: Int = 87
const QFW_MAGIC_3: Int = 49

/// Stage byte of a HIR payload.
const QFW_STAGE_HIR: Int = 2

/// QFW format version (`u16`), matching `QFW_FORMAT_VERSION` on the Rust side.
const QFW_FORMAT_VERSION: Int = 1

/// HIR payload layout version (`u16`).
const HIR_WIRE_VERSION: Int = 1

/// Bytes of the fixed QFW header: magic(4) + stage(1) + version(2) + sha(32) +
/// payload length(4).
const QFW_HEADER_LEN: Int = 43

const ASCII_SLASH: Int = 47
const ASCII_UNDERSCORE: Int = 95

// ---- byte-oriented writer --------------------------------------------------

/// A byte-oriented QFW writer. `Line` keeps its buffer behind a record pointer,
/// so a value copy here still appends to the same buffer.
extend Line {
    // ---- byte primitives ------------------------------------------------

    /// One raw byte.
    fn u8(var self, value: Int) -> Int {
        return self.byte(value & 255)
    }

    /// A little-endian `u16`.
    fn u16(var self, value: Int) -> Int {
        self.u8(value & 255)
        self.u8((value >> 8) & 255)
        return 0
    }

    /// A little-endian `u32`.
    fn u32(var self, value: Int) -> Int {
        self.u8(value & 255)
        self.u8((value >> 8) & 255)
        self.u8((value >> 16) & 255)
        self.u8((value >> 24) & 255)
        return 0
    }

    /// A little-endian `u64`; spans and known array lengths use this width.
    fn u64(var self, value: Int) -> Int {
        self.u32(value & 4294967295)
        self.u32((value >> 32) & 4294967295)
        return 0
    }

    /// A `bool` as one byte (`0` / `1`).
    fn bool_byte(var self, value: Bool) -> Int {
        if value {
            return self.u8(1)
        }
        return self.u8(0)
    }

    /// A length-prefixed UTF-8 string.
    fn str_bytes(var self, text: String) -> Int {
        self.u32(text.len())
        self.text(text)
        return 0
    }

    /// An optional string: `0` for absent, `1` followed by the string
    /// otherwise. An empty arena string always means "absent" here, matching
    /// the identity strings the parser interning table uses.
    fn opt_str(var self, text: String) -> Int {
        if text.len() == 0 {
            return self.u8(0)
        }
        self.u8(1)
        return self.str_bytes(text)
    }

    /// One raw string chunk, used for the payload body collected in a second
    /// writer.
    fn raw_text(var self, text: String) -> Int {
        return self.text(text)
    }

    /// A byte span as `u64` start and `u64` end.
    fn span(var self, start: Int, end: Int) -> Int {
        self.u64(start)
        self.u64(end)
        return 0
    }

    /// An optional span, present when `start < end`.
    fn opt_span(var self, start: Int, end: Int) -> Int {
        if start < end {
            self.u8(1)
            return self.span(start, end)
        }
        return self.u8(0)
    }

    /// An optional arena id encoded as a `u32`, absent when negative.
    fn opt_id(var self, id: Int) -> Int {
        if id < 0 {
            return self.u8(0)
        }
        self.u8(1)
        return self.u32(id)
    }

    /// A plain `u32` arena id, clamped to `0` when the slot is absent (the
    /// reference encoder never sees a negative id in a required slot).
    fn req_id(var self, id: Int) -> Int {
        if id < 0 {
            return self.u32(0)
        }
        return self.u32(id)
    }

}

/// Raw byte of `text` at `index`, `0` when out of range.
fn byte_or(text: String, index: Int) -> Int {
    return match text.byte_at(index) {
        Option.Some(value) => value,
        Option.None => 0,
    }
}

/// Value of one lowercase hex digit byte, `0` when not a hex digit.
fn hex_nibble(byte: Int) -> Int {
    if byte >= 48 {
        if byte <= 57 {
            return byte - 48
        }
    }
    if byte >= 97 {
        if byte <= 102 {
            return byte - 87
        }
    }
    return 0
}

/// The first child of `id` whose label is exactly `label`, `-1` when absent.
fn child_exact(ast: *mut U8, id: Int, label: String) -> Int {
    let total: Int = arena_node_child_count(ast, id)
    var index: Int = 0
    while index < total {
        let child_label: String = arena_node_child_label(ast, id, index)
        if child_label == label {
            free_string(child_label)
            return arena_node_child_at(ast, id, index)
        }
        free_string(child_label)
        index = index + 1
    }
    return 0 - 1
}

/// Count of the children of `id` whose label starts with `prefix` (the repeated
/// `segment.` / `group.` edges).
fn children_with_prefix(ast: *mut U8, id: Int, prefix: String) -> Int {
    let total: Int = arena_node_child_count(ast, id)
    var count: Int = 0
    var index: Int = 0
    while index < total {
        let child_label: String = arena_node_child_label(ast, id, index)
        if starts_with_prefix(child_label, prefix) {
            count = count + 1
        }
        free_string(child_label)
        index = index + 1
    }
    return count
}

extend Line {
    // ---- AST subtrees kept by id (package / use / path) ------------------

    /// A `ql_ast::Path`: segment strings, then segment spans.
    fn ast_path(var self, ast: *mut U8, id: Int) -> Int {
        if id < 0 {
            self.u32(0)
            return self.u32(0)
        }
        let total: Int = arena_node_child_count(ast, id)
        self.u32(total)
        var index: Int = 0
        while index < total {
            let segment: Int = arena_node_child_at(ast, id, index)
            let text: String = arena_node_text(ast, segment)
            self.str_bytes(text)
            free_string(text)
            index = index + 1
        }
        self.u32(total)
        index = 0
        while index < total {
            let segment: Int = arena_node_child_at(ast, id, index)
            let start: Int = arena_node_span_start(ast, segment)
            let end: Int = arena_node_span_end(ast, segment)
            self.span(start, end)
            index = index + 1
        }
        return 0
    }

    /// A `ql_ast::UseItem`.
    fn ast_use_item(var self, ast: *mut U8, id: Int) -> Int {
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        let start: Int = arena_node_span_start(ast, id)
        let end: Int = arena_node_span_end(ast, id)
        self.span(start, end)
        let alias: String = arena_node_text(ast, id)
        self.opt_str(alias)
        free_string(alias)
        let alias_start: Int = arena_node_aux_span_start(ast, id)
        let alias_end: Int = arena_node_aux_span_end(ast, id)
        return self.opt_span(alias_start, alias_end)
    }

    /// A `ql_ast::UseDecl`: prefix path, optional group, alias, alias span.
    fn ast_use_decl(var self, ast: *mut U8, id: Int) -> Int {
        let prefix: Int = child_exact(ast, id, "prefix")
        self.ast_path(ast, prefix)
        let group_total: Int = children_with_prefix(ast, id, "group.")
        if group_total == 0 {
            self.u8(0)
        } else {
            self.u8(1)
            self.u32(group_total)
            var index: Int = 0
            let total_children: Int = arena_node_child_count(ast, id)
            while index < total_children {
                let label: String = arena_node_child_label(ast, id, index)
                if starts_with_prefix(label, "group.") {
                    let item: Int = arena_node_child_at(ast, id, index)
                    self.ast_use_item(ast, item)
                }
                free_string(label)
                index = index + 1
            }
        }
        let alias: String = arena_node_name(ast, id)
        self.opt_str(alias)
        free_string(alias)
        let alias_start: Int = arena_node_aux_span_start(ast, id)
        let alias_end: Int = arena_node_aux_span_end(ast, id)
        return self.opt_span(alias_start, alias_end)
    }

    /// The `package` declaration: only its path participates in the wire form.
    fn ast_package(var self, ast: *mut U8, id: Int) -> Int {
        let path: Int = child_exact(ast, id, "path")
        return self.ast_path(ast, path)
    }

    // ---- item / record accessors ---------------------------------------

    fn item_payload(var self, hir: *mut U8, id: Int, slot: Int) -> Int {
        return hir_entry_payload(hir, hir_arena_item(), id, slot)
    }

    /// Start offset of an item's own span. `Function`'s record span starts at
    /// the `fn` keyword (`decl_start`); every other kind uses the item start.
    fn item_decl_start(var self, hir: *mut U8, arena: Int, id: Int) -> Int {
        if hir_entry_kind(hir, arena, id) != hir_item_kind_function() {
            return hir_entry_start(hir, arena, id)
        }
        let start: Int = self.item_payload(hir, id, hir_item_slot_decl_start())
        if start > 0 {
            return start
        }
        return hir_entry_start(hir, arena, id)
    }

    fn item_str(var self, hir: *mut U8, id: Int, slot: Int) -> String {
        let string_id: Int = self.item_payload(hir, id, slot)
        if string_id < 0 {
            return empty()
        }
        return hir_string_copy(hir, string_id)
    }

    fn inline_value(var self, hir: *mut U8, base: Int, slot: Int) -> Int {
        return hir_inline_get(hir, base, slot)
    }

    fn inline_str(var self, hir: *mut U8, base: Int, slot: Int) -> String {
        let string_id: Int = hir_inline_get(hir, base, slot)
        if string_id < 0 {
            return empty()
        }
        return hir_string_copy(hir, string_id)
    }

    fn visible(var self, hir: *mut U8, arena: Int, id: Int) -> Int {
        return self.bool_byte(hir_entry_has_flag(hir, arena, id, hir_flag_public()))
    }

    /// `vec Path bounds` from a pool run.
    fn ast_paths(var self, hir: *mut U8, ast: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let path: Int = hir_pool_get(hir, first + index)
            self.ast_path(ast, path)
            index = index + 1
        }
        return 0
    }

    /// One generic-parameter record run (`GenericParam`).
    fn generic_records(var self, hir: *mut U8, ast: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_generic_width()
            let name: String = self.inline_str(hir, base, hir_generic_slot_name())
            self.str_bytes(name)
            free_string(name)
            let start: Int = self.inline_value(hir, base, hir_generic_slot_name_start())
            let end: Int = self.inline_value(hir, base, hir_generic_slot_name_end())
            self.span(start, end)
            let bound_first: Int = self.inline_value(hir, base, hir_generic_slot_bound_first())
            let bound_count: Int = self.inline_value(hir, base, hir_generic_slot_bound_count())
            self.ast_paths(hir, ast, bound_first, bound_count)
            index = index + 1
        }
        return 0
    }

    /// One where-predicate record run (`WherePredicate`).
    fn where_records(var self, hir: *mut U8, ast: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_where_width()
            let target: Int = self.inline_value(hir, base, hir_where_slot_target())
            self.req_id(target)
            let bound_first: Int = self.inline_value(hir, base, hir_where_slot_bound_first())
            let bound_count: Int = self.inline_value(hir, base, hir_where_slot_bound_count())
            self.ast_paths(hir, ast, bound_first, bound_count)
            index = index + 1
        }
        return 0
    }

    /// One parameter record run (`Param`).
    fn param_records(var self, hir: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_param_width()
            let kind: Int = self.inline_value(hir, base, hir_param_slot_kind())
            self.u8(kind - 1)
            if kind == hir_param_kind_receiver() {
                let receiver: Int = self.inline_value(hir, base, hir_param_slot_receiver_kind())
                self.u8(receiver - 1)
                let start: Int = self.inline_value(hir, base, hir_param_slot_start())
                let end: Int = self.inline_value(hir, base, hir_param_slot_end())
                self.span(start, end)
            } else {
                let name: String = self.inline_str(hir, base, hir_param_slot_name())
                self.str_bytes(name)
                free_string(name)
                let start: Int = self.inline_value(hir, base, hir_param_slot_start())
                let end: Int = self.inline_value(hir, base, hir_param_slot_end())
                self.span(start, end)
                let ty: Int = self.inline_value(hir, base, hir_param_slot_ty())
                self.req_id(ty)
                let borrow: Int = self.inline_value(hir, base, hir_param_slot_aux0())
                self.bool_byte(borrow != 0)
                let default: Int = self.inline_value(hir, base, hir_param_slot_default())
                self.opt_id(default)
            }
            index = index + 1
        }
        return 0
    }

    /// One field record run (`Field`).
    fn field_records(var self, hir: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_field_width()
            let flags: Int = self.inline_value(hir, base, hir_field_slot_flags())
            self.bool_byte((flags & hir_flag_public()) != 0)
            let name: String = self.inline_str(hir, base, hir_field_slot_name())
            self.str_bytes(name)
            free_string(name)
            let start: Int = self.inline_value(hir, base, hir_field_slot_name_start())
            let end: Int = self.inline_value(hir, base, hir_field_slot_name_end())
            self.span(start, end)
            let ty: Int = self.inline_value(hir, base, hir_field_slot_ty())
            self.req_id(ty)
            let default: Int = self.inline_value(hir, base, hir_field_slot_default())
            self.opt_id(default)
            index = index + 1
        }
        return 0
    }

    /// One enum-variant record run (`EnumVariant`).
    fn variant_records(var self, hir: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_variant_width()
            let name: String = self.inline_str(hir, base, hir_variant_slot_name())
            self.str_bytes(name)
            free_string(name)
            let start: Int = self.inline_value(hir, base, hir_variant_slot_name_start())
            let end: Int = self.inline_value(hir, base, hir_variant_slot_name_end())
            self.span(start, end)
            let shape: Int = self.inline_value(hir, base, hir_variant_slot_shape())
            self.u8(shape - 1)
            if shape == hir_variant_shape_tuple() {
                let tuple_first: Int = self.inline_value(hir, base, hir_variant_slot_tuple_first())
                let tuple_count: Int = self.inline_value(hir, base, hir_variant_slot_tuple_count())
                self.u32(tuple_count)
                var tuple_index: Int = 0
                while tuple_index < tuple_count {
                    let ty: Int = hir_pool_get(hir, tuple_first + tuple_index)
                    self.req_id(ty)
                    tuple_index = tuple_index + 1
                }
            }
            if shape == hir_variant_shape_struct() {
                let field_first: Int = self.inline_value(hir, base, hir_variant_slot_field_first())
                let field_count: Int = self.inline_value(hir, base, hir_variant_slot_field_count())
                self.field_records(hir, field_first, field_count)
            }
            index = index + 1
        }
        return 0
    }

    // ---- HIR items ------------------------------------------------------

    /// One HIR item entry: span, kind tag, then the kind's own span + fields.
    fn item(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_item()
        let kind: Int = hir_entry_kind(hir, arena, id)
        self.span(hir_entry_start(hir, arena, id), hir_entry_end(hir, arena, id))
        self.u8(kind - 1)
        // The entry span is the item span (keeps `pub`/`unsafe`); a `Function`'s
        // own span starts at the `fn` keyword stored in `decl_start`.
        self.span(self.item_decl_start(hir, arena, id), hir_entry_end(hir, arena, id))
        if kind == hir_item_kind_function() {
            return self.function_fields(hir, ast, id)
        }
        if kind == hir_item_kind_const() {
            return self.global_fields(hir, id)
        }
        if kind == hir_item_kind_static() {
            return self.global_fields(hir, id)
        }
        if kind == hir_item_kind_struct() {
            return self.struct_fields(hir, ast, id)
        }
        if kind == hir_item_kind_enum() {
            return self.enum_fields(hir, ast, id)
        }
        if kind == hir_item_kind_trait() {
            self.visible(hir, arena, id)
            return self.trait_fields(hir, ast, id)
        }
        if kind == hir_item_kind_impl() {
            return self.impl_fields(hir, ast, id, 0)
        }
        if kind == hir_item_kind_extend() {
            return self.impl_fields(hir, ast, id, 1)
        }
        if kind == hir_item_kind_type_alias() {
            return self.type_alias_fields(hir, ast, id)
        }
        if kind == hir_item_kind_extern_block() {
            return self.extern_block_fields(hir, ast, id)
        }
        return 0
    }

    /// `Function` fields (also used for trait methods and extern functions).
    fn function_fields(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_item()
        self.visible(hir, arena, id)
        self.bool_byte(hir_entry_has_flag(hir, arena, id, hir_flag_async()))
        self.bool_byte(hir_entry_has_flag(hir, arena, id, hir_flag_unsafe()))
        let abi: String = self.item_str(hir, id, hir_item_slot_abi())
        self.opt_str(abi)
        free_string(abi)
        let generic_first: Int = self.item_payload(hir, id, hir_item_slot_generic_first())
        let generic_count: Int = self.item_payload(hir, id, hir_item_slot_generic_count())
        self.generic_records(hir, ast, generic_first, generic_count)
        let name: String = self.item_str(hir, id, hir_item_slot_name())
        self.str_bytes(name)
        free_string(name)
        let start: Int = self.item_payload(hir, id, hir_item_slot_name_start())
        let end: Int = self.item_payload(hir, id, hir_item_slot_name_end())
        self.span(start, end)
        let param_first: Int = self.item_payload(hir, id, hir_item_slot_param_first())
        let param_count: Int = self.item_payload(hir, id, hir_item_slot_param_count())
        self.param_records(hir, param_first, param_count)
        let ret: Int = self.item_payload(hir, id, hir_item_slot_ret_ty())
        self.opt_id(ret)
        let where_first: Int = self.item_payload(hir, id, hir_item_slot_where_first())
        let where_count: Int = self.item_payload(hir, id, hir_item_slot_where_count())
        self.where_records(hir, ast, where_first, where_count)
        let body: Int = self.item_payload(hir, id, hir_item_slot_body())
        return self.opt_id(body)
    }

    /// `Global` fields (`Const` / `Static`).
    fn global_fields(var self, hir: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_item()
        self.visible(hir, arena, id)
        let name: String = self.item_str(hir, id, hir_item_slot_name())
        self.str_bytes(name)
        free_string(name)
        let start: Int = self.item_payload(hir, id, hir_item_slot_name_start())
        let end: Int = self.item_payload(hir, id, hir_item_slot_name_end())
        self.span(start, end)
        let ty: Int = self.item_payload(hir, id, hir_item_slot_value_ty())
        self.req_id(ty)
        let value: Int = self.item_payload(hir, id, hir_item_slot_value_expr())
        return self.req_id(value)
    }

    /// `Struct` fields.
    fn struct_fields(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_item()
        self.visible(hir, arena, id)
        self.bool_byte(hir_entry_has_flag(hir, arena, id, hir_flag_extern()))
        self.bool_byte(hir_entry_has_flag(hir, arena, id, hir_flag_data()))
        return self.type_named_fields(hir, ast, id)
    }

    /// `name`, `name_span`, generics and field records; shared by structs,
    /// traits and enums (the caller writes the leading flags).
    fn type_named_fields(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let name: String = self.item_str(hir, id, hir_item_slot_name())
        self.str_bytes(name)
        free_string(name)
        let start: Int = self.item_payload(hir, id, hir_item_slot_name_start())
        let end: Int = self.item_payload(hir, id, hir_item_slot_name_end())
        self.span(start, end)
        let generic_first: Int = self.item_payload(hir, id, hir_item_slot_generic_first())
        let generic_count: Int = self.item_payload(hir, id, hir_item_slot_generic_count())
        self.generic_records(hir, ast, generic_first, generic_count)
        let field_first: Int = self.item_payload(hir, id, hir_item_slot_field_first())
        let field_count: Int = self.item_payload(hir, id, hir_item_slot_field_count())
        return self.field_records(hir, field_first, field_count)
    }

    /// Inline function records: trait methods, impl/extend methods and the
    /// functions of an extern block. The reference format writes the full
    /// `Function` value (its own span included) for every element.
    fn method_records(var self, hir: *mut U8, ast: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let method: Int = hir_pool_get(hir, first + index)
            let arena: Int = hir_arena_item()
            let start: Int = self.item_decl_start(hir, arena, method)
            let end: Int = hir_entry_end(hir, arena, method)
            self.span(start, end)
            self.function_fields(hir, ast, method)
            index = index + 1
        }
        return 0
    }

    /// `Trait` fields.
    fn trait_fields(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let name: String = self.item_str(hir, id, hir_item_slot_name())
        self.str_bytes(name)
        free_string(name)
        let start: Int = self.item_payload(hir, id, hir_item_slot_name_start())
        let end: Int = self.item_payload(hir, id, hir_item_slot_name_end())
        self.span(start, end)
        let generic_first: Int = self.item_payload(hir, id, hir_item_slot_generic_first())
        let generic_count: Int = self.item_payload(hir, id, hir_item_slot_generic_count())
        self.generic_records(hir, ast, generic_first, generic_count)
        let method_first: Int = self.item_payload(hir, id, hir_item_slot_method_first())
        let method_count: Int = self.item_payload(hir, id, hir_item_slot_method_count())
        return self.method_records(hir, ast, method_first, method_count)
    }

    /// `Enum` fields.
    fn enum_fields(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_item()
        self.visible(hir, arena, id)
        self.bool_byte(hir_entry_has_flag(hir, arena, id, hir_flag_extern()))
        let name: String = self.item_str(hir, id, hir_item_slot_name())
        self.str_bytes(name)
        free_string(name)
        let start: Int = self.item_payload(hir, id, hir_item_slot_name_start())
        let end: Int = self.item_payload(hir, id, hir_item_slot_name_end())
        self.span(start, end)
        let generic_first: Int = self.item_payload(hir, id, hir_item_slot_generic_first())
        let generic_count: Int = self.item_payload(hir, id, hir_item_slot_generic_count())
        self.generic_records(hir, ast, generic_first, generic_count)
        let variant_first: Int = self.item_payload(hir, id, hir_item_slot_variant_first())
        let variant_count: Int = self.item_payload(hir, id, hir_item_slot_variant_count())
        return self.variant_records(hir, variant_first, variant_count)
    }

    /// `Impl` (`is_extend == 0`) / `Extend` (`is_extend == 1`) fields.
    fn impl_fields(var self, hir: *mut U8, ast: *mut U8, id: Int, is_extend: Int) -> Int {
        let generic_first: Int = self.item_payload(hir, id, hir_item_slot_generic_first())
        let generic_count: Int = self.item_payload(hir, id, hir_item_slot_generic_count())
        self.generic_records(hir, ast, generic_first, generic_count)
        if is_extend == 0 {
            let trait_ty: Int = self.item_payload(hir, id, hir_item_slot_trait_ty())
            self.opt_id(trait_ty)
        }
        let target: Int = self.item_payload(hir, id, hir_item_slot_target_ty())
        self.req_id(target)
        let where_first: Int = self.item_payload(hir, id, hir_item_slot_where_first())
        let where_count: Int = self.item_payload(hir, id, hir_item_slot_where_count())
        self.where_records(hir, ast, where_first, where_count)
        let method_first: Int = self.item_payload(hir, id, hir_item_slot_method_first())
        let method_count: Int = self.item_payload(hir, id, hir_item_slot_method_count())
        return self.method_records(hir, ast, method_first, method_count)
    }

    /// `TypeAlias` fields.
    fn type_alias_fields(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_item()
        self.visible(hir, arena, id)
        self.bool_byte(hir_entry_has_flag(hir, arena, id, hir_flag_opaque()))
        let name: String = self.item_str(hir, id, hir_item_slot_name())
        self.str_bytes(name)
        free_string(name)
        let start: Int = self.item_payload(hir, id, hir_item_slot_name_start())
        let end: Int = self.item_payload(hir, id, hir_item_slot_name_end())
        self.span(start, end)
        let generic_first: Int = self.item_payload(hir, id, hir_item_slot_generic_first())
        let generic_count: Int = self.item_payload(hir, id, hir_item_slot_generic_count())
        self.generic_records(hir, ast, generic_first, generic_count)
        let ty: Int = self.item_payload(hir, id, hir_item_slot_value_ty())
        return self.req_id(ty)
    }

    /// `ExternBlock` fields.
    fn extern_block_fields(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_item()
        self.visible(hir, arena, id)
        let abi: String = self.item_str(hir, id, hir_item_slot_abi())
        self.str_bytes(abi)
        free_string(abi)
        let method_first: Int = self.item_payload(hir, id, hir_item_slot_method_first())
        let method_count: Int = self.item_payload(hir, id, hir_item_slot_method_count())
        return self.method_records(hir, ast, method_first, method_count)
    }

    // ---- HIR arena entries ---------------------------------------------

    /// One `ArrayLen` value: `u8` kind tag then the known length or the
    /// generic parameter name. The kind slot stores `0` (none), `1` (known) or
    /// `2` (generic), mirroring `hir_array_len_*`.
    fn array_len_value(var self, hir: *mut U8, kind: Int, value: Int) -> Int {
        if kind == hir_array_len_known() {
            self.u8(0)
            return self.u64(value)
        }
        self.u8(1)
        var text: String = empty()
        if value >= 0 {
            text = hir_string_copy(hir, value)
        }
        self.str_bytes(text)
        free_string(text)
        return 0
    }

    /// A length-prefixed run of arena ids.
    fn id_run(var self, hir: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let item: Int = hir_pool_get(hir, first + index)
            self.req_id(item)
            index = index + 1
        }
        return 0
    }

    /// One `Type` arena entry: span, tag, then the variant fields.
    fn type_entry(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_type()
        let start: Int = hir_entry_start(hir, arena, id)
        let end: Int = hir_entry_end(hir, arena, id)
        self.span(start, end)
        let kind: Int = hir_entry_kind(hir, arena, id)
        self.u8(kind - 1)
        if kind == hir_type_kind_pointer() {
            let is_const: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_pointer_const())
            self.bool_byte(is_const)
            let inner: Int = hir_entry_payload(hir, arena, id, hir_type_slot_inner())
            return self.req_id(inner)
        }
        if kind == hir_type_kind_array() {
            let element: Int = hir_entry_payload(hir, arena, id, hir_type_slot_element())
            self.req_id(element)
            let len_kind: Int = hir_entry_payload(hir, arena, id, hir_type_slot_len_kind())
            let len_value: Int = hir_entry_payload(hir, arena, id, hir_type_slot_len_value())
            return self.array_len_value(hir, len_kind, len_value)
        }
        if kind == hir_type_kind_named() {
            let path: Int = hir_entry_payload(hir, arena, id, hir_type_slot_path())
            self.ast_path(ast, path)
            let arg_first: Int = hir_entry_payload(hir, arena, id, hir_type_slot_arg_first())
            let arg_count: Int = hir_entry_payload(hir, arena, id, hir_type_slot_arg_count())
            return self.id_run(hir, arg_first, arg_count)
        }
        if kind == hir_type_kind_tuple() {
            let item_first: Int = hir_entry_payload(hir, arena, id, hir_type_slot_item_first())
            let item_count: Int = hir_entry_payload(hir, arena, id, hir_type_slot_item_count())
            return self.id_run(hir, item_first, item_count)
        }
        let arg_first: Int = hir_entry_payload(hir, arena, id, hir_type_slot_arg_first())
        let arg_count: Int = hir_entry_payload(hir, arena, id, hir_type_slot_arg_count())
        self.id_run(hir, arg_first, arg_count)
        let ret: Int = hir_entry_payload(hir, arena, id, hir_type_slot_ret())
        return self.req_id(ret)
    }

    /// One `Block` arena entry.
    fn block_entry(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_block()
        let start: Int = hir_entry_start(hir, arena, id)
        let end: Int = hir_entry_end(hir, arena, id)
        self.span(start, end)
        let stmt_first: Int = hir_entry_payload(hir, arena, id, hir_block_slot_stmt_first())
        let stmt_count: Int = hir_entry_payload(hir, arena, id, hir_block_slot_stmt_count())
        self.id_run(hir, stmt_first, stmt_count)
        let tail: Int = hir_entry_payload(hir, arena, id, hir_block_slot_tail())
        return self.opt_id(tail)
    }

    /// One `Stmt` arena entry.
    fn stmt_entry(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_stmt()
        let start: Int = hir_entry_start(hir, arena, id)
        let end: Int = hir_entry_end(hir, arena, id)
        self.span(start, end)
        let kind: Int = hir_entry_kind(hir, arena, id)
        self.u8(kind - 1)
        if kind == hir_stmt_kind_let() {
            let mutable: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_mutable())
            self.bool_byte(mutable)
            let pattern: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_pattern())
            self.req_id(pattern)
            let ty: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_ty())
            self.opt_id(ty)
            let value: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_value())
            return self.req_id(value)
        }
        if kind == hir_stmt_kind_return() {
            let value: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_value())
            return self.opt_id(value)
        }
        if kind == hir_stmt_kind_defer() {
            let expr: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_expr())
            return self.req_id(expr)
        }
        if kind == hir_stmt_kind_break() {
            return 0
        }
        if kind == hir_stmt_kind_continue() {
            return 0
        }
        if kind == hir_stmt_kind_while() {
            let condition: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_condition())
            self.req_id(condition)
            let body: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_body())
            return self.req_id(body)
        }
        if kind == hir_stmt_kind_loop() {
            let body: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_body())
            return self.req_id(body)
        }
        if kind == hir_stmt_kind_for() {
            let is_await: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_for_await())
            self.bool_byte(is_await)
            let pattern: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_pattern())
            self.req_id(pattern)
            let iterable: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_iterable())
            self.req_id(iterable)
            let body: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_body())
            return self.req_id(body)
        }
        let expr: Int = hir_entry_payload(hir, arena, id, hir_stmt_slot_expr())
        self.req_id(expr)
        let terminated: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_terminated())
        return self.bool_byte(terminated)
    }

    /// One `PatternField` inline record run.
    fn pattern_field_records(var self, hir: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_patfield_width()
            let name: String = self.inline_str(hir, base, hir_patfield_slot_name())
            self.str_bytes(name)
            free_string(name)
            let start: Int = hir_inline_get(hir, base, hir_patfield_slot_name_start())
            let end: Int = hir_inline_get(hir, base, hir_patfield_slot_name_end())
            self.span(start, end)
            let pattern: Int = hir_inline_get(hir, base, hir_patfield_slot_pattern())
            self.req_id(pattern)
            let flags: Int = hir_inline_get(hir, base, hir_patfield_slot_flags())
            self.bool_byte((flags & hir_flag_shorthand()) != 0)
            index = index + 1
        }
        return 0
    }

    /// One `Pattern` arena entry.
    fn pattern_entry(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_pattern()
        let start: Int = hir_entry_start(hir, arena, id)
        let end: Int = hir_entry_end(hir, arena, id)
        self.span(start, end)
        let kind: Int = hir_entry_kind(hir, arena, id)
        self.u8(kind - 1)
        if kind == hir_pattern_kind_binding() {
            let local: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_local())
            return self.req_id(local)
        }
        if kind == hir_pattern_kind_tuple() {
            let first: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_item_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_item_count())
            return self.id_run(hir, first, count)
        }
        if kind == hir_pattern_kind_array() {
            let first: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_item_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_item_count())
            return self.id_run(hir, first, count)
        }
        if kind == hir_pattern_kind_path() {
            let path: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_path())
            return self.ast_path(ast, path)
        }
        if kind == hir_pattern_kind_tuple_struct() {
            let path: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_path())
            self.ast_path(ast, path)
            let first: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_item_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_item_count())
            return self.id_run(hir, first, count)
        }
        if kind == hir_pattern_kind_struct() {
            let path: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_path())
            self.ast_path(ast, path)
            let first: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_field_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_pattern_slot_field_count())
            self.pattern_field_records(hir, first, count)
            let has_rest: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_has_rest())
            return self.bool_byte(has_rest)
        }
        if kind == hir_pattern_kind_integer() {
            let text: String = self.payload_str(hir, arena, id, hir_pattern_slot_text())
            self.str_bytes(text)
            free_string(text)
            return 0
        }
        if kind == hir_pattern_kind_string() {
            let text: String = self.payload_str(hir, arena, id, hir_pattern_slot_text())
            self.str_bytes(text)
            free_string(text)
            return 0
        }
        if kind == hir_pattern_kind_bool() {
            let value: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_bool_value())
            return self.bool_byte(value)
        }
        if kind == hir_pattern_kind_none() {
            return 0
        }
        return 0
    }

    /// One `StructLiteralField` inline record run.
    fn literal_field_records(var self, hir: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_litfield_width()
            let name: String = self.inline_str(hir, base, hir_litfield_slot_name())
            self.str_bytes(name)
            free_string(name)
            let start: Int = hir_inline_get(hir, base, hir_litfield_slot_name_start())
            let end: Int = hir_inline_get(hir, base, hir_litfield_slot_name_end())
            self.span(start, end)
            let value: Int = hir_inline_get(hir, base, hir_litfield_slot_value())
            self.req_id(value)
            let flags: Int = hir_inline_get(hir, base, hir_litfield_slot_flags())
            self.bool_byte((flags & hir_flag_shorthand()) != 0)
            index = index + 1
        }
        return 0
    }

    /// One `CallArg` inline record run.
    fn call_arg_records(var self, hir: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_call_arg_width()
            let kind: Int = hir_inline_get(hir, base, hir_call_arg_slot_kind())
            if kind == hir_call_arg_named() {
                self.u8(1)
                let name: String = self.inline_str(hir, base, hir_call_arg_slot_name())
                self.str_bytes(name)
                free_string(name)
                let start: Int = hir_inline_get(hir, base, hir_call_arg_slot_name_start())
                let end: Int = hir_inline_get(hir, base, hir_call_arg_slot_name_end())
                self.span(start, end)
            } else {
                self.u8(0)
            }
            let value: Int = hir_inline_get(hir, base, hir_call_arg_slot_value())
            self.req_id(value)
            index = index + 1
        }
        return 0
    }

    /// One `MatchArm` inline record run.
    fn match_arm_records(var self, hir: *mut U8, first: Int, count: Int) -> Int {
        self.u32(count)
        var index: Int = 0
        while index < count {
            let base: Int = first + index * hir_arm_width()
            let pattern: Int = hir_inline_get(hir, base, hir_arm_slot_pattern())
            self.req_id(pattern)
            let guard: Int = hir_inline_get(hir, base, hir_arm_slot_guard())
            self.opt_id(guard)
            let body: Int = hir_inline_get(hir, base, hir_arm_slot_body())
            self.req_id(body)
            index = index + 1
        }
        return 0
    }

    /// One `Expr` arena entry.
    fn expr_entry(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_expr()
        let start: Int = hir_entry_start(hir, arena, id)
        let end: Int = hir_entry_end(hir, arena, id)
        self.span(start, end)
        let kind: Int = hir_entry_kind(hir, arena, id)
        self.u8(kind - 1)
        if kind == hir_expr_kind_name() {
            let text: String = self.payload_str(hir, arena, id, hir_expr_slot_name())
            self.str_bytes(text)
            free_string(text)
            return 0
        }
        if kind == hir_expr_kind_integer() {
            let text: String = self.payload_str(hir, arena, id, hir_expr_slot_text())
            self.str_bytes(text)
            free_string(text)
            return 0
        }
        if kind == hir_expr_kind_string() {
            let text: String = self.payload_str(hir, arena, id, hir_expr_slot_text())
            self.str_bytes(text)
            free_string(text)
            let format: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_format_string())
            return self.bool_byte(format)
        }
        if kind == hir_expr_kind_bool() {
            let value: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_bool_value())
            return self.bool_byte(value)
        }
        if kind == hir_expr_kind_none() {
            return 0
        }
        if kind == hir_expr_kind_tuple() {
            let first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_count())
            return self.id_run(hir, first, count)
        }
        if kind == hir_expr_kind_array() {
            let first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_count())
            return self.id_run(hir, first, count)
        }
        if kind == hir_expr_kind_repeat_array() {
            let value: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_path())
            self.req_id(value)
            let len_kind: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_len_kind())
            let len_value: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_len_value())
            self.array_len_value(hir, len_kind, len_value)
            let len_start: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_len_start())
            let len_end: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_len_end())
            return self.span(len_start, len_end)
        }
        if kind == hir_expr_kind_block() {
            let block: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_block())
            return self.req_id(block)
        }
        if kind == hir_expr_kind_unsafe() {
            let block: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_block())
            return self.req_id(block)
        }
        if kind == hir_expr_kind_go() {
            let inner: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            return self.req_id(inner)
        }
        if kind == hir_expr_kind_scope() {
            let block: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_block())
            return self.req_id(block)
        }
        if kind == hir_expr_kind_if() {
            let condition: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            self.req_id(condition)
            let then_block: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_block())
            self.req_id(then_block)
            let else_first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_first())
            if else_first < 0 {
                return self.opt_id(-1)
            }
            let else_expr: Int = hir_pool_get(hir, else_first)
            return self.opt_id(else_expr)
        }
        if kind == hir_expr_kind_match() {
            let value: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            self.req_id(value)
            let first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_arm_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_arm_count())
            return self.match_arm_records(hir, first, count)
        }
        if kind == hir_expr_kind_closure() {
            let is_move: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_move_closure())
            self.bool_byte(is_move)
            let first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_count())
            self.id_run(hir, first, count)
            let body: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            return self.req_id(body)
        }
        if kind == hir_expr_kind_call() {
            let callee: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            self.req_id(callee)
            let first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_arg_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_arg_count())
            return self.call_arg_records(hir, first, count)
        }
        if kind == hir_expr_kind_member() {
            let object: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            self.req_id(object)
            let field: String = self.payload_str(hir, arena, id, hir_expr_slot_field())
            self.str_bytes(field)
            free_string(field)
            let field_start: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_field_start())
            let field_end: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_field_end())
            return self.span(field_start, field_end)
        }
        if kind == hir_expr_kind_bracket() {
            let target: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            self.req_id(target)
            let first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_count())
            return self.id_run(hir, first, count)
        }
        if kind == hir_expr_kind_struct_literal() {
            let path: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_path())
            self.ast_path(ast, path)
            let first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_field_first())
            let count: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_field_count())
            return self.literal_field_records(hir, first, count)
        }
        if kind == hir_expr_kind_binary() {
            let left: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            self.req_id(left)
            let op: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_op())
            self.u8(op - 1)
            let right_first: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_list_first())
            let right: Int = hir_pool_get(hir, right_first)
            return self.req_id(right)
        }
        if kind == hir_expr_kind_unary() {
            let op: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_op())
            self.u8(op - 1)
            let operand: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            return self.req_id(operand)
        }
        if kind == hir_expr_kind_question() {
            let inner: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            return self.req_id(inner)
        }
        if kind == hir_expr_kind_cast() {
            let inner: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_left())
            self.req_id(inner)
            let ty: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_ty())
            return self.req_id(ty)
        }
        let ty: Int = hir_entry_payload(hir, arena, id, hir_expr_slot_ty())
        self.req_id(ty)
        let is_align: Bool = hir_entry_has_flag(hir, arena, id, hir_flag_is_align())
        return self.bool_byte(is_align)
    }

    /// One `Local` arena entry.
    fn local_entry(var self, hir: *mut U8, ast: *mut U8, id: Int) -> Int {
        let arena: Int = hir_arena_local()
        let start: Int = hir_entry_start(hir, arena, id)
        let end: Int = hir_entry_end(hir, arena, id)
        let name_id: Int = hir_entry_payload(hir, arena, id, hir_local_slot_name())
        var name: String = empty()
        if name_id >= 0 {
            name = hir_string_copy(hir, name_id)
        }
        self.str_bytes(name)
        free_string(name)
        self.span(start, end)
        let ty: Int = hir_entry_payload(hir, arena, id, hir_local_slot_ty())
        return self.opt_id(ty)
    }

    /// A string payload slot copied out of the arena.
    fn payload_str(var self, hir: *mut U8, arena: Int, id: Int, slot: Int) -> String {
        let string_id: Int = hir_entry_payload(hir, arena, id, slot)
        if string_id < 0 {
            return empty()
        }
        return hir_string_copy(hir, string_id)
    }
}

/// An owned empty string.
fn empty() -> String {
    return ""
}

/// Builds the HIR payload body: version, arena sizes, package/uses/diagnostics,
/// item ids and then every arena entry in id order.
fn hir_payload(hir: *mut U8, ast: *mut U8) -> String {
    var writer: Line = line_new()
    writer.u16(HIR_WIRE_VERSION)
    writer.u32(hir_module_items_count(hir))
    writer.u32(hir_entry_len(hir, hir_arena_type()))
    writer.u32(hir_entry_len(hir, hir_arena_block()))
    writer.u32(hir_entry_len(hir, hir_arena_stmt()))
    writer.u32(hir_entry_len(hir, hir_arena_pattern()))
    writer.u32(hir_entry_len(hir, hir_arena_expr()))
    writer.u32(hir_entry_len(hir, hir_arena_local()))
    let package_id: Int = hir_module_package(hir)
    if package_id < 0 {
        writer.u8(0)
    } else {
        writer.u8(1)
        writer.ast_package(ast, package_id)
    }
    writer.u32(hir_module_uses_count(hir))
    var index: Int = 0
    while index < hir_module_uses_count(hir) {
        let use_decl: Int = hir_module_use_at(hir, index)
        writer.ast_use_decl(ast, use_decl)
        index = index + 1
    }
    writer.u32(hir_module_diag_count(hir))
    index = 0
    while index < hir_module_diag_count(hir) {
        let kind: Int = hir_module_diag_kind(hir, index)
        writer.u8(kind - 1)
        writer.span(hir_module_diag_start(hir, index), hir_module_diag_end(hir, index))
        index = index + 1
    }
    writer.u32(hir_module_items_count(hir))
    index = 0
    while index < hir_module_items_count(hir) {
        let item: Int = hir_module_item_at(hir, index)
        writer.req_id(item)
        index = index + 1
    }
    index = 0
    while index < hir_module_items_count(hir) {
        let item: Int = hir_module_item_at(hir, index)
        writer.item(hir, ast, item)
        index = index + 1
    }
    index = 0
    while index < hir_entry_len(hir, hir_arena_type()) {
        writer.type_entry(hir, ast, index)
        index = index + 1
    }
    index = 0
    while index < hir_entry_len(hir, hir_arena_block()) {
        writer.block_entry(hir, ast, index)
        index = index + 1
    }
    index = 0
    while index < hir_entry_len(hir, hir_arena_stmt()) {
        writer.stmt_entry(hir, ast, index)
        index = index + 1
    }
    index = 0
    while index < hir_entry_len(hir, hir_arena_pattern()) {
        writer.pattern_entry(hir, ast, index)
        index = index + 1
    }
    index = 0
    while index < hir_entry_len(hir, hir_arena_expr()) {
        writer.expr_entry(hir, ast, index)
        index = index + 1
    }
    index = 0
    while index < hir_entry_len(hir, hir_arena_local()) {
        writer.local_entry(hir, ast, index)
        index = index + 1
    }
    return writer.finish()
}

/// Writes the fixed QFW header around `payload`: magic, stage, format version,
/// the 32 raw bytes of the source digest, then the payload length and body.
pub fn hir_qfw_file(hir: *mut U8, ast: *mut U8, source: String) -> String {
    let payload: String = hir_payload(hir, ast)
    var writer: Line = line_new()
    writer.u8(QFW_MAGIC_0)
    writer.u8(QFW_MAGIC_1)
    writer.u8(QFW_MAGIC_2)
    writer.u8(QFW_MAGIC_3)
    writer.u8(QFW_STAGE_HIR)
    writer.u16(QFW_FORMAT_VERSION)
    let digest: String = sha256_hex(source)
    var index: Int = 0
    while index < 64 {
        let high: Int = hex_nibble(byte_or(digest, index))
        let low: Int = hex_nibble(byte_or(digest, index + 1))
        writer.u8((high << 4) | low)
        index = index + 2
    }
    free_string(digest)
    writer.u32(payload.len())
    writer.raw_text(payload)
    free_string(payload)
    return writer.finish()
}

/// Runs the self-hosted frontend on `source` and returns the QFW HIR envelope
/// as a caller-owned string; an empty string means the source failed to parse
/// (the normal `--stage hir` path already reports those diagnostics).
pub fn hir_qfw_for_source(source: String, interface_mode: Bool) -> String {
    let parser: *mut U8 = parser_new(source, interface_mode)
    parser_run(parser)
    if !parser_ok(parser) {
        parser_free(parser)
        return ""
    }
    let ast: *mut U8 = parser_arena(parser)
    let hir: *mut U8 = lower_module(parser)
    let out: String = hir_qfw_file(hir, ast, source)
    hir_module_free(hir)
    parser_free(parser)
    return out
}

/// Destination path for a QFW file: `<dir>/<relative>` with every `/` in the
/// relative path turned into `_`, suffixed with `.qfw`.
pub fn wire_out_path(dir: String, relative: String) -> String {
    var builder: Line = line_new()
    builder.text(dir)
    builder.byte(ASCII_SLASH)
    var index: Int = 0
    while index < relative.len() {
        var byte: Int = byte_or(relative, index)
        if byte == ASCII_SLASH {
            byte = ASCII_UNDERSCORE
        }
        builder.byte(byte)
        index = index + 1
    }
    builder.text(".qfw")
    return builder.finish()
}

// ---- AST envelope ----------------------------------------------------------

/// Stage byte of an AST payload (`ql_ast::wire::STAGE_AST`).
const QFW_STAGE_AST: Int = 1

/// AST payload layout version (`u16`).
const AST_WIRE_VERSION: Int = 1

// `AstNodeKind` reference indices (`ast.ql` `kind_order`). Dispatch uses these
// integers so the encoder never allocates a kind-name string on the hot path.
const AST_KIND_FUNCTION: Int = 5
const AST_KIND_PARAM_REGULAR: Int = 6
const AST_KIND_PARAM_RECEIVER: Int = 7
const AST_KIND_GENERIC_PARAM: Int = 8
const AST_KIND_WHERE_PREDICATE: Int = 9
const AST_KIND_CONST: Int = 10
const AST_KIND_STATIC: Int = 11
const AST_KIND_STRUCT: Int = 12
const AST_KIND_FIELD: Int = 13
const AST_KIND_ENUM: Int = 14
const AST_KIND_ENUM_VARIANT: Int = 15
const AST_KIND_TRAIT: Int = 16
const AST_KIND_IMPL: Int = 17
const AST_KIND_EXTEND: Int = 18
const AST_KIND_TYPE_ALIAS: Int = 19
const AST_KIND_EXTERN_BLOCK: Int = 20
const AST_KIND_TYPE_POINTER: Int = 21
const AST_KIND_TYPE_ARRAY: Int = 22
const AST_KIND_TYPE_NAMED: Int = 23
const AST_KIND_TYPE_TUPLE: Int = 24
const AST_KIND_TYPE_CALLABLE: Int = 25
const AST_KIND_BLOCK: Int = 26
const AST_KIND_STMT_LET: Int = 27
const AST_KIND_STMT_RETURN: Int = 28
const AST_KIND_STMT_DEFER: Int = 29
const AST_KIND_STMT_BREAK: Int = 30
const AST_KIND_STMT_CONTINUE: Int = 31
const AST_KIND_STMT_WHILE: Int = 32
const AST_KIND_STMT_LOOP: Int = 33
const AST_KIND_STMT_FOR: Int = 34
const AST_KIND_STMT_EXPR: Int = 35
const AST_KIND_EXPR_NAME: Int = 36
const AST_KIND_EXPR_INTEGER: Int = 37
const AST_KIND_EXPR_STRING: Int = 38
const AST_KIND_EXPR_BOOL: Int = 39
const AST_KIND_EXPR_NONE: Int = 40
const AST_KIND_EXPR_TUPLE: Int = 41
const AST_KIND_EXPR_ARRAY: Int = 42
const AST_KIND_EXPR_REPEAT_ARRAY: Int = 43
const AST_KIND_EXPR_BLOCK: Int = 44
const AST_KIND_EXPR_UNSAFE: Int = 45
const AST_KIND_EXPR_GO: Int = 46
const AST_KIND_EXPR_SCOPE: Int = 47
const AST_KIND_EXPR_IF: Int = 48
const AST_KIND_EXPR_MATCH: Int = 49
const AST_KIND_EXPR_CLOSURE: Int = 50
const AST_KIND_EXPR_CALL: Int = 51
const AST_KIND_EXPR_MEMBER: Int = 52
const AST_KIND_EXPR_BRACKET: Int = 53
const AST_KIND_EXPR_STRUCT_LITERAL: Int = 54
const AST_KIND_EXPR_BINARY: Int = 55
const AST_KIND_EXPR_UNARY: Int = 56
const AST_KIND_EXPR_QUESTION: Int = 57
const AST_KIND_EXPR_CAST: Int = 58
const AST_KIND_EXPR_SIZE_OF: Int = 59
const AST_KIND_MATCH_ARM: Int = 60
const AST_KIND_CALL_ARG_POSITIONAL: Int = 61
const AST_KIND_CALL_ARG_NAMED: Int = 62
const AST_KIND_STRUCT_LITERAL_FIELD: Int = 63
const AST_KIND_CLOSURE_PARAM: Int = 64
const AST_KIND_PATTERN_NAME: Int = 65
const AST_KIND_PATTERN_OR: Int = 66
const AST_KIND_PATTERN_TUPLE: Int = 67
const AST_KIND_PATTERN_ARRAY: Int = 68
const AST_KIND_PATTERN_PATH: Int = 69
const AST_KIND_PATTERN_TUPLE_STRUCT: Int = 70
const AST_KIND_PATTERN_STRUCT: Int = 71
const AST_KIND_PATTERN_INTEGER: Int = 72
const AST_KIND_PATTERN_RANGE: Int = 73
const AST_KIND_PATTERN_STRING: Int = 74
const AST_KIND_PATTERN_BOOL: Int = 75
const AST_KIND_PATTERN_NONE: Int = 76
const AST_KIND_PATTERN_WILDCARD: Int = 77
const AST_KIND_PATTERN_FIELD: Int = 78

/// Receiver code (`ParamReceiver` detail) to QFW byte: `readonly` = 0 … `shared`
/// = 4 (`ql_ast::ReceiverKind` order).
fn ast_receiver_code(detail: Int) -> Int {
    return detail - 1
}

// Child-record shapes used by `ast_children` / `ast_child` (not wire tags).
const AST_CHILD_TYPE: Int = 0
const AST_CHILD_EXPR: Int = 1
const AST_CHILD_PATTERN: Int = 2
const AST_CHILD_GENERIC: Int = 3
const AST_CHILD_WHERE: Int = 4
const AST_CHILD_FIELD: Int = 5
const AST_CHILD_VARIANT: Int = 6
const AST_CHILD_FUNCTION: Int = 7
const AST_CHILD_PARAM: Int = 8
const AST_CHILD_PATH: Int = 9

extend Line {
    // ---- AST field helpers ---------------------------------------------

    /// A flag bit of `id` as the QFW `bool` byte.
    fn ast_flag(var self, ast: *mut U8, id: Int, flag: Int) -> Int {
        return self.bool_byte(arena_node_has_flag(ast, id, flag))
    }

    /// The `Visibility` byte of `id`.
    fn ast_vis(var self, ast: *mut U8, id: Int) -> Int {
        return self.ast_flag(ast, id, flag_public())
    }

    /// An optional child `TypeExpr`: tag byte, then the type.
    fn ast_opt_type(var self, ast: *mut U8, id: Int, label: String) -> Int {
        let child: Int = child_exact(ast, id, label)
        if child < 0 {
            return self.u8(0)
        }
        self.u8(1)
        return self.ast_type(ast, child)
    }

    /// A required child `TypeExpr`.
    fn ast_req_type(var self, ast: *mut U8, id: Int, label: String) -> Int {
        return self.ast_type(ast, child_exact(ast, id, label))
    }

    /// An optional child `Expr`: tag byte, then the expression.
    fn ast_opt_expr(var self, ast: *mut U8, id: Int, label: String) -> Int {
        let child: Int = child_exact(ast, id, label)
        if child < 0 {
            return self.u8(0)
        }
        self.u8(1)
        return self.ast_expr(ast, child)
    }

    /// A required child `Expr`.
    fn ast_req_expr(var self, ast: *mut U8, id: Int, label: String) -> Int {
        return self.ast_expr(ast, child_exact(ast, id, label))
    }

    /// A required child `Block`.
    fn ast_req_block(var self, ast: *mut U8, id: Int, label: String) -> Int {
        return self.ast_block(ast, child_exact(ast, id, label))
    }

    /// A required child `Pattern`.
    fn ast_req_pattern(var self, ast: *mut U8, id: Int, label: String) -> Int {
        return self.ast_pattern(ast, child_exact(ast, id, label))
    }

    /// An optional child `Pattern`: tag byte, then the pattern.
    fn ast_opt_pattern(var self, ast: *mut U8, id: Int, label: String) -> Int {
        let child: Int = child_exact(ast, id, label)
        if child < 0 {
            return self.u8(0)
        }
        self.u8(1)
        return self.ast_pattern(ast, child)
    }

    /// A `name_span` taken from the main span (records whose stored name span
    /// is the node span itself).
    fn ast_main_span(var self, ast: *mut U8, id: Int) -> Int {
        let start: Int = arena_node_span_start(ast, id)
        let end: Int = arena_node_span_end(ast, id)
        return self.span(start, end)
    }

    /// A `name_span` taken from the auxiliary span.
    fn ast_aux_span(var self, ast: *mut U8, id: Int) -> Int {
        let start: Int = arena_node_aux_span_start(ast, id)
        let end: Int = arena_node_aux_span_end(ast, id)
        return self.span(start, end)
    }

    // ---- AST structural records ----------------------------------------

    /// One `TypeExpr`: span, tag, then the variant fields.
    fn ast_type(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_main_span(ast, id)
        let kind: Int = arena_node_kind_index(ast, id)
        if kind == AST_KIND_TYPE_POINTER {
            self.u8(0)
            self.ast_flag(ast, id, flag_pointer_const())
            return self.ast_req_type(ast, id, "inner")
        }
        if kind == AST_KIND_TYPE_ARRAY {
            self.u8(1)
            self.ast_req_type(ast, id, "element")
            let len: String = arena_node_text(ast, id)
            self.str_bytes(len)
            free_string(len)
            return 0
        }
        if kind == AST_KIND_TYPE_NAMED {
            self.u8(2)
            self.ast_path(ast, child_exact(ast, id, "path"))
            let total: Int = children_with_prefix(ast, id, "arg.")
            self.u32(total)
            return self.ast_children(ast, id, "arg.", AST_CHILD_TYPE)
        }
        if kind == AST_KIND_TYPE_TUPLE {
            self.u8(3)
            let total: Int = children_with_prefix(ast, id, "item.")
            self.u32(total)
            return self.ast_children(ast, id, "item.", AST_CHILD_TYPE)
        }
        self.u8(4)
        let params: Int = children_with_prefix(ast, id, "param.")
        self.u32(params)
        self.ast_children(ast, id, "param.", AST_CHILD_TYPE)
        return self.ast_req_type(ast, id, "ret")
    }

    /// Repeats `ast_child` for every child whose label starts with `prefix`.
    fn ast_children(var self, ast: *mut U8, id: Int, prefix: String, child_kind: Int) -> Int {
        let total: Int = arena_node_child_count(ast, id)
        var index: Int = 0
        while index < total {
            let label: String = arena_node_child_label(ast, id, index)
            if starts_with_prefix(label, prefix) {
                let child: Int = arena_node_child_at(ast, id, index)
                self.ast_child(ast, child, child_kind)
            }
            free_string(label)
            index = index + 1
        }
        return 0
    }

    /// One child record, dispatched on the AST node kind.
    fn ast_child(var self, ast: *mut U8, id: Int, child_kind: Int) -> Int {
        if child_kind == AST_CHILD_TYPE {
            return self.ast_type(ast, id)
        }
        if child_kind == AST_CHILD_EXPR {
            return self.ast_expr(ast, id)
        }
        if child_kind == AST_CHILD_PATTERN {
            return self.ast_pattern(ast, id)
        }
        if child_kind == AST_CHILD_GENERIC {
            return self.ast_generic_record(ast, id)
        }
        if child_kind == AST_CHILD_WHERE {
            return self.ast_where_record(ast, id)
        }
        if child_kind == AST_CHILD_FIELD {
            return self.ast_field_record(ast, id)
        }
        if child_kind == AST_CHILD_VARIANT {
            return self.ast_variant_record(ast, id)
        }
        if child_kind == AST_CHILD_FUNCTION {
            return self.ast_function_fields(ast, id)
        }
        if child_kind == AST_CHILD_PARAM {
            return self.ast_param_record(ast, id)
        }
        if child_kind == AST_CHILD_PATH {
            return self.ast_path(ast, id)
        }
        if child_kind == AST_CHILD_STMT {
            return self.ast_stmt(ast, id)
        }
        if child_kind == AST_CHILD_PATTERN_FIELD {
            return self.ast_pattern_field_record(ast, id)
        }
        if child_kind == AST_CHILD_MATCH_ARM {
            return self.ast_match_arm(ast, id)
        }
        if child_kind == AST_CHILD_CLOSURE_PARAM {
            return self.ast_closure_param(ast, id)
        }
        if child_kind == AST_CHILD_CALL_ARG {
            return self.ast_call_arg_record(ast, id)
        }
        if child_kind == AST_CHILD_LITERAL_FIELD {
            return self.ast_struct_literal_field_record(ast, id)
        }
        return 0
    }

    /// One `FieldDecl`.
    fn ast_field_record(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_vis(ast, id)
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_main_span(ast, id)
        self.ast_req_type(ast, id, "ty")
        return self.ast_opt_expr(ast, id, "default")
    }

    /// One `EnumVariant`.
    fn ast_variant_record(var self, ast: *mut U8, id: Int) -> Int {
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_main_span(ast, id)
        let detail: Int = arena_node_detail(ast, id)
        if detail == 2 {
            self.u8(1)
            let total: Int = children_with_prefix(ast, id, "tuple.")
            self.u32(total)
            return self.ast_children(ast, id, "tuple.", AST_CHILD_TYPE)
        }
        if detail == 3 {
            self.u8(2)
            let total: Int = children_with_prefix(ast, id, "field.")
            self.u32(total)
            return self.ast_children(ast, id, "field.", AST_CHILD_FIELD)
        }
        return self.u8(0)
    }

    /// One `GenericParam`.
    fn ast_generic_record(var self, ast: *mut U8, id: Int) -> Int {
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_main_span(ast, id)
        let total: Int = children_with_prefix(ast, id, "bound.")
        self.u32(total)
        return self.ast_children(ast, id, "bound.", AST_CHILD_PATH)
    }

    /// One `WherePredicate`.
    fn ast_where_record(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_req_type(ast, id, "target")
        let total: Int = children_with_prefix(ast, id, "bound.")
        self.u32(total)
        return self.ast_children(ast, id, "bound.", AST_CHILD_PATH)
    }

    /// One `Param` (`ParamRegular` or `ParamReceiver`).
    fn ast_param_record(var self, ast: *mut U8, id: Int) -> Int {
        let kind: Int = arena_node_kind_index(ast, id)
        if kind == AST_KIND_PARAM_RECEIVER {
            self.u8(1)
            let detail: Int = arena_node_detail(ast, id)
            self.u8(ast_receiver_code(detail))
            return self.ast_main_span(ast, id)
        }
        self.u8(0)
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_main_span(ast, id)
        self.ast_req_type(ast, id, "ty")
        self.ast_flag(ast, id, flag_borrow())
        return self.ast_opt_expr(ast, id, "default")
    }

    /// The shared body of a `FunctionDecl` (also used for trait methods and
    /// `ExternBlock` functions). A function record starts at its declaration
    /// start (the `fn` keyword), then the fields.
    fn ast_function_fields(var self, ast: *mut U8, id: Int) -> Int {
        // `FunctionDecl.span.start` is the `fn` keyword (node_detail), not the
        // item start: a `pub`/`unsafe` prefix is not part of the declaration span.
        self.span(arena_node_detail(ast, id), arena_node_span_end(ast, id))
        self.ast_vis(ast, id)
        self.ast_flag(ast, id, flag_async())
        self.ast_flag(ast, id, flag_unsafe())
        let abi: String = arena_node_text(ast, id)
        self.opt_str(abi)
        free_string(abi)
        let generics: Int = children_with_prefix(ast, id, "generic.")
        self.u32(generics)
        self.ast_children(ast, id, "generic.", AST_CHILD_GENERIC)
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_aux_span(ast, id)
        let params: Int = children_with_prefix(ast, id, "param.")
        self.u32(params)
        self.ast_children(ast, id, "param.", AST_CHILD_PARAM)
        self.ast_opt_type(ast, id, "ret")
        let wheres: Int = children_with_prefix(ast, id, "where.")
        self.u32(wheres)
        self.ast_children(ast, id, "where.", AST_CHILD_WHERE)
        return self.ast_opt_block(ast, id, "body")
    }

    /// An optional child `Block`: tag byte, then the block.
    fn ast_opt_block(var self, ast: *mut U8, id: Int, label: String) -> Int {
        let child: Int = child_exact(ast, id, label)
        if child < 0 {
            return self.u8(0)
        }
        self.u8(1)
        return self.ast_block(ast, child)
    }

    /// A `Const` / `Static` item (`GlobalDecl`).
    fn ast_global_fields(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_vis(ast, id)
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_aux_span(ast, id)
        self.ast_req_type(ast, id, "ty")
        return self.ast_req_expr(ast, id, "value")
    }

    /// A `StructDecl`.
    fn ast_struct_fields(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_vis(ast, id)
        self.ast_flag(ast, id, flag_extern())
        self.ast_flag(ast, id, flag_data())
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_aux_span(ast, id)
        let generics: Int = children_with_prefix(ast, id, "generic.")
        self.u32(generics)
        self.ast_children(ast, id, "generic.", AST_CHILD_GENERIC)
        let fields: Int = children_with_prefix(ast, id, "field.")
        self.u32(fields)
        return self.ast_children(ast, id, "field.", AST_CHILD_FIELD)
    }

    /// An `EnumDecl`.
    fn ast_enum_fields(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_vis(ast, id)
        self.ast_flag(ast, id, flag_extern())
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_aux_span(ast, id)
        let generics: Int = children_with_prefix(ast, id, "generic.")
        self.u32(generics)
        self.ast_children(ast, id, "generic.", AST_CHILD_GENERIC)
        let variants: Int = children_with_prefix(ast, id, "variant.")
        self.u32(variants)
        return self.ast_children(ast, id, "variant.", AST_CHILD_VARIANT)
    }

    /// A `TraitDecl`.
    fn ast_trait_fields(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_vis(ast, id)
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_aux_span(ast, id)
        let generics: Int = children_with_prefix(ast, id, "generic.")
        self.u32(generics)
        self.ast_children(ast, id, "generic.", AST_CHILD_GENERIC)
        let methods: Int = children_with_prefix(ast, id, "method.")
        self.u32(methods)
        return self.ast_children(ast, id, "method.", AST_CHILD_FUNCTION)
    }

    /// An `ImplBlock` (`is_extend == 0`) or `ExtendBlock` (`is_extend == 1`).
    fn ast_impl_fields(var self, ast: *mut U8, id: Int, is_extend: Int) -> Int {
        let generics: Int = children_with_prefix(ast, id, "generic.")
        self.u32(generics)
        self.ast_children(ast, id, "generic.", AST_CHILD_GENERIC)
        if is_extend == 0 {
            self.ast_opt_type(ast, id, "trait_ty")
        }
        self.ast_req_type(ast, id, "target")
        let wheres: Int = children_with_prefix(ast, id, "where.")
        self.u32(wheres)
        self.ast_children(ast, id, "where.", AST_CHILD_WHERE)
        let methods: Int = children_with_prefix(ast, id, "method.")
        self.u32(methods)
        return self.ast_children(ast, id, "method.", AST_CHILD_FUNCTION)
    }

    /// A `TypeAliasDecl`.
    fn ast_type_alias_fields(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_vis(ast, id)
        self.ast_flag(ast, id, flag_opaque())
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_aux_span(ast, id)
        let generics: Int = children_with_prefix(ast, id, "generic.")
        self.u32(generics)
        self.ast_children(ast, id, "generic.", AST_CHILD_GENERIC)
        return self.ast_req_type(ast, id, "ty")
    }

    /// An `ExternBlock`.
    fn ast_extern_block_fields(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_vis(ast, id)
        let abi: String = arena_node_text(ast, id)
        self.str_bytes(abi)
        free_string(abi)
        let functions: Int = children_with_prefix(ast, id, "function.")
        self.u32(functions)
        return self.ast_children(ast, id, "function.", AST_CHILD_FUNCTION)
    }

    /// One `Item`: span, kind tag, then the per-kind fields.
    fn ast_item(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_main_span(ast, id)
        let kind: Int = arena_node_kind_index(ast, id)
        if kind == AST_KIND_FUNCTION {
            self.u8(0)
            return self.ast_function_fields(ast, id)
        }
        if kind == AST_KIND_CONST {
            self.u8(1)
            return self.ast_global_fields(ast, id)
        }
        if kind == AST_KIND_STATIC {
            self.u8(2)
            return self.ast_global_fields(ast, id)
        }
        if kind == AST_KIND_STRUCT {
            self.u8(3)
            return self.ast_struct_fields(ast, id)
        }
        if kind == AST_KIND_ENUM {
            self.u8(4)
            return self.ast_enum_fields(ast, id)
        }
        if kind == AST_KIND_TRAIT {
            self.u8(5)
            return self.ast_trait_fields(ast, id)
        }
        if kind == AST_KIND_IMPL {
            self.u8(6)
            return self.ast_impl_fields(ast, id, 0)
        }
        if kind == AST_KIND_EXTEND {
            self.u8(7)
            return self.ast_impl_fields(ast, id, 1)
        }
        if kind == AST_KIND_TYPE_ALIAS {
            self.u8(8)
            return self.ast_type_alias_fields(ast, id)
        }
        self.u8(9)
        return self.ast_extern_block_fields(ast, id)
    }
}

// Additional child-record shapes for statements, patterns and expressions.
const AST_CHILD_STMT: Int = 10
const AST_CHILD_PATTERN_FIELD: Int = 11
const AST_CHILD_MATCH_ARM: Int = 12
const AST_CHILD_CLOSURE_PARAM: Int = 13
const AST_CHILD_CALL_ARG: Int = 14
const AST_CHILD_LITERAL_FIELD: Int = 15

extend Line {
    // ---- AST statements --------------------------------------------------

    /// One `Block`.
    fn ast_block(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_main_span(ast, id)
        let stmts: Int = children_with_prefix(ast, id, "stmt.")
        self.u32(stmts)
        self.ast_children(ast, id, "stmt.", AST_CHILD_STMT)
        return self.ast_opt_expr(ast, id, "tail")
    }

    /// One `Stmt`: span, tag, then the variant fields.
    fn ast_stmt(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_main_span(ast, id)
        let kind: Int = arena_node_kind_index(ast, id)
        if kind == AST_KIND_STMT_LET {
            self.u8(0)
            self.ast_flag(ast, id, flag_mutable())
            self.ast_req_pattern(ast, id, "pattern")
            self.ast_opt_type(ast, id, "ty")
            return self.ast_req_expr(ast, id, "value")
        }
        if kind == AST_KIND_STMT_RETURN {
            self.u8(1)
            return self.ast_opt_expr(ast, id, "value")
        }
        if kind == AST_KIND_STMT_DEFER {
            self.u8(2)
            return self.ast_req_expr(ast, id, "expr")
        }
        if kind == AST_KIND_STMT_BREAK {
            return self.u8(3)
        }
        if kind == AST_KIND_STMT_CONTINUE {
            return self.u8(4)
        }
        if kind == AST_KIND_STMT_WHILE {
            self.u8(5)
            self.ast_req_expr(ast, id, "condition")
            return self.ast_req_block(ast, id, "body")
        }
        if kind == AST_KIND_STMT_LOOP {
            self.u8(6)
            return self.ast_req_block(ast, id, "body")
        }
        if kind == AST_KIND_STMT_FOR {
            self.u8(7)
            self.ast_flag(ast, id, flag_for_await())
            self.ast_req_pattern(ast, id, "pattern")
            self.ast_req_expr(ast, id, "iterable")
            return self.ast_req_block(ast, id, "body")
        }
        self.u8(8)
        self.ast_req_expr(ast, id, "expr")
        return self.ast_flag(ast, id, flag_terminated())
    }

    // ---- AST patterns ----------------------------------------------------

    /// One `PatternField`.
    fn ast_pattern_field_record(var self, ast: *mut U8, id: Int) -> Int {
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_main_span(ast, id)
        return self.ast_opt_pattern(ast, id, "pattern")
    }

    /// One `Pattern`: span, tag, then the variant fields.
    fn ast_pattern(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_main_span(ast, id)
        let kind: Int = arena_node_kind_index(ast, id)
        if kind == AST_KIND_PATTERN_NAME {
            self.u8(0)
            let name: String = arena_node_name(ast, id)
            self.str_bytes(name)
            free_string(name)
            return 0
        }
        if kind == AST_KIND_PATTERN_OR {
            self.u8(1)
            let total: Int = children_with_prefix(ast, id, "item.")
            self.u32(total)
            return self.ast_children(ast, id, "item.", AST_CHILD_PATTERN)
        }
        if kind == AST_KIND_PATTERN_TUPLE {
            self.u8(2)
            let total: Int = children_with_prefix(ast, id, "item.")
            self.u32(total)
            return self.ast_children(ast, id, "item.", AST_CHILD_PATTERN)
        }
        if kind == AST_KIND_PATTERN_ARRAY {
            self.u8(3)
            let total: Int = children_with_prefix(ast, id, "item.")
            self.u32(total)
            return self.ast_children(ast, id, "item.", AST_CHILD_PATTERN)
        }
        if kind == AST_KIND_PATTERN_PATH {
            self.u8(4)
            return self.ast_path(ast, child_exact(ast, id, "path"))
        }
        if kind == AST_KIND_PATTERN_TUPLE_STRUCT {
            self.u8(5)
            self.ast_path(ast, child_exact(ast, id, "path"))
            let total: Int = children_with_prefix(ast, id, "item.")
            self.u32(total)
            return self.ast_children(ast, id, "item.", AST_CHILD_PATTERN)
        }
        if kind == AST_KIND_PATTERN_STRUCT {
            self.u8(6)
            self.ast_path(ast, child_exact(ast, id, "path"))
            self.ast_flag(ast, id, flag_rest())
            let total: Int = children_with_prefix(ast, id, "field.")
            self.u32(total)
            return self.ast_children(ast, id, "field.", AST_CHILD_PATTERN_FIELD)
        }
        if kind == AST_KIND_PATTERN_INTEGER {
            self.u8(7)
            let text: String = arena_node_text(ast, id)
            self.str_bytes(text)
            free_string(text)
            return 0
        }
        if kind == AST_KIND_PATTERN_RANGE {
            self.u8(8)
            let start: String = arena_node_name(ast, id)
            self.opt_str(start)
            free_string(start)
            let end: String = arena_node_text(ast, id)
            self.opt_str(end)
            free_string(end)
            return 0
        }
        if kind == AST_KIND_PATTERN_STRING {
            self.u8(9)
            let text: String = arena_node_text(ast, id)
            self.str_bytes(text)
            free_string(text)
            return 0
        }
        if kind == AST_KIND_PATTERN_BOOL {
            self.u8(10)
            return self.ast_flag(ast, id, flag_bool_value())
        }
        if kind == AST_KIND_PATTERN_NONE {
            return self.u8(11)
        }
        self.u8(12)
        return 0
    }

    // ---- AST expressions -------------------------------------------------

    /// One `MatchArm`.
    fn ast_match_arm(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_req_pattern(ast, id, "pattern")
        self.ast_opt_expr(ast, id, "guard")
        return self.ast_req_expr(ast, id, "body")
    }

    /// One `ClosureParam`.
    fn ast_closure_param(var self, ast: *mut U8, id: Int) -> Int {
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_main_span(ast, id)
        return self.ast_opt_type(ast, id, "ty")
    }

    /// One `CallArg`.
    fn ast_call_arg_record(var self, ast: *mut U8, id: Int) -> Int {
        let kind: Int = arena_node_kind_index(ast, id)
        if kind == AST_KIND_CALL_ARG_NAMED {
            self.u8(1)
            let name: String = arena_node_name(ast, id)
            self.str_bytes(name)
            free_string(name)
            self.ast_main_span(ast, id)
            return self.ast_req_expr(ast, id, "value")
        }
        self.u8(0)
        return self.ast_req_expr(ast, id, "value")
    }

    /// One `StructLiteralField`.
    fn ast_struct_literal_field_record(var self, ast: *mut U8, id: Int) -> Int {
        let name: String = arena_node_name(ast, id)
        self.str_bytes(name)
        free_string(name)
        self.ast_main_span(ast, id)
        return self.ast_opt_expr(ast, id, "value")
    }

    /// One `Expr`: span, tag, then the variant fields.
    fn ast_expr(var self, ast: *mut U8, id: Int) -> Int {
        self.ast_main_span(ast, id)
        let kind: Int = arena_node_kind_index(ast, id)
        if kind == AST_KIND_EXPR_NAME {
            self.u8(0)
            let name: String = arena_node_name(ast, id)
            self.str_bytes(name)
            free_string(name)
            return 0
        }
        if kind == AST_KIND_EXPR_INTEGER {
            self.u8(1)
            let text: String = arena_node_text(ast, id)
            self.str_bytes(text)
            free_string(text)
            return 0
        }
        if kind == AST_KIND_EXPR_STRING {
            self.u8(2)
            let text: String = arena_node_text(ast, id)
            self.str_bytes(text)
            free_string(text)
            return self.ast_flag(ast, id, flag_format_string())
        }
        if kind == AST_KIND_EXPR_BOOL {
            self.u8(3)
            return self.ast_flag(ast, id, flag_bool_value())
        }
        if kind == AST_KIND_EXPR_NONE {
            return self.u8(4)
        }
        if kind == AST_KIND_EXPR_TUPLE {
            self.u8(5)
            let total: Int = children_with_prefix(ast, id, "item.")
            self.u32(total)
            return self.ast_children(ast, id, "item.", AST_CHILD_EXPR)
        }
        if kind == AST_KIND_EXPR_ARRAY {
            self.u8(6)
            let total: Int = children_with_prefix(ast, id, "item.")
            self.u32(total)
            return self.ast_children(ast, id, "item.", AST_CHILD_EXPR)
        }
        if kind == AST_KIND_EXPR_REPEAT_ARRAY {
            self.u8(7)
            self.ast_req_expr(ast, id, "value")
            let len: String = arena_node_text(ast, id)
            self.str_bytes(len)
            free_string(len)
            let start: Int = arena_node_aux_span_start(ast, id)
            let end: Int = arena_node_aux_span_end(ast, id)
            return self.span(start, end)
        }
        if kind == AST_KIND_EXPR_BLOCK {
            self.u8(8)
            return self.ast_req_block(ast, id, "block")
        }
        if kind == AST_KIND_EXPR_UNSAFE {
            self.u8(9)
            return self.ast_req_block(ast, id, "block")
        }
        if kind == AST_KIND_EXPR_GO {
            self.u8(10)
            return self.ast_req_expr(ast, id, "expr")
        }
        if kind == AST_KIND_EXPR_SCOPE {
            self.u8(11)
            return self.ast_req_block(ast, id, "block")
        }
        if kind == AST_KIND_EXPR_IF {
            self.u8(12)
            self.ast_req_expr(ast, id, "condition")
            self.ast_req_block(ast, id, "then")
            return self.ast_opt_expr(ast, id, "else")
        }
        if kind == AST_KIND_EXPR_MATCH {
            self.u8(13)
            self.ast_req_expr(ast, id, "value")
            let total: Int = children_with_prefix(ast, id, "arm.")
            self.u32(total)
            return self.ast_children(ast, id, "arm.", AST_CHILD_MATCH_ARM)
        }
        if kind == AST_KIND_EXPR_CLOSURE {
            self.u8(14)
            self.ast_flag(ast, id, flag_move_closure())
            let total: Int = children_with_prefix(ast, id, "param.")
            self.u32(total)
            self.ast_children(ast, id, "param.", AST_CHILD_CLOSURE_PARAM)
            return self.ast_req_expr(ast, id, "body")
        }
        if kind == AST_KIND_EXPR_CALL {
            self.u8(15)
            self.ast_req_expr(ast, id, "callee")
            let total: Int = children_with_prefix(ast, id, "arg.")
            self.u32(total)
            return self.ast_children(ast, id, "arg.", AST_CHILD_CALL_ARG)
        }
        if kind == AST_KIND_EXPR_MEMBER {
            self.u8(16)
            self.ast_req_expr(ast, id, "object")
            let field: String = arena_node_name(ast, id)
            self.str_bytes(field)
            free_string(field)
            let start: Int = arena_node_aux_span_start(ast, id)
            let end: Int = arena_node_aux_span_end(ast, id)
            return self.span(start, end)
        }
        if kind == AST_KIND_EXPR_BRACKET {
            self.u8(17)
            self.ast_req_expr(ast, id, "target")
            let total: Int = children_with_prefix(ast, id, "item.")
            self.u32(total)
            return self.ast_children(ast, id, "item.", AST_CHILD_EXPR)
        }
        if kind == AST_KIND_EXPR_STRUCT_LITERAL {
            self.u8(18)
            self.ast_path(ast, child_exact(ast, id, "path"))
            let total: Int = children_with_prefix(ast, id, "field.")
            self.u32(total)
            return self.ast_children(ast, id, "field.", AST_CHILD_LITERAL_FIELD)
        }
        if kind == AST_KIND_EXPR_BINARY {
            self.u8(19)
            let detail: Int = arena_node_detail(ast, id)
            self.u8(detail - 1)
            self.ast_req_expr(ast, id, "left")
            return self.ast_req_expr(ast, id, "right")
        }
        if kind == AST_KIND_EXPR_UNARY {
            self.u8(20)
            let detail: Int = arena_node_detail(ast, id)
            self.u8(detail - 1)
            return self.ast_req_expr(ast, id, "expr")
        }
        if kind == AST_KIND_EXPR_QUESTION {
            self.u8(21)
            return self.ast_req_expr(ast, id, "expr")
        }
        if kind == AST_KIND_EXPR_CAST {
            self.u8(22)
            self.ast_req_expr(ast, id, "expr")
            return self.ast_req_type(ast, id, "ty")
        }
        self.u8(23)
        self.ast_req_type(ast, id, "ty")
        return self.ast_flag(ast, id, flag_is_align())
    }

    // ---- AST module ------------------------------------------------------

    /// The whole module: optional package, uses, then items.
    fn ast_module_fields(var self, parser: *mut U8, ast: *mut U8) -> Int {
        let package_id: Int = parser_package(parser)
        if package_id < 0 {
            self.u8(0)
        } else {
            self.u8(1)
            self.ast_package(ast, package_id)
        }
        let use_total: Int = parser_use_count(parser)
        self.u32(use_total)
        var index: Int = 0
        while index < use_total {
            let use_id: Int = parser_use_at(parser, index)
            self.ast_use_decl(ast, use_id)
            index = index + 1
        }
        let item_total: Int = parser_item_count(parser)
        self.u32(item_total)
        index = 0
        while index < item_total {
            let item_id: Int = parser_item_at(parser, index)
            self.ast_item(ast, item_id)
            index = index + 1
        }
        return 0
    }
}

/// Renders the AST payload body: the payload version, then the module tree.
fn ast_payload(parser: *mut U8, ast: *mut U8) -> String {
    var writer: Line = line_new()
    writer.u16(AST_WIRE_VERSION)
    writer.ast_module_fields(parser, ast)
    return writer.finish()
}

/// Writes the fixed QFW header around `payload`: magic, stage, format version,
/// the 32 raw bytes of the source digest, then the payload length and body.
pub fn ast_qfw_file(parser: *mut U8, ast: *mut U8, source: String) -> String {
    let payload: String = ast_payload(parser, ast)
    var writer: Line = line_new()
    writer.u8(QFW_MAGIC_0)
    writer.u8(QFW_MAGIC_1)
    writer.u8(QFW_MAGIC_2)
    writer.u8(QFW_MAGIC_3)
    writer.u8(QFW_STAGE_AST)
    writer.u16(QFW_FORMAT_VERSION)
    let digest: String = sha256_hex(source)
    var index: Int = 0
    while index < 64 {
        let high: Int = hex_nibble(byte_or(digest, index))
        let low: Int = hex_nibble(byte_or(digest, index + 1))
        writer.u8((high << 4) | low)
        index = index + 2
    }
    free_string(digest)
    writer.u32(payload.len())
    writer.raw_text(payload)
    free_string(payload)
    return writer.finish()
}

/// Runs the self-hosted parser on `source` and returns the QFW AST envelope as
/// a caller-owned string; an empty string means the source failed to parse (the
/// normal `--stage ast` path already reports those diagnostics).
pub fn ast_qfw_for_source(source: String, interface_mode: Bool) -> String {
    let parser: *mut U8 = parser_new(source, interface_mode)
    parser_run(parser)
    if !parser_ok(parser) {
        parser_free(parser)
        return ""
    }
    let ast: *mut U8 = parser_arena(parser)
    let out: String = ast_qfw_file(parser, ast, source)
    parser_free(parser)
    return out
}
