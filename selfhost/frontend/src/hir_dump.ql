// QLFE HIR text dump.
//
// Mirrors the reference HIR walker of `crates/ql-frontend-oracle/src/dump.rs`
// (`hir_module` .. `hir_struct_literal_field`): one `NODE` record per node,
// post-order over the parent/child edges, with the same field names, the same
// span text and the same record order, so that the self-hosted frontend can be
// diffed against the oracle. The package/use/path subtrees are rendered with
// the AST walker (`ast_dump.node_records`) because HIR keeps those as AST ids,
// exactly like the oracle.
//
// The dump is a pure reader: it never mutates, interns or allocates inside the
// HIR arena. `hir_records` takes an already lowered module; `hir_stage_records`
// lexes/parses/lowers a source text and dumps the result (the stage entry point
// used by the driver wiring).

package selfhost.frontend.hir_dump

use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new
use selfhost.frontend.ast.arena_binary_op_name as arena_binary_op_name
use selfhost.frontend.ast.arena_unary_op_name as arena_unary_op_name
use selfhost.frontend.ast_dump.ast_stage_records as ast_stage_records
use selfhost.frontend.ast_dump.lines_close as lines_close
use selfhost.frontend.ast_dump.lines_open as lines_open
use selfhost.frontend.ast_dump.node_records as ast_node_records
use selfhost.frontend.ast_dump.span_text as span_text
use selfhost.frontend.dump.attr_bool as attr_bool
use selfhost.frontend.dump.attr_num as attr_num
use selfhost.frontend.dump.attr_str as attr_str
use selfhost.frontend.hir.hir_arena_local as hir_arena_local
use selfhost.frontend.hir.hir_arm_slot_body as hir_arm_slot_body
use selfhost.frontend.hir.hir_arm_slot_guard as hir_arm_slot_guard
use selfhost.frontend.hir.hir_arm_slot_pattern as hir_arm_slot_pattern
use selfhost.frontend.hir.hir_arm_width as hir_arm_width
use selfhost.frontend.hir.hir_array_len_generic as hir_array_len_generic
use selfhost.frontend.hir.hir_array_len_known as hir_array_len_known
use selfhost.frontend.hir.hir_array_len_none as hir_array_len_none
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
use selfhost.frontend.hir.hir_flag_format_string as hir_flag_format_string
use selfhost.frontend.hir.hir_flag_for_await as hir_flag_for_await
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
use selfhost.frontend.hir.hir_param_slot_aux0 as hir_param_slot_aux0
use selfhost.frontend.hir.hir_param_slot_default as hir_param_slot_default
use selfhost.frontend.hir.hir_param_slot_kind as hir_param_slot_kind
use selfhost.frontend.hir.hir_param_slot_name as hir_param_slot_name
use selfhost.frontend.hir.hir_param_slot_receiver_kind as hir_param_slot_receiver_kind
use selfhost.frontend.hir.hir_param_slot_start as hir_param_slot_start
use selfhost.frontend.hir.hir_param_slot_end as hir_param_slot_end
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
use selfhost.frontend.hir.hir_receiver_kind_readonly as hir_receiver_kind_readonly
use selfhost.frontend.hir.hir_receiver_kind_mutable as hir_receiver_kind_mutable
use selfhost.frontend.hir.hir_receiver_kind_move as hir_receiver_kind_move
use selfhost.frontend.hir.hir_receiver_kind_value as hir_receiver_kind_value
use selfhost.frontend.hir.hir_receiver_kind_shared as hir_receiver_kind_shared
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
use selfhost.frontend.parser.parser_new as parser_new
use selfhost.frontend.parser.parser_ok as parser_ok
use selfhost.frontend.parser.parser_run as parser_run

const BYTE_NEWLINE: Int = 10

// Hir arena tags (`hir_arena_*`).
const ARENA_ITEM: Int = 0
const ARENA_TYPE: Int = 1
const ARENA_BLOCK: Int = 2
const ARENA_STMT: Int = 3
const ARENA_PATTERN: Int = 4
const ARENA_EXPR: Int = 5

// ---- stages ---------------------------------------------------------------

/// Render the HIR module `hir`, using `ast_arena`/`source` for the AST subtrees
/// the HIR keeps by id (package path, `use` declarations, paths, bounds).
pub fn hir_records(hir: *mut U8, ast_arena: *mut U8, source: String) -> String {
    let lines: *mut U8 = lines_open(source)
    var dump: Dump = Dump.make(hir, ast_arena, lines, source)
    let records: String = dump.module_records()
    lines_close(lines)
    return records
}

/// Lex, parse and lower `source`, then dump the resulting HIR module.
///
/// A lexer/parser rejection renders the same `DIAG` records the AST stage owns,
/// so the `hir` stage reports errors instead of an empty body. An empty string
/// means lowering failed; it never holds the `FILE` / `META` / `END` framing the
/// driver owns.
pub fn hir_stage_records(source: String, interface_mode: Bool) -> String {
    let parser: *mut U8 = parser_new(source, interface_mode)
    parser_run(parser)
    let empty_handle: *mut U8 = none
    if !parser_ok(parser) {
        let diagnostics: String = ast_stage_records(source, interface_mode)
        parser_free(parser)
        return diagnostics
    }
    let arena: *mut U8 = parser_arena(parser)
    let hir: *mut U8 = lower_module(parser)
    if hir == empty_handle {
        parser_free(parser)
        return ""
    }
    // The walker resolves the AST subtrees the HIR keeps by id, so `arena` must
    // stay alive until the records are rendered: freeing the parser first would
    // release the arena mid-walk and crash.
    let records: String = hir_records(hir, arena, source)
    hir_module_free(hir)
    parser_free(parser)
    return records
}

// ---- dump walker ----------------------------------------------------------

/// One walker instance: the HIR handle, the AST handle used for the subtrees
/// HIR stores by id, the shared line index and the source text.
struct Dump {
    d_hir: *mut U8,
    d_ast: *mut U8,
    d_lines: *mut U8,
    d_source: String,
}

impl Dump {
    fn make(hir: *mut U8, ast_arena: *mut U8, lines: *mut U8, source: String) -> Dump {
        return Dump { d_hir: hir, d_ast: ast_arena, d_lines: lines, d_source: source }
    }

    // ---- module -------------------------------------------------------

    fn module_records(&self) -> String {
        var builder: Line = line_new()
        let package_index: Int = hir_module_package(self.d_hir)
        if package_index >= 0 {
            let records: String = self.package_records(package_index)
            builder.text(records)
            free_string(records)
        }
        let use_total: Int = hir_module_uses_count(self.d_hir)
        var index: Int = 0
        while index < use_total {
            let records: String = self.use_records(index)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let item_total: Int = hir_module_items_count(self.d_hir)
        index = 0
        while index < item_total {
            let item: Int = hir_module_item_at(self.d_hir, index)
            let path: String = indexed_path("item", index)
            let records: String = self.item_records(path, item)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let lines: String = self.local_records()
        builder.text(lines)
        free_string(lines)
        let diags: String = self.diag_records()
        builder.text(diags)
        free_string(diags)
        return builder.finish()
    }

    fn package_records(&self, ast_id: Int) -> String {
        return ast_node_records(self.d_ast, self.d_source, ast_id, "package")
    }

    fn use_records(&self, index: Int) -> String {
        let ast_id: Int = hir_module_use_at(self.d_hir, index)
        let path: String = indexed_path("use", index)
        return ast_node_records(self.d_ast, self.d_source, ast_id, path)
    }

    fn local_records(&self) -> String {
        var builder: Line = line_new()
        let total: Int = hir_entry_len(self.d_hir, hir_arena_local())
        var index: Int = 0
        while index < total {
            let start: Int = hir_entry_start(self.d_hir, hir_arena_local(), index)
            let end: Int = hir_entry_end(self.d_hir, hir_arena_local(), index)
            let name_id: Int = hir_entry_payload(self.d_hir, hir_arena_local(), index, hir_local_slot_name())
            let name: String = hir_string_copy(self.d_hir, name_id)
            let ty: Int = hir_entry_payload(self.d_hir, hir_arena_local(), index, hir_local_slot_ty())
            var ty_text: String = ""
            if ty >= 0 {
                ty_text = int_text(ty)
            }
            let span: String = span_text(self.d_lines, start, end)
            builder.text("LOCAL")
            builder.text(attr_num("id", index))
            builder.text(attr_str("name", name))
            builder.text(attr_str("span", span))
            builder.text(attr_str("ty", ty_text))
            builder.byte(BYTE_NEWLINE)
            free_string(name)
            free_string(ty_text)
            free_string(span)
            index = index + 1
        }
        return builder.finish()
    }

    fn diag_records(&self) -> String {
        var builder: Line = line_new()
        let total: Int = hir_module_diag_count(self.d_hir)
        var index: Int = 0
        while index < total {
            let kind: Int = hir_module_diag_kind(self.d_hir, index)
            let start: Int = hir_module_diag_start(self.d_hir, index)
            let end: Int = hir_module_diag_end(self.d_hir, index)
            let message: String = diag_message(kind)
            let span: String = span_text(self.d_lines, start, end)
            builder.text("DIAG")
            builder.text(attr_num("idx", index))
            let code: String = prefixed_code("E-LOWER-", index + 1)
            builder.text(attr_str("code", code))
            builder.text(attr_str("span", span))
            builder.text(attr_str("msg", message))
            builder.byte(BYTE_NEWLINE)
            free_string(code)
            free_string(span)
            free_string(message)
            index = index + 1
        }
        return builder.finish()
    }

    // ---- items --------------------------------------------------------

    fn item_records(&self, path: String, item: Int) -> String {
        let kind: Int = hir_entry_kind(self.d_hir, ARENA_ITEM, item)
        if kind == hir_item_kind_function() {
            return self.function_records(path, item, true)
        }
        if kind == hir_item_kind_const() {
            return self.global_records(path, item, "Const")
        }
        if kind == hir_item_kind_static() {
            return self.global_records(path, item, "Static")
        }
        if kind == hir_item_kind_struct() {
            return self.struct_records(path, item, true)
        }
        if kind == hir_item_kind_enum() {
            return self.enum_records(path, item)
        }
        if kind == hir_item_kind_trait() {
            return self.trait_records(path, item)
        }
        if kind == hir_item_kind_impl() {
            return self.impl_records(path, item, "Impl")
        }
        if kind == hir_item_kind_extend() {
            return self.impl_records(path, item, "Extend")
        }
        if kind == hir_item_kind_type_alias() {
            return self.alias_records(path, item)
        }
        if kind == hir_item_kind_extern_block() {
            return self.extern_records(path, item)
        }
        free_string(path)
        return empty_records()
    }

    fn function_records(&self, path: String, item: Int, with_id: Bool) -> String {
        let start: Int = self.item_start(item)
        let end: Int = self.item_end(item)
        var extras: String = ""
        if with_id {
            extras = add(extras, attr_num("id", item))
        }
        extras = add(extras, attr_str("vis", vis_text(self.item_public(item))))
        extras = add(extras, attr_bool("is_async", self.item_flag(item, hir_flag_async())))
        extras = add(extras, attr_bool("is_unsafe", self.item_flag(item, hir_flag_unsafe())))
        extras = add(extras, attr_str("abi", self.item_str(item, hir_item_slot_abi())))
        extras = add(extras, attr_str("name", self.item_str(item, hir_item_slot_name())))
        extras = add(extras, self.item_span_attr(item, "name_span"))
        extras = add(extras, attr_num("generics", self.item_payload(item, hir_item_slot_generic_count())))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "Function", start, end, extras)
        builder.text(head)
        free_string(head)
        let total: Int = self.item_payload(item, hir_item_slot_generic_count())
        var index: Int = 0
        while index < total {
            let child: String = child_index(path, "generic", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_generic_first()), index, hir_generic_width())
            let records: String = self.generic_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let params: Int = self.item_payload(item, hir_item_slot_param_count())
        index = 0
        while index < params {
            let child: String = child_index(path, "param", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_param_first()), index, hir_param_width())
            let records: String = self.param_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let ret: Int = self.item_payload(item, hir_item_slot_ret_ty())
        if ret >= 0 {
            let child: String = child(path, "ret")
            let records: String = self.type_records(child, ret)
            builder.text(records)
            free_string(records)
        }
        let wheres: Int = self.item_payload(item, hir_item_slot_where_count())
        index = 0
        while index < wheres {
            let child: String = child_index(path, "where", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_where_first()), index, hir_where_width())
            let records: String = self.where_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let body: Int = self.item_payload(item, hir_item_slot_body())
        if body >= 0 {
            let child: String = child(path, "body")
            let records: String = self.block_records(child, body)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    fn global_records(&self, path: String, item: Int, kind: String) -> String {
        let start: Int = self.item_start(item)
        let end: Int = self.item_end(item)
        var extras: String = attr_num("id", item)
        extras = add(extras, attr_str("vis", vis_text(self.item_public(item))))
        extras = add(extras, attr_str("name", self.item_str(item, hir_item_slot_name())))
        extras = add(extras, self.item_span_attr(item, "name_span"))
        var builder: Line = line_new()
        let head: String = self.node_text(path, kind, start, end, extras)
        builder.text(head)
        free_string(head)
        let ty: Int = self.item_payload(item, hir_item_slot_value_ty())
        if ty >= 0 {
            let child: String = child(path, "ty")
            let records: String = self.type_records(child, ty)
            builder.text(records)
            free_string(records)
        }
        let value: Int = self.item_payload(item, hir_item_slot_value_expr())
        if value >= 0 {
            let child: String = child(path, "value")
            let records: String = self.expr_records(child, value)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    fn struct_records(&self, path: String, item: Int, with_id: Bool) -> String {
        let start: Int = self.item_start(item)
        let end: Int = self.item_end(item)
        var extras: String = ""
        if with_id {
            extras = add(extras, attr_num("id", item))
        }
        extras = add(extras, attr_str("vis", vis_text(self.item_public(item))))
        extras = add(extras, attr_bool("is_extern", self.item_flag(item, hir_flag_extern())))
        extras = add(extras, attr_bool("is_data", self.item_flag(item, hir_flag_data())))
        extras = add(extras, attr_str("name", self.item_str(item, hir_item_slot_name())))
        extras = add(extras, self.item_span_attr(item, "name_span"))
        extras = add(extras, attr_num("fields", self.item_payload(item, hir_item_slot_field_count())))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "Struct", start, end, extras)
        builder.text(head)
        free_string(head)
        let generics: Int = self.item_payload(item, hir_item_slot_generic_count())
        var index: Int = 0
        while index < generics {
            let child: String = child_index(path, "generic", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_generic_first()), index, hir_generic_width())
            let records: String = self.generic_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let total: Int = self.item_payload(item, hir_item_slot_field_count())
        index = 0
        while index < total {
            let child: String = child_index(path, "field", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_field_first()), index, hir_field_width())
            let records: String = self.field_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        free_string(path)
        return builder.finish()
    }

    fn enum_records(&self, path: String, item: Int) -> String {
        let start: Int = self.item_start(item)
        let end: Int = self.item_end(item)
        var extras: String = attr_num("id", item)
        extras = add(extras, attr_str("vis", vis_text(self.item_public(item))))
        extras = add(extras, attr_bool("is_extern", self.item_flag(item, hir_flag_extern())))
        extras = add(extras, attr_str("name", self.item_str(item, hir_item_slot_name())))
        extras = add(extras, self.item_span_attr(item, "name_span"))
        extras = add(extras, attr_num("variants", self.item_payload(item, hir_item_slot_variant_count())))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "Enum", start, end, extras)
        builder.text(head)
        free_string(head)
        let generics: Int = self.item_payload(item, hir_item_slot_generic_count())
        var index: Int = 0
        while index < generics {
            let child: String = child_index(path, "generic", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_generic_first()), index, hir_generic_width())
            let records: String = self.generic_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let total: Int = self.item_payload(item, hir_item_slot_variant_count())
        index = 0
        while index < total {
            let child: String = child_index(path, "variant", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_variant_first()), index, hir_variant_width())
            let records: String = self.variant_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        free_string(path)
        return builder.finish()
    }

    fn trait_records(&self, path: String, item: Int) -> String {
        let start: Int = self.item_start(item)
        let end: Int = self.item_end(item)
        var extras: String = attr_num("id", item)
        extras = add(extras, attr_str("vis", vis_text(self.item_public(item))))
        extras = add(extras, attr_str("name", self.item_str(item, hir_item_slot_name())))
        extras = add(extras, self.item_span_attr(item, "name_span"))
        extras = add(extras, attr_num("methods", self.item_payload(item, hir_item_slot_method_count())))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "Trait", start, end, extras)
        builder.text(head)
        free_string(head)
        let generics: Int = self.item_payload(item, hir_item_slot_generic_count())
        var index: Int = 0
        while index < generics {
            let child: String = child_index(path, "generic", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_generic_first()), index, hir_generic_width())
            let records: String = self.generic_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let total: Int = self.item_payload(item, hir_item_slot_method_count())
        index = 0
        while index < total {
            let child: String = child_index(path, "method", index)
            let method: Int = self.run_id(self.item_payload(item, hir_item_slot_method_first()), index)
            let records: String = self.function_records(child, method, false)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        free_string(path)
        return builder.finish()
    }

    fn impl_records(&self, path: String, item: Int, kind: String) -> String {
        let start: Int = self.item_start(item)
        let end: Int = self.item_end(item)
        var extras: String = attr_num("id", item)
        extras = add(extras, attr_num("generics", self.item_payload(item, hir_item_slot_generic_count())))
        extras = add(extras, attr_num("methods", self.item_payload(item, hir_item_slot_method_count())))
        var builder: Line = line_new()
        let head: String = self.node_text(path, kind, start, end, extras)
        builder.text(head)
        free_string(head)
        let generics: Int = self.item_payload(item, hir_item_slot_generic_count())
        var index: Int = 0
        while index < generics {
            let child: String = child_index(path, "generic", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_generic_first()), index, hir_generic_width())
            let records: String = self.generic_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let trait_ty: Int = self.item_payload(item, hir_item_slot_trait_ty())
        if trait_ty >= 0 {
            let child: String = child(path, "trait_ty")
            let records: String = self.type_records(child, trait_ty)
            builder.text(records)
            free_string(records)
        }
        let target: Int = self.item_payload(item, hir_item_slot_target_ty())
        if target >= 0 {
            let child: String = child(path, "target")
            let records: String = self.type_records(child, target)
            builder.text(records)
            free_string(records)
        }
        let wheres: Int = self.item_payload(item, hir_item_slot_where_count())
        index = 0
        while index < wheres {
            let child: String = child_index(path, "where", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_where_first()), index, hir_where_width())
            let records: String = self.where_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let total: Int = self.item_payload(item, hir_item_slot_method_count())
        index = 0
        while index < total {
            let child: String = child_index(path, "method", index)
            let method: Int = self.run_id(self.item_payload(item, hir_item_slot_method_first()), index)
            let records: String = self.function_records(child, method, false)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        free_string(path)
        return builder.finish()
    }

    fn alias_records(&self, path: String, item: Int) -> String {
        let start: Int = self.item_start(item)
        let end: Int = self.item_end(item)
        var extras: String = attr_num("id", item)
        extras = add(extras, attr_str("vis", vis_text(self.item_public(item))))
        extras = add(extras, attr_bool("is_opaque", self.item_flag(item, hir_flag_opaque())))
        extras = add(extras, attr_str("name", self.item_str(item, hir_item_slot_name())))
        extras = add(extras, self.item_span_attr(item, "name_span"))
        extras = add(extras, attr_num("generics", self.item_payload(item, hir_item_slot_generic_count())))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "TypeAlias", start, end, extras)
        builder.text(head)
        free_string(head)
        let generics: Int = self.item_payload(item, hir_item_slot_generic_count())
        var index: Int = 0
        while index < generics {
            let child: String = child_index(path, "generic", index)
            let base: Int = self.run_record(self.item_payload(item, hir_item_slot_generic_first()), index, hir_generic_width())
            let records: String = self.generic_records(child, base)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let ty: Int = self.item_payload(item, hir_item_slot_value_ty())
        if ty >= 0 {
            let child: String = child(path, "ty")
            let records: String = self.type_records(child, ty)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    fn extern_records(&self, path: String, item: Int) -> String {
        let start: Int = self.item_start(item)
        let end: Int = self.item_end(item)
        var extras: String = attr_num("id", item)
        extras = add(extras, attr_str("vis", vis_text(self.item_public(item))))
        extras = add(extras, attr_str("abi", self.item_str(item, hir_item_slot_abi())))
        extras = add(extras, attr_num("functions", self.item_payload(item, hir_item_slot_method_count())))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "ExternBlock", start, end, extras)
        builder.text(head)
        free_string(head)
        let total: Int = self.item_payload(item, hir_item_slot_method_count())
        var index: Int = 0
        while index < total {
            let child: String = child_index(path, "function", index)
            let function: Int = self.run_id(self.item_payload(item, hir_item_slot_method_first()), index)
            let records: String = self.function_records(child, function, false)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        free_string(path)
        return builder.finish()
    }

    // ---- item payload helpers -----------------------------------------

    fn item_start(&self, item: Int) -> Int {
        return hir_entry_start(self.d_hir, ARENA_ITEM, item)
    }

    fn item_end(&self, item: Int) -> Int {
        return hir_entry_end(self.d_hir, ARENA_ITEM, item)
    }

    fn item_payload(&self, item: Int, slot: Int) -> Int {
        return hir_entry_payload(self.d_hir, ARENA_ITEM, item, slot)
    }

    fn item_str(&self, item: Int, slot: Int) -> String {
        return hir_string_copy(self.d_hir, self.item_payload(item, slot))
    }

    fn item_public(&self, item: Int) -> Bool {
        return hir_entry_has_flag(self.d_hir, ARENA_ITEM, item, hir_flag_public())
    }

    fn item_flag(&self, item: Int, flag: Int) -> Bool {
        return hir_entry_has_flag(self.d_hir, ARENA_ITEM, item, flag)
    }

    fn item_span_attr(&self, item: Int, key: String) -> String {
        let start: Int = self.item_payload(item, hir_item_slot_name_start())
        let end: Int = self.item_payload(item, hir_item_slot_name_end())
        return self.span_attr(key, start, end)
    }

    // ---- records (generic / where / param / field / variant / ...) -----

    fn generic_records(&self, path: String, base: Int) -> String {
        var extras: String = attr_str("name", self.record_str(base, hir_generic_slot_name()))
        extras = add(extras, self.record_span_attr(base, "name_span", hir_generic_slot_name_start(), hir_generic_slot_name_end()))
        let start: Int = self.record_value(base, hir_generic_slot_name_start())
        let end: Int = self.record_value(base, hir_generic_slot_name_end())
        var builder: Line = line_new()
        let head: String = self.node_text(path, "GenericParam", start, end, extras)
        builder.text(head)
        free_string(head)
        let total: Int = self.record_value(base, hir_generic_slot_bound_count())
        var index: Int = 0
        while index < total {
            let child: String = child_index(path, "bound", index)
            let bound: Int = hir_pool_get(self.d_hir, self.record_value(base, hir_generic_slot_bound_first()) + index)
            let records: String = self.ast_path_records(child, bound)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        free_string(path)
        return builder.finish()
    }

    fn where_records(&self, path: String, base: Int) -> String {
        let target: Int = self.record_value(base, hir_where_slot_target())
        let start: Int = hir_entry_start(self.d_hir, ARENA_TYPE, target)
        let end: Int = hir_entry_end(self.d_hir, ARENA_TYPE, target)
        var builder: Line = line_new()
        let head: String = self.node_text(path, "WherePredicate", start, end, "")
        builder.text(head)
        free_string(head)
        let child: String = child(path, "target")
        let records: String = self.type_records(child, target)
        builder.text(records)
        free_string(records)
        let total: Int = self.record_value(base, hir_where_slot_bound_count())
        var index: Int = 0
        while index < total {
            let child: String = child_index(path, "bound", index)
            let bound: Int = hir_pool_get(self.d_hir, self.record_value(base, hir_where_slot_bound_first()) + index)
            let records: String = self.ast_path_records(child, bound)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        free_string(path)
        return builder.finish()
    }

    fn param_records(&self, path: String, base: Int) -> String {
        let kind: Int = self.record_value(base, hir_param_slot_kind())
        if kind == hir_param_kind_receiver() {
            let receiver: Int = self.record_value(base, hir_param_slot_receiver_kind())
            let extras: String = attr_str("receiver", receiver_text(receiver))
            let start: Int = self.record_value(base, hir_param_slot_start())
            let end: Int = self.record_value(base, hir_param_slot_end())
            let record: String = self.node_text(path, "ParamReceiver", start, end, extras)
            free_string(path)
            return record
        }
        let name_start: Int = self.record_value(base, hir_param_slot_start())
        let name_end: Int = self.record_value(base, hir_param_slot_end())
        var extras: String = attr_str("name", self.record_str(base, hir_param_slot_name()))
        extras = add(extras, self.span_attr("name_span", name_start, name_end))
        if self.record_value(base, hir_param_slot_aux0()) != 0 {
            extras = add(extras, attr_bool("is_borrow", true))
        }
        var builder: Line = line_new()
        let head: String = self.node_text(path, "ParamRegular", name_start, name_end, extras)
        builder.text(head)
        free_string(head)
        let ty: Int = self.record_value(base, hir_param_slot_ty())
        if ty >= 0 {
            let child: String = child(path, "ty")
            let records: String = self.type_records(child, ty)
            builder.text(records)
            free_string(records)
        }
        let default: Int = self.record_value(base, hir_param_slot_default())
        if default >= 0 {
            let child: String = child(path, "default")
            let records: String = self.expr_records(child, default)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    fn field_records(&self, path: String, base: Int) -> String {
        let start: Int = self.record_value(base, hir_field_slot_name_start())
        let end: Int = self.record_value(base, hir_field_slot_name_end())
        let is_pub: Bool = self.record_flag(base, hir_field_slot_flags(), hir_flag_public())
        var extras: String = attr_bool("is_pub", is_pub)
        extras = add(extras, attr_str("name", self.record_str(base, hir_field_slot_name())))
        extras = add(extras, self.span_attr("name_span", start, end))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "Field", start, end, extras)
        builder.text(head)
        free_string(head)
        let ty: Int = self.record_value(base, hir_field_slot_ty())
        if ty >= 0 {
            let child: String = child(path, "ty")
            let records: String = self.type_records(child, ty)
            builder.text(records)
            free_string(records)
        }
        let default: Int = self.record_value(base, hir_field_slot_default())
        if default >= 0 {
            let child: String = child(path, "default")
            let records: String = self.expr_records(child, default)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    fn variant_records(&self, path: String, base: Int) -> String {
        let start: Int = self.record_value(base, hir_variant_slot_name_start())
        let end: Int = self.record_value(base, hir_variant_slot_name_end())
        let shape: Int = self.record_value(base, hir_variant_slot_shape())
        var extras: String = attr_str("name", self.record_str(base, hir_variant_slot_name()))
        extras = add(extras, self.span_attr("name_span", start, end))
        extras = add(extras, attr_str("fields", variant_shape_text(shape)))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "EnumVariant", start, end, extras)
        builder.text(head)
        free_string(head)
        if shape == hir_variant_shape_tuple() {
            let total: Int = self.record_value(base, hir_variant_slot_tuple_count())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "tuple", index)
                let ty: Int = hir_pool_get(self.d_hir, self.record_value(base, hir_variant_slot_tuple_first()) + index)
                let records: String = self.type_records(child, ty)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
        }
        if shape == hir_variant_shape_struct() {
            let total: Int = self.record_value(base, hir_variant_slot_field_count())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "field", index)
                let field_base: Int = self.record_value(base, hir_variant_slot_field_first()) + index * hir_field_width()
                let records: String = self.field_records(child, field_base)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
        }
        free_string(path)
        return builder.finish()
    }

    // ---- types --------------------------------------------------------

    fn type_records(&self, path: String, id: Int) -> String {
        if id < 0 {
            free_string(path)
            return empty_records()
        }
        let kind: Int = hir_entry_kind(self.d_hir, ARENA_TYPE, id)
        let start: Int = hir_entry_start(self.d_hir, ARENA_TYPE, id)
        let end: Int = hir_entry_end(self.d_hir, ARENA_TYPE, id)
        if kind == hir_type_kind_pointer() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_bool("is_const", hir_entry_has_flag(self.d_hir, ARENA_TYPE, id, hir_flag_pointer_const())))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "TypePointer", start, end, extras)
            builder.text(head)
            free_string(head)
            let inner: Int = self.type_payload(id, hir_type_slot_inner())
            if inner >= 0 {
                let child: String = child(path, "inner")
                let records: String = self.type_records(child, inner)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_type_kind_array() {
            let len_kind: Int = self.type_payload(id, hir_type_slot_len_kind())
            let len_value: Int = self.type_payload(id, hir_type_slot_len_value())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("len", self.len_text(len_kind, len_value)))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "TypeArray", start, end, extras)
            builder.text(head)
            free_string(head)
            let element: Int = self.type_payload(id, hir_type_slot_element())
            if element >= 0 {
                let child: String = child(path, "element")
                let records: String = self.type_records(child, element)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_type_kind_named() {
            let arg_total: Int = self.type_payload(id, hir_type_slot_arg_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("args", arg_total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "TypeNamed", start, end, extras)
            builder.text(head)
            free_string(head)
            let ast_path: Int = self.type_payload(id, hir_type_slot_path())
            if ast_path >= 0 {
                let child: String = child(path, "path")
                let records: String = self.ast_path_records(child, ast_path)
                builder.text(records)
                free_string(records)
            }
            let first: Int = self.type_payload(id, hir_type_slot_arg_first())
            var index: Int = 0
            while index < arg_total {
                let child: String = child_index(path, "arg", index)
                let arg: Int = self.run_id(first, index)
                let records: String = self.type_records(child, arg)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_type_kind_tuple() {
            let total: Int = self.type_payload(id, hir_type_slot_item_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("items", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "TypeTuple", start, end, extras)
            builder.text(head)
            free_string(head)
            let first: Int = self.type_payload(id, hir_type_slot_item_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "item", index)
                let item: Int = self.run_id(first, index)
                let records: String = self.type_records(child, item)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_type_kind_callable() {
            let total: Int = self.type_payload(id, hir_type_slot_arg_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("params", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "TypeCallable", start, end, extras)
            builder.text(head)
            free_string(head)
            let first: Int = self.type_payload(id, hir_type_slot_arg_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "param", index)
                let param: Int = self.run_id(first, index)
                let records: String = self.type_records(child, param)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            let ret: Int = self.type_payload(id, hir_type_slot_ret())
            if ret >= 0 {
                let child: String = child(path, "ret")
                let records: String = self.type_records(child, ret)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        free_string(path)
        return empty_records()
    }

    fn type_payload(&self, id: Int, slot: Int) -> Int {
        return hir_entry_payload(self.d_hir, ARENA_TYPE, id, slot)
    }

    fn len_text(&self, kind: Int, value: Int) -> String {
        if kind == hir_array_len_known() {
            return int_text(value)
        }
        if kind == hir_array_len_generic() {
            return hir_string_copy(self.d_hir, value)
        }
        if kind == hir_array_len_none() {
            return ""
        }
        return ""
    }

    // ---- blocks, statements -------------------------------------------

    fn block_records(&self, path: String, id: Int) -> String {
        if id < 0 {
            free_string(path)
            return empty_records()
        }
        let start: Int = hir_entry_start(self.d_hir, ARENA_BLOCK, id)
        let end: Int = hir_entry_end(self.d_hir, ARENA_BLOCK, id)
        let total: Int = hir_entry_payload(self.d_hir, ARENA_BLOCK, id, hir_block_slot_stmt_count())
        var extras: String = attr_num("id", id)
        extras = add(extras, attr_num("statements", total))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "Block", start, end, extras)
        builder.text(head)
        free_string(head)
        let first: Int = hir_entry_payload(self.d_hir, ARENA_BLOCK, id, hir_block_slot_stmt_first())
        var index: Int = 0
        while index < total {
            let child: String = child_index(path, "stmt", index)
            let stmt: Int = self.run_id(first, index)
            let records: String = self.stmt_records(child, stmt)
            builder.text(records)
            free_string(records)
            index = index + 1
        }
        let tail: Int = hir_entry_payload(self.d_hir, ARENA_BLOCK, id, hir_block_slot_tail())
        if tail >= 0 {
            let child: String = child(path, "tail")
            let records: String = self.expr_records(child, tail)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    fn stmt_records(&self, path: String, id: Int) -> String {
        if id < 0 {
            free_string(path)
            return empty_records()
        }
        let kind: Int = hir_entry_kind(self.d_hir, ARENA_STMT, id)
        let start: Int = hir_entry_start(self.d_hir, ARENA_STMT, id)
        let end: Int = hir_entry_end(self.d_hir, ARENA_STMT, id)
        if kind == hir_stmt_kind_let() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_bool("mutable", hir_entry_has_flag(self.d_hir, ARENA_STMT, id, hir_flag_mutable())))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "StmtLet", start, end, extras)
            builder.text(head)
            free_string(head)
            let pattern: Int = self.stmt_payload(id, hir_stmt_slot_pattern())
            if pattern >= 0 {
                let child: String = child(path, "pattern")
                let records: String = self.pattern_records(child, pattern)
                builder.text(records)
                free_string(records)
            }
            let ty: Int = self.stmt_payload(id, hir_stmt_slot_ty())
            if ty >= 0 {
                let child: String = child(path, "ty")
                let records: String = self.type_records(child, ty)
                builder.text(records)
                free_string(records)
            }
            let value: Int = self.stmt_payload(id, hir_stmt_slot_value())
            if value >= 0 {
                let child: String = child(path, "value")
                let records: String = self.expr_records(child, value)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_stmt_kind_return() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "StmtReturn", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let value: Int = self.stmt_payload(id, hir_stmt_slot_value())
            if value >= 0 {
                let child: String = child(path, "value")
                let records: String = self.expr_records(child, value)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_stmt_kind_defer() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "StmtDefer", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let value: Int = self.stmt_payload(id, hir_stmt_slot_value())
            if value >= 0 {
                let child: String = child(path, "expr")
                let records: String = self.expr_records(child, value)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_stmt_kind_break() {
            let record: String = self.node_text(path, "StmtBreak", start, end, attr_num("id", id))
            free_string(path)
            return record
        }
        if kind == hir_stmt_kind_continue() {
            let record: String = self.node_text(path, "StmtContinue", start, end, attr_num("id", id))
            free_string(path)
            return record
        }
        if kind == hir_stmt_kind_while() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "StmtWhile", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let condition: Int = self.stmt_payload(id, hir_stmt_slot_condition())
            if condition >= 0 {
                let child: String = child(path, "condition")
                let records: String = self.expr_records(child, condition)
                builder.text(records)
                free_string(records)
            }
            let body: Int = self.stmt_payload(id, hir_stmt_slot_body())
            if body >= 0 {
                let child: String = child(path, "body")
                let records: String = self.block_records(child, body)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_stmt_kind_loop() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "StmtLoop", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let body: Int = self.stmt_payload(id, hir_stmt_slot_body())
            if body >= 0 {
                let child: String = child(path, "body")
                let records: String = self.block_records(child, body)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_stmt_kind_for() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_bool("is_await", hir_entry_has_flag(self.d_hir, ARENA_STMT, id, hir_flag_for_await())))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "StmtFor", start, end, extras)
            builder.text(head)
            free_string(head)
            let pattern: Int = self.stmt_payload(id, hir_stmt_slot_pattern())
            if pattern >= 0 {
                let child: String = child(path, "pattern")
                let records: String = self.pattern_records(child, pattern)
                builder.text(records)
                free_string(records)
            }
            let iterable: Int = self.stmt_payload(id, hir_stmt_slot_iterable())
            if iterable >= 0 {
                let child: String = child(path, "iterable")
                let records: String = self.expr_records(child, iterable)
                builder.text(records)
                free_string(records)
            }
            let body: Int = self.stmt_payload(id, hir_stmt_slot_body())
            if body >= 0 {
                let child: String = child(path, "body")
                let records: String = self.block_records(child, body)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_stmt_kind_expr() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_bool("terminated", hir_entry_has_flag(self.d_hir, ARENA_STMT, id, hir_flag_terminated())))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "StmtExpr", start, end, extras)
            builder.text(head)
            free_string(head)
            let expr: Int = self.stmt_payload(id, hir_stmt_slot_expr())
            if expr >= 0 {
                let child: String = child(path, "expr")
                let records: String = self.expr_records(child, expr)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        free_string(path)
        return empty_records()
    }

    fn stmt_payload(&self, id: Int, slot: Int) -> Int {
        return hir_entry_payload(self.d_hir, ARENA_STMT, id, slot)
    }

    // ---- patterns -----------------------------------------------------

    fn pattern_records(&self, path: String, id: Int) -> String {
        if id < 0 {
            free_string(path)
            return empty_records()
        }
        let kind: Int = hir_entry_kind(self.d_hir, ARENA_PATTERN, id)
        let start: Int = hir_entry_start(self.d_hir, ARENA_PATTERN, id)
        let end: Int = hir_entry_end(self.d_hir, ARENA_PATTERN, id)
        if kind == hir_pattern_kind_binding() {
            let local: Int = self.pattern_payload(id, hir_pattern_slot_local())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("local", local))
            let record: String = self.node_text(path, "PatternBinding", start, end, extras)
            free_string(path)
            return record
        }
        if kind == hir_pattern_kind_tuple() {
            let total: Int = self.pattern_payload(id, hir_pattern_slot_item_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("items", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "PatternTuple", start, end, extras)
            builder.text(head)
            free_string(head)
            let first: Int = self.pattern_payload(id, hir_pattern_slot_item_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "item", index)
                let item: Int = self.run_id(first, index)
                let records: String = self.pattern_records(child, item)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_pattern_kind_array() {
            let total: Int = self.pattern_payload(id, hir_pattern_slot_item_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("items", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "PatternArray", start, end, extras)
            builder.text(head)
            free_string(head)
            let first: Int = self.pattern_payload(id, hir_pattern_slot_item_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "item", index)
                let item: Int = self.run_id(first, index)
                let records: String = self.pattern_records(child, item)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_pattern_kind_path() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "PatternPath", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let ast_path: Int = self.pattern_payload(id, hir_pattern_slot_path())
            let child: String = child(path, "path")
            let records: String = self.ast_path_records(child, ast_path)
            builder.text(records)
            free_string(records)
            free_string(path)
            return builder.finish()
        }
        if kind == hir_pattern_kind_tuple_struct() {
            let total: Int = self.pattern_payload(id, hir_pattern_slot_item_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("items", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "PatternTupleStruct", start, end, extras)
            builder.text(head)
            free_string(head)
            let ast_path: Int = self.pattern_payload(id, hir_pattern_slot_path())
            let child: String = child(path, "path")
            let records: String = self.ast_path_records(child, ast_path)
            builder.text(records)
            free_string(records)
            let first: Int = self.pattern_payload(id, hir_pattern_slot_item_first())
            var index: Int = 0
            while index < total {
                let child_item: String = child_index(path, "item", index)
                let item: Int = self.run_id(first, index)
                let records: String = self.pattern_records(child_item, item)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_pattern_kind_struct() {
            let total: Int = self.pattern_payload(id, hir_pattern_slot_field_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("fields", total))
            extras = add(extras, attr_bool("has_rest", hir_entry_has_flag(self.d_hir, ARENA_PATTERN, id, hir_flag_has_rest())))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "PatternStruct", start, end, extras)
            builder.text(head)
            free_string(head)
            let ast_path: Int = self.pattern_payload(id, hir_pattern_slot_path())
            let child: String = child(path, "path")
            let records: String = self.ast_path_records(child, ast_path)
            builder.text(records)
            free_string(records)
            let first: Int = self.pattern_payload(id, hir_pattern_slot_field_first())
            var index: Int = 0
            while index < total {
                let child_field: String = child_index(path, "field", index)
                let base: Int = self.run_record(first, index, hir_patfield_width())
                let records: String = self.pattern_field_records(child_field, base)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_pattern_kind_integer() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("text", self.pattern_str(id, hir_pattern_slot_text())))
            let record: String = self.node_text(path, "PatternInteger", start, end, extras)
            free_string(path)
            return record
        }
        if kind == hir_pattern_kind_string() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("text", self.pattern_str(id, hir_pattern_slot_text())))
            let record: String = self.node_text(path, "PatternString", start, end, extras)
            free_string(path)
            return record
        }
        if kind == hir_pattern_kind_bool() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_bool("value", hir_entry_has_flag(self.d_hir, ARENA_PATTERN, id, hir_flag_bool_value())))
            let record: String = self.node_text(path, "PatternBool", start, end, extras)
            free_string(path)
            return record
        }
        if kind == hir_pattern_kind_none() {
            let record: String = self.node_text(path, "PatternNone", start, end, attr_num("id", id))
            free_string(path)
            return record
        }
        if kind == hir_pattern_kind_wildcard() {
            let record: String = self.node_text(path, "PatternWildcard", start, end, attr_num("id", id))
            free_string(path)
            return record
        }
        free_string(path)
        return empty_records()
    }

    fn pattern_payload(&self, id: Int, slot: Int) -> Int {
        return hir_entry_payload(self.d_hir, ARENA_PATTERN, id, slot)
    }

    fn pattern_str(&self, id: Int, slot: Int) -> String {
        return hir_string_copy(self.d_hir, self.pattern_payload(id, slot))
    }

    fn pattern_field_records(&self, path: String, base: Int) -> String {
        let start: Int = self.record_value(base, hir_patfield_slot_name_start())
        let end: Int = self.record_value(base, hir_patfield_slot_name_end())
        let shorthand: Bool = self.record_flag(base, hir_patfield_slot_flags(), hir_flag_shorthand())
        var extras: String = attr_str("name", self.record_str(base, hir_patfield_slot_name()))
        extras = add(extras, self.span_attr("name_span", start, end))
        extras = add(extras, attr_bool("is_shorthand", shorthand))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "PatternField", start, end, extras)
        builder.text(head)
        free_string(head)
        let pattern: Int = self.record_value(base, hir_patfield_slot_pattern())
        if pattern >= 0 {
            let child: String = child(path, "pattern")
            let records: String = self.pattern_records(child, pattern)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    // ---- expressions --------------------------------------------------

    fn expr_records(&self, path: String, id: Int) -> String {
        if id < 0 {
            free_string(path)
            return empty_records()
        }
        let kind: Int = hir_entry_kind(self.d_hir, ARENA_EXPR, id)
        let start: Int = hir_entry_start(self.d_hir, ARENA_EXPR, id)
        let end: Int = hir_entry_end(self.d_hir, ARENA_EXPR, id)
        if kind == hir_expr_kind_name() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("name", self.expr_str(id, hir_expr_slot_name())))
            let record: String = self.node_text(path, "ExprName", start, end, extras)
            free_string(path)
            return record
        }
        if kind == hir_expr_kind_integer() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("text", self.expr_str(id, hir_expr_slot_text())))
            let record: String = self.node_text(path, "ExprInteger", start, end, extras)
            free_string(path)
            return record
        }
        if kind == hir_expr_kind_string() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("value", self.expr_str(id, hir_expr_slot_text())))
            extras = add(extras, attr_bool("is_format", hir_entry_has_flag(self.d_hir, ARENA_EXPR, id, hir_flag_format_string())))
            let record: String = self.node_text(path, "ExprString", start, end, extras)
            free_string(path)
            return record
        }
        if kind == hir_expr_kind_bool() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_bool("value", hir_entry_has_flag(self.d_hir, ARENA_EXPR, id, hir_flag_bool_value())))
            let record: String = self.node_text(path, "ExprBool", start, end, extras)
            free_string(path)
            return record
        }
        if kind == hir_expr_kind_none() {
            let record: String = self.node_text(path, "ExprNone", start, end, attr_num("id", id))
            free_string(path)
            return record
        }
        if kind == hir_expr_kind_tuple() {
            let total: Int = self.expr_payload(id, hir_expr_slot_list_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("items", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprTuple", start, end, extras)
            builder.text(head)
            free_string(head)
            let first: Int = self.expr_payload(id, hir_expr_slot_list_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "item", index)
                let item: Int = self.run_id(first, index)
                let records: String = self.expr_records(child, item)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_array() {
            let total: Int = self.expr_payload(id, hir_expr_slot_list_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("items", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprArray", start, end, extras)
            builder.text(head)
            free_string(head)
            let first: Int = self.expr_payload(id, hir_expr_slot_list_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "item", index)
                let item: Int = self.run_id(first, index)
                let records: String = self.expr_records(child, item)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_repeat_array() {
            let len_kind: Int = self.expr_payload(id, hir_expr_slot_len_kind())
            let len_value: Int = self.expr_payload(id, hir_expr_slot_len_value())
            let len_start: Int = self.expr_payload(id, hir_expr_slot_len_start())
            let len_end: Int = self.expr_payload(id, hir_expr_slot_len_end())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("len", self.len_text(len_kind, len_value)))
            extras = add(extras, self.span_attr("len_span", len_start, len_end))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprRepeatArray", start, end, extras)
            builder.text(head)
            free_string(head)
            let value: Int = self.expr_payload(id, hir_expr_slot_left())
            if value >= 0 {
                let child: String = child(path, "value")
                let records: String = self.expr_records(child, value)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_block() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprBlock", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let block: Int = self.expr_payload(id, hir_expr_slot_block())
            if block >= 0 {
                let child: String = child(path, "block")
                let records: String = self.block_records(child, block)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_unsafe() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprUnsafe", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let block: Int = self.expr_payload(id, hir_expr_slot_block())
            if block >= 0 {
                let child: String = child(path, "block")
                let records: String = self.block_records(child, block)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_go() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprGo", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let inner: Int = self.expr_payload(id, hir_expr_slot_left())
            if inner >= 0 {
                let child: String = child(path, "expr")
                let records: String = self.expr_records(child, inner)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_scope() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprScope", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let block: Int = self.expr_payload(id, hir_expr_slot_block())
            if block >= 0 {
                let child: String = child(path, "block")
                let records: String = self.block_records(child, block)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_if() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprIf", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let condition: Int = self.expr_payload(id, hir_expr_slot_left())
            if condition >= 0 {
                let child: String = child(path, "condition")
                let records: String = self.expr_records(child, condition)
                builder.text(records)
                free_string(records)
            }
            let body: Int = self.expr_payload(id, hir_expr_slot_block())
            if body >= 0 {
                let child: String = child(path, "then")
                let records: String = self.block_records(child, body)
                builder.text(records)
                free_string(records)
            }
            let else_run: Int = self.expr_payload(id, hir_expr_slot_list_first())
            let else_count: Int = self.expr_payload(id, hir_expr_slot_list_count())
            if else_count > 0 {
                let branch: Int = self.run_id(else_run, 0)
                let child: String = child(path, "else")
                let records: String = self.expr_records(child, branch)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_match() {
            let total: Int = self.expr_payload(id, hir_expr_slot_arm_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("arms", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprMatch", start, end, extras)
            builder.text(head)
            free_string(head)
            let value: Int = self.expr_payload(id, hir_expr_slot_left())
            if value >= 0 {
                let child: String = child(path, "value")
                let records: String = self.expr_records(child, value)
                builder.text(records)
                free_string(records)
            }
            let first: Int = self.expr_payload(id, hir_expr_slot_arm_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "arm", index)
                let base: Int = self.run_record(first, index, hir_arm_width())
                let records: String = self.arm_records(child, base)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_closure() {
            let total: Int = self.expr_payload(id, hir_expr_slot_list_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_bool("is_move", hir_entry_has_flag(self.d_hir, ARENA_EXPR, id, hir_flag_move_closure())))
            extras = add(extras, attr_num("params", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprClosure", start, end, extras)
            builder.text(head)
            free_string(head)
            let first: Int = self.expr_payload(id, hir_expr_slot_list_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "local", index)
                let local: Int = self.run_id(first, index)
                let local_start: Int = hir_entry_start(self.d_hir, hir_arena_local(), local)
                let local_end: Int = hir_entry_end(self.d_hir, hir_arena_local(), local)
                var local_extras: String = attr_num("local", local)
                local_extras = add(local_extras, self.span_attr("decl_span", local_start, local_end))
                let records: String = self.node_text(child, "LocalRef", local_start, local_end, local_extras)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            let body: Int = self.expr_payload(id, hir_expr_slot_left())
            if body >= 0 {
                let child: String = child(path, "body")
                let records: String = self.expr_records(child, body)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_call() {
            let total: Int = self.expr_payload(id, hir_expr_slot_arg_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("args", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprCall", start, end, extras)
            builder.text(head)
            free_string(head)
            let callee: Int = self.expr_payload(id, hir_expr_slot_left())
            if callee >= 0 {
                let child: String = child(path, "callee")
                let records: String = self.expr_records(child, callee)
                builder.text(records)
                free_string(records)
            }
            let first: Int = self.expr_payload(id, hir_expr_slot_arg_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "arg", index)
                let base: Int = self.run_record(first, index, hir_call_arg_width())
                let records: String = self.call_arg_records(child, base)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_member() {
            let field_start: Int = self.expr_payload(id, hir_expr_slot_field_start())
            let field_end: Int = self.expr_payload(id, hir_expr_slot_field_end())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("field", self.expr_str(id, hir_expr_slot_field())))
            extras = add(extras, self.span_attr("field_span", field_start, field_end))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprMember", start, end, extras)
            builder.text(head)
            free_string(head)
            let object: Int = self.expr_payload(id, hir_expr_slot_left())
            if object >= 0 {
                let child: String = child(path, "object")
                let records: String = self.expr_records(child, object)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_bracket() {
            let total: Int = self.expr_payload(id, hir_expr_slot_list_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("items", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprBracket", start, end, extras)
            builder.text(head)
            free_string(head)
            let target: Int = self.expr_payload(id, hir_expr_slot_left())
            if target >= 0 {
                let child: String = child(path, "target")
                let records: String = self.expr_records(child, target)
                builder.text(records)
                free_string(records)
            }
            let first: Int = self.expr_payload(id, hir_expr_slot_list_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "item", index)
                let item: Int = self.run_id(first, index)
                let records: String = self.expr_records(child, item)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_struct_literal() {
            let total: Int = self.expr_payload(id, hir_expr_slot_field_count())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_num("fields", total))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprStructLiteral", start, end, extras)
            builder.text(head)
            free_string(head)
            let ast_path: Int = self.expr_payload(id, hir_expr_slot_path())
            if ast_path >= 0 {
                let child: String = child(path, "path")
                let records: String = self.ast_path_records(child, ast_path)
                builder.text(records)
                free_string(records)
            }
            let first: Int = self.expr_payload(id, hir_expr_slot_field_first())
            var index: Int = 0
            while index < total {
                let child: String = child_index(path, "field", index)
                let base: Int = self.run_record(first, index, hir_litfield_width())
                let records: String = self.litfield_records(child, base)
                builder.text(records)
                free_string(records)
                index = index + 1
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_binary() {
            let op: Int = self.expr_payload(id, hir_expr_slot_op())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("op", arena_binary_op_name(op)))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprBinary", start, end, extras)
            builder.text(head)
            free_string(head)
            let left: Int = self.expr_payload(id, hir_expr_slot_left())
            if left >= 0 {
                let child: String = child(path, "left")
                let records: String = self.expr_records(child, left)
                builder.text(records)
                free_string(records)
            }
            let right_run: Int = self.expr_payload(id, hir_expr_slot_list_first())
            let right_count: Int = self.expr_payload(id, hir_expr_slot_list_count())
            if right_count > 0 {
                let right: Int = self.run_id(right_run, 0)
                let child: String = child(path, "right")
                let records: String = self.expr_records(child, right)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_unary() {
            let op: Int = self.expr_payload(id, hir_expr_slot_op())
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_str("op", arena_unary_op_name(op)))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprUnary", start, end, extras)
            builder.text(head)
            free_string(head)
            let inner: Int = self.expr_payload(id, hir_expr_slot_left())
            if inner >= 0 {
                let child: String = child(path, "expr")
                let records: String = self.expr_records(child, inner)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_question() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprQuestion", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let inner: Int = self.expr_payload(id, hir_expr_slot_left())
            if inner >= 0 {
                let child: String = child(path, "expr")
                let records: String = self.expr_records(child, inner)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_cast() {
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprCast", start, end, attr_num("id", id))
            builder.text(head)
            free_string(head)
            let inner: Int = self.expr_payload(id, hir_expr_slot_left())
            if inner >= 0 {
                let child: String = child(path, "expr")
                let records: String = self.expr_records(child, inner)
                builder.text(records)
                free_string(records)
            }
            let ty: Int = self.expr_payload(id, hir_expr_slot_ty())
            if ty >= 0 {
                let child: String = child(path, "ty")
                let records: String = self.type_records(child, ty)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        if kind == hir_expr_kind_size_of() {
            var extras: String = attr_num("id", id)
            extras = add(extras, attr_bool("is_align", hir_entry_has_flag(self.d_hir, ARENA_EXPR, id, hir_flag_is_align())))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "ExprSizeOf", start, end, extras)
            builder.text(head)
            free_string(head)
            let ty: Int = self.expr_payload(id, hir_expr_slot_ty())
            if ty >= 0 {
                let child: String = child(path, "ty")
                let records: String = self.type_records(child, ty)
                builder.text(records)
                free_string(records)
            }
            free_string(path)
            return builder.finish()
        }
        free_string(path)
        return empty_records()
    }

    fn expr_payload(&self, id: Int, slot: Int) -> Int {
        return hir_entry_payload(self.d_hir, ARENA_EXPR, id, slot)
    }

    fn expr_str(&self, id: Int, slot: Int) -> String {
        return hir_string_copy(self.d_hir, self.expr_payload(id, slot))
    }

    fn arm_records(&self, path: String, base: Int) -> String {
        let pattern: Int = self.record_value(base, hir_arm_slot_pattern())
        let start: Int = hir_entry_start(self.d_hir, ARENA_PATTERN, pattern)
        let end: Int = hir_entry_end(self.d_hir, ARENA_PATTERN, pattern)
        var builder: Line = line_new()
        let head: String = self.node_text(path, "MatchArm", start, end, "")
        builder.text(head)
        free_string(head)
        let pattern_child: String = child(path, "pattern")
        let records: String = self.pattern_records(pattern_child, pattern)
        builder.text(records)
        free_string(records)
        let guard: Int = self.record_value(base, hir_arm_slot_guard())
        if guard >= 0 {
            let guard_child: String = child(path, "guard")
            let records: String = self.expr_records(guard_child, guard)
            builder.text(records)
            free_string(records)
        }
        let body: Int = self.record_value(base, hir_arm_slot_body())
        if body >= 0 {
            let body_child: String = child(path, "body")
            let records: String = self.expr_records(body_child, body)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    fn call_arg_records(&self, path: String, base: Int) -> String {
        let kind: Int = self.record_value(base, hir_call_arg_slot_kind())
        let value: Int = self.record_value(base, hir_call_arg_slot_value())
        if kind == hir_call_arg_named() {
            let name_start: Int = self.record_value(base, hir_call_arg_slot_name_start())
            let name_end: Int = self.record_value(base, hir_call_arg_slot_name_end())
            var extras: String = attr_str("name", self.record_str(base, hir_call_arg_slot_name()))
            extras = add(extras, self.span_attr("name_span", name_start, name_end))
            var builder: Line = line_new()
            let head: String = self.node_text(path, "CallArgNamed", name_start, name_end, extras)
            builder.text(head)
            free_string(head)
            let child: String = child(path, "value")
            let records: String = self.expr_records(child, value)
            builder.text(records)
            free_string(records)
            free_string(path)
            return builder.finish()
        }
        let start: Int = hir_entry_start(self.d_hir, ARENA_EXPR, value)
        let end: Int = hir_entry_end(self.d_hir, ARENA_EXPR, value)
        var builder: Line = line_new()
        let head: String = self.node_text(path, "CallArgPositional", start, end, "")
        builder.text(head)
        free_string(head)
        let child: String = child(path, "value")
        let records: String = self.expr_records(child, value)
        builder.text(records)
        free_string(records)
        free_string(path)
        return builder.finish()
    }

    fn litfield_records(&self, path: String, base: Int) -> String {
        let name_start: Int = self.record_value(base, hir_litfield_slot_name_start())
        let name_end: Int = self.record_value(base, hir_litfield_slot_name_end())
        let shorthand: Bool = self.record_flag(base, hir_litfield_slot_flags(), hir_flag_shorthand())
        var extras: String = attr_str("name", self.record_str(base, hir_litfield_slot_name()))
        extras = add(extras, self.span_attr("name_span", name_start, name_end))
        extras = add(extras, attr_bool("is_shorthand", shorthand))
        var builder: Line = line_new()
        let head: String = self.node_text(path, "StructLiteralField", name_start, name_end, extras)
        builder.text(head)
        free_string(head)
        let value: Int = self.record_value(base, hir_litfield_slot_value())
        if value >= 0 {
            let child: String = child(path, "value")
            let records: String = self.expr_records(child, value)
            builder.text(records)
            free_string(records)
        }
        free_string(path)
        return builder.finish()
    }

    // ---- AST subtrees + record helpers --------------------------------

    fn ast_path_records(&self, path: String, ast_id: Int) -> String {
        if ast_id < 0 {
            free_string(path)
            return empty_records()
        }
        return ast_node_records(self.d_ast, self.d_source, ast_id, path)
    }

    /// The base of record `index` in a run of contiguous inline records
    /// (`lower_generics` .. `lower_struct_literal` allocate `first + index*width`).
    fn run_record(&self, first: Int, index: Int, width: Int) -> Int {
        return first + index * width
    }

    /// The id stored at `index` of the run starting at `first`.
    fn run_id(&self, first: Int, index: Int) -> Int {
        return hir_pool_get(self.d_hir, first + index)
    }

    fn record_value(&self, base: Int, slot: Int) -> Int {
        return hir_inline_get(self.d_hir, base, slot)
    }

    fn record_str(&self, base: Int, slot: Int) -> String {
        return hir_string_copy(self.d_hir, self.record_value(base, slot))
    }

    fn record_flag(&self, base: Int, slot: Int, flag: Int) -> Bool {
        let flags: Int = self.record_value(base, slot)
        return (flags & flag) != 0
    }

    fn record_span_attr(&self, base: Int, key: String, start_slot: Int, end_slot: Int) -> String {
        return self.span_attr(key, self.record_value(base, start_slot), self.record_value(base, end_slot))
    }

    /// ` key="l:c-l:c"` for a span, from the shared line index.
    fn span_attr(&self, key: String, start: Int, end: Int) -> String {
        let span: String = span_text(self.d_lines, start, end)
        let attribute: String = attr_str(key, span)
        free_string(span)
        return attribute
    }

    /// One `NODE ...` record ending in a newline; releases `extras`.
    fn node_text(&self, path: String, kind: String, start: Int, end: Int, extras: String) -> String {
        let span: String = span_text(self.d_lines, start, end)
        let bytes: String = byte_range(start, end)
        var builder: Line = line_new()
        builder.text("NODE")
        builder.text(attr_str("path", path))
        builder.text(attr_str("kind", kind))
        builder.text(attr_str("span", span))
        builder.text(attr_str("bytes", bytes))
        builder.text(extras)
        builder.byte(BYTE_NEWLINE)
        free_string(span)
        free_string(bytes)
        free_string(extras)
        return builder.finish()
    }
}

// ---- free helpers ---------------------------------------------------------

fn empty_records() -> String {
    var builder: Line = line_new()
    return builder.finish()
}

/// `left + right`, releasing both operands.
fn add(left: String, right: String) -> String {
    var builder: Line = line_new()
    builder.text(left)
    builder.text(right)
    free_string(left)
    free_string(right)
    return builder.finish()
}

/// `path + "." + label`; `path` stays valid.
fn child(path: String, label: String) -> String {
    var builder: Line = line_new()
    builder.text(path)
    builder.text(".")
    builder.text(label)
    return builder.finish()
}

/// `path + "." + label + "." + index`; `path` stays valid.
fn child_index(path: String, label: String, index: Int) -> String {
    var builder: Line = line_new()
    builder.text(path)
    builder.text(".")
    builder.text(label)
    builder.text(".")
    builder.number(index)
    return builder.finish()
}

/// `label + "." + index`, for the module level (`item.0`, `use.0`, ...).
fn indexed_path(label: String, index: Int) -> String {
    var builder: Line = line_new()
    builder.text(label)
    builder.text(".")
    builder.number(index)
    return builder.finish()
}

/// `prefix + number`, used for diagnostic codes (`E-LOWER-1`).
fn prefixed_code(prefix: String, index: Int) -> String {
    var builder: Line = line_new()
    builder.text(prefix)
    builder.number(index)
    return builder.finish()
}

/// Decimal text of `value` (including the minus sign).
fn int_text(value: Int) -> String {
    var builder: Line = line_new()
    builder.number(value)
    return builder.finish()
}

/// `"start-end"` byte range text.
fn byte_range(start: Int, end: Int) -> String {
    var builder: Line = line_new()
    builder.number(start)
    builder.text("-")
    builder.number(end)
    return builder.finish()
}

fn vis_text(is_public: Bool) -> String {
    if is_public {
        return "public"
    }
    return "private"
}

fn receiver_text(kind: Int) -> String {
    if kind == hir_receiver_kind_readonly() {
        return "readonly"
    }
    if kind == hir_receiver_kind_mutable() {
        return "mutable"
    }
    if kind == hir_receiver_kind_move() {
        return "move"
    }
    if kind == hir_receiver_kind_value() {
        return "exclusive"
    }
    if kind == hir_receiver_kind_shared() {
        return "shared"
    }
    return ""
}

fn variant_shape_text(shape: Int) -> String {
    if shape == hir_variant_shape_unit() {
        return "unit"
    }
    if shape == hir_variant_shape_tuple() {
        return "tuple"
    }
    if shape == hir_variant_shape_struct() {
        return "struct"
    }
    return ""
}

fn diag_message(kind: Int) -> String {
    if kind == hir_diag_or_pattern_top_level() {
        return "or patterns are only supported at the top level of a match arm"
    }
    if kind == hir_diag_range_pattern_top_level() {
        return "range patterns are only supported at the top level of a match arm"
    }
    if kind == hir_diag_or_pattern_binding_mismatch() {
        return "or-pattern alternatives must bind the same names"
    }
    return ""
}
