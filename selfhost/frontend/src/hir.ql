package selfhost.frontend.hir

// DP3 HIR arena: the flat, allocation-ordered contract between the P1-style
// lowering pass (writer) and the HIR dump (reader). It is the Qlang mirror of
// `crates/ql-hir/src/{node,body,ids}.rs`.
//
// Layout
//   `HirModule` owns 7 arena pools (`arena_items`, `arena_types`,
//   `arena_blocks`, `arena_stmts`, `arena_patterns`, `arena_exprs`,
//   `arena_locals`) of 5-scalar `HirEntry` slots, one shared `pool_lists`
//   `Vec[Int]` and one interned `pool_strings` `Vec[String]`.
//
//   An arena id is a dense `Int` (append order inside its own arena), so the
//   seven Rust newtypes (`ItemId` .. `LocalId`) all become `Int` and every
//   cross-arena reference is an `Int`. `0 - 1` is the absent sentinel; inside
//   arena payloads every optional id is `0 - 1`, `Option`/`Result` never enter
//   this model (pattern diagnostics are a flat run in `pool_lists`).
//
//   `HirEntry` holds `e_kind`, `e_start`, `e_end`, `e_flags`, `e_payload`.
//   `e_payload` is the first index of a fixed-width payload run in
//   `pool_lists`; the width is fixed per arena (see `hir_arena_width`). Scalar
//   fields (any kind) are read/written by slot number (`hir_entry_get` /
//   `hir_entry_set`), which keeps the model extensible: adding a field is a
//   slot-table change, never a layout change. Names and literal text are
//   interned string ids into `pool_strings` (`hir_intern`).
//
//   Inline Rust structs (Function params/generics/where, Struct/Enum fields,
//   Enum variants, Trait/Impl/Extend/ExternBlock methods, MatchArm, CallArg,
//   StructLiteralField, PatternField, Local) are not arena entities: they are
//   fixed-width records in `pool_lists`, referenced by `(first, count)`
//   payload slots. `hir_inline_new(handle, width)` reserves one record and
//   returns its first pool index; fields are `hir_inline_get`/`_set` by slot.
//   Trait/Impl/Extend/ExternBlock methods are represented as item ids (kind
//   `Function`) in a pool run so a method keeps a stable `ItemId`.
//
// Post-order contract (load-bearing: HIR ids must equal the reference dump's
// `id=` values, which come from Rust lowering's allocation order)
//   1. Every child (arena child, method item, inline record, `pool_lists` run)
//      is appended before the entry that references it. Ids are therefore
//      strictly increasing from leaves to roots.
//   2. A parent's payload points at already-complete child ids/runs; the
//      reader may walk `arena_*` from id 0 upwards and every referenced id is
//      already materialised.
//   3. Entries are never removed or reordered after insert. `hir_module_*`
//      setters only patch Module-level runs (uses/items/diagnostics), which
//      are assembled after the items they point at.
//
// Module-level fields mirror Rust `Module`: `module_package` (AST `Package`
// node id, `0 - 1` absent), `uses` (pool run of AST `Use` node ids), `items`
// (pool run of `ItemId`s), `diagnostics` (pool run of `[kind, start, end]`
// triples, see `hir_diag_*`).
//
// Public surface is primitive-only (`Int`, `Bool`, `String`, `StringView`,
// `*mut U8`) on purpose: `ql` has no cross-package `pub const`, and a struct
// value must not cross a package boundary, so the opaque `*mut U8` handle
// (address of a heap `HirModule`) is the only thing callers outside this
// package touch. Tests and the dump/lowering passes use these `hir_*`
// functions; `src/lib.ql` re-exports them as the package root later (H1w).
//
// Arena tags: `hir_arena_*` -> 0..6, `hir_arena_none()` -> `0 - 1`.
// Entry kind codes are 1-based per arena (`0` = unknown/invalid).
// Flag bits are shared across arenas; a bit means the same everywhere.
//
// ---- payload slot tables (fixed widths) ------------------------------------
//
// items (width 23):
//   0 name (string id)          1 name_start              2 name_end
//   3 abi (string id, -1 none)  4 generic_first            5 generic_count
//   6 param_first               7 param_count              8 ret_ty (-1 none)
//   9 where_first              10 where_count             11 body (block id, -1)
//  12 value_ty                 13 value_expr (expr id, -1)
//  14 field_first              15 field_count
//  16 variant_first            17 variant_count
//  18 method_first             19 method_count
//  20 trait_ty                 21 target_ty
//  22 decl_start (Function: `fn` keyword offset; 0 = entry start)
//   kind 1 Function: generic/param/ret/where/body, flags async/unsafe/public
//   kind 2 Const / 3 Static: value_ty/value_expr, flags public
//   kind 4 Struct: generic/field, flags extern/data/public
//   kind 5 Enum: generic/variant, flags extern/public
//   kind 6 Trait: generic/method, flags public
//   kind 7 Impl: generic/trait_ty/target_ty/where/method
//   kind 8 Extend: generic/target_ty/where/method
//   kind 9 TypeAlias: generic/value_ty, flags opaque/public
//   kind 10 ExternBlock: abi/method, flags public
//
// types (width 10):
//   0 inner       1 element      2 len_kind (0 none / 1 known / 2 generic)
//   3 len_value   4 path (AST Path node id, -1)
//   5 arg_first   6 arg_count    7 ret          8 item_first    9 item_count
//   kind 1 Pointer: inner, flag pointer_const
//   kind 2 Array: element/len_kind/len_value
//   kind 3 Named: path + arg run (type ids)
//   kind 4 Tuple: item run (type ids)
//   kind 5 Callable: arg run (param type ids) + ret
//
// blocks (width 3): 0 stmt_first (stmt id run) 1 stmt_count 2 tail (-1 none)
//
// stmts (width 9):
//   0 pattern  1 ty  2 value  3 condition  4 body  5 iterable  6 expr  7 aux0  8 aux1
//   kind 1 Let{pattern,ty,value}, flags mutable
//   kind 2 Return{value}   kind 3 Defer{value}   kind 4 Break   kind 5 Continue
//   kind 6 While{condition,body}   kind 7 Loop{body}
//   kind 8 For{pattern,iterable,body}, flags for_await
//   kind 9 Expr{expr}, flags terminated
//
// patterns (width 9):
//   0 local  1 path  2 item_first  3 item_count  4 text  5 field_first
//   6 field_count  7 detail (bool value)  8 aux0
//   kind 1 Binding{local}   kind 2 Tuple{item run}   kind 3 Array{item run}
//   kind 4 Path{path}   kind 5 TupleStruct{path,item run}
//   kind 6 Struct{path,field run}, flags has_rest
//   kind 7 Integer{text}   kind 8 String{text}   kind 9 Bool{detail}
//   kind 10 None   kind 11 Wildcard
//
// exprs (width 23):
//   0 name  1 text  2 detail  3 op  4 path  5 list_first  6 list_count
//   7 block  8 left  9 ty  10 field (member name id)  11 field_start
//  12 field_end  13 len_kind  14 len_value  15 len_start  16 len_end
//  17 arg_first  18 arg_count  19 arms_first  20 arms_count  21 field_first
//  22 field_count
//   kind 1 Name{name}   kind 2 Integer{text}   kind 3 String{text}, flags format_string
//   kind 4 Bool{detail}   kind 5 None   kind 6 Tuple{list run}   kind 7 Array{list run}
//   kind 8 RepeatArray{left=value,len_kind,len_value,len span}
//   kind 9 Block{block}   kind 10 Unsafe{block}   kind 11 Go{left}
//   kind 12 Scope{block}  kind 13 If{left=condition,block=then,left of else? see below}
//   kind 14 Match{left=value,arm run}   kind 15 Closure{left=move flag?,list=param local ids,right=body}
//   kind 16 Call{left=callee,arg run}   kind 17 Member{left=object,field,field span}
//   kind 18 Bracket{left=target,list run}   kind 19 StructLiteral{path,litfield run}
//   kind 20 Binary{left,op,right}   kind 21 Unary{op,left}   kind 22 Question{left}
//   kind 23 Cast{left,ty}   kind 24 SizeOf{ty}, flags is_align
//
// locals (width 4): 0 name 1 ty 2 decl_offset 3 aux0
//   span is the local span; flags synth_range marks the synthesized
//   `__range_<decl_offset>` binding of a range pattern.
//
// ---- inline record layouts (all fields are pool slots) ---------------------
//
// GenericParam (width 5): 0 name 1 name_start 2 name_end 3 bound_first 4 bound_count
//   bound run = AST `Path` node ids.
// WherePredicate (width 3): 0 target_ty 1 bound_first 2 bound_count
// Param (width 8): 0 kind (1 regular / 2 receiver) 1 start 2 end 3 name 4 ty
//   5 default (expr id, -1) 6 receiver_kind (1..5) 7 aux0
// Field (width 6): 0 flags (public bit) 1 name 2 name_start 3 name_end 4 ty 5 default
// EnumVariant (width 8): 0 name 1 name_start 2 name_end 3 shape (1 unit/2 tuple/3 struct)
//   4 tuple_type_first 5 tuple_type_count 6 struct_field_first 7 struct_field_count
// MatchArm (width 3): 0 pattern 1 guard (expr id, -1) 2 body (expr id)
// CallArg (width 5): 0 kind (1 positional / 2 named) 1 name 2 name_start 3 name_end 4 value
// StructLiteralField (width 5): 0 name 1 name_start 2 name_end 3 value 4 flags (shorthand)
// PatternField (width 5): 0 name 1 name_start 2 name_end 3 pattern 4 flags (shorthand)
// PatternLoweringDiagnostic (width 3): 0 kind 1 start 2 end
//
// The snapshot/append API is intent-revealing rather than minimal: the dump
// (H1b) validates the kind table, the lowering (H1b) writes payload slots by
// name via the `*_slot_*` functions below, and every reader answers a
// documented default (0 / false / empty view) for an invalid id instead of
// trapping.

use std.array.Vec as Vec
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.io.free_string as free_string
use std.string.String.{len, view}
use std.string.StringView as StringView
use std.string.StringView.{copy, order}

// ---- arena tags ------------------------------------------------------------

/// Arena tag of items (`ItemId`): `0`.
pub fn hir_arena_item() -> Int { return 0 }
/// Arena tag of types (`TypeId`): `1`.
pub fn hir_arena_type() -> Int { return 1 }
/// Arena tag of blocks (`BlockId`): `2`.
pub fn hir_arena_block() -> Int { return 2 }
/// Arena tag of statements (`StmtId`): `3`.
pub fn hir_arena_stmt() -> Int { return 3 }
/// Arena tag of patterns (`PatternId`): `4`.
pub fn hir_arena_pattern() -> Int { return 4 }
/// Arena tag of expressions (`ExprId`): `5`.
pub fn hir_arena_expr() -> Int { return 5 }
/// Arena tag of locals (`LocalId`): `6`.
pub fn hir_arena_local() -> Int { return 6 }

/// The absent arena tag: `0 - 1`.
pub fn hir_arena_none() -> Int { return 0 - 1 }
/// The absent id sentinel: `0 - 1`.
pub fn hir_id_none() -> Int { return 0 - 1 }

// ---- flag bits (shared across arenas) --------------------------------------

/// `Visibility::Public` on items/fields.
pub fn hir_flag_public() -> Int { return 1 }
/// `Function::is_async`.
pub fn hir_flag_async() -> Int { return 2 }
/// `Function::is_unsafe`.
pub fn hir_flag_unsafe() -> Int { return 4 }
/// `StmtLet::mutable`.
pub fn hir_flag_mutable() -> Int { return 8 }
/// `Struct/Enum::is_extern`.
pub fn hir_flag_extern() -> Int { return 16 }
/// `Struct::is_data`.
pub fn hir_flag_data() -> Int { return 32 }
/// `TypeAlias::is_opaque`.
pub fn hir_flag_opaque() -> Int { return 64 }
/// `StmtExpr::terminated`.
pub fn hir_flag_terminated() -> Int { return 128 }
/// `StmtFor::is_await`.
pub fn hir_flag_for_await() -> Int { return 256 }
/// `ExprClosure::is_move`.
pub fn hir_flag_move_closure() -> Int { return 512 }
/// `ExprString::is_format`.
pub fn hir_flag_format_string() -> Int { return 1024 }
/// `PatternBool` value is stored in the `detail` slot; this bit mirrors it.
pub fn hir_flag_bool_value() -> Int { return 2048 }
/// `PatternStruct::has_rest`.
pub fn hir_flag_has_rest() -> Int { return 4096 }
/// `StructLiteralField::is_shorthand` / `PatternField::is_shorthand`.
pub fn hir_flag_shorthand() -> Int { return 8192 }
/// `TypePointer::is_const`.
pub fn hir_flag_pointer_const() -> Int { return 16384 }
/// `ExprSizeOf::is_align`.
pub fn hir_flag_is_align() -> Int { return 32768 }
/// Synthesized `__range_<offset>` local (range pattern binding).
pub fn hir_flag_synth_range() -> Int { return 65536 }

// ---- item kinds (`ItemKind` in node.rs, 10) --------------------------------

/// `ItemKind::Function`.
pub fn hir_item_kind_function() -> Int { return 1 }
/// `ItemKind::Const`.
pub fn hir_item_kind_const() -> Int { return 2 }
/// `ItemKind::Static`.
pub fn hir_item_kind_static() -> Int { return 3 }
/// `ItemKind::Struct`.
pub fn hir_item_kind_struct() -> Int { return 4 }
/// `ItemKind::Enum`.
pub fn hir_item_kind_enum() -> Int { return 5 }
/// `ItemKind::Trait`.
pub fn hir_item_kind_trait() -> Int { return 6 }
/// `ItemKind::Impl`.
pub fn hir_item_kind_impl() -> Int { return 7 }
/// `ItemKind::Extend`.
pub fn hir_item_kind_extend() -> Int { return 8 }
/// `ItemKind::TypeAlias`.
pub fn hir_item_kind_type_alias() -> Int { return 9 }
/// `ItemKind::ExternBlock`.
pub fn hir_item_kind_extern_block() -> Int { return 10 }
/// Number of item kinds (`ItemKind` variants).
pub fn hir_item_kind_count() -> Int { return 10 }

// ---- type kinds (`TypeKind`, 5) --------------------------------------------

/// `TypeKind::Pointer`.
pub fn hir_type_kind_pointer() -> Int { return 1 }
/// `TypeKind::Array`.
pub fn hir_type_kind_array() -> Int { return 2 }
/// `TypeKind::Named`.
pub fn hir_type_kind_named() -> Int { return 3 }
/// `TypeKind::Tuple`.
pub fn hir_type_kind_tuple() -> Int { return 4 }
/// `TypeKind::Callable`.
pub fn hir_type_kind_callable() -> Int { return 5 }
/// Number of type kinds.
pub fn hir_type_kind_count() -> Int { return 5 }

// ---- stmt kinds (`StmtKind`, 9) --------------------------------------------

/// `StmtKind::Let`.
pub fn hir_stmt_kind_let() -> Int { return 1 }
/// `StmtKind::Return`.
pub fn hir_stmt_kind_return() -> Int { return 2 }
/// `StmtKind::Defer`.
pub fn hir_stmt_kind_defer() -> Int { return 3 }
/// `StmtKind::Break`.
pub fn hir_stmt_kind_break() -> Int { return 4 }
/// `StmtKind::Continue`.
pub fn hir_stmt_kind_continue() -> Int { return 5 }
/// `StmtKind::While`.
pub fn hir_stmt_kind_while() -> Int { return 6 }
/// `StmtKind::Loop`.
pub fn hir_stmt_kind_loop() -> Int { return 7 }
/// `StmtKind::For`.
pub fn hir_stmt_kind_for() -> Int { return 8 }
/// `StmtKind::Expr`.
pub fn hir_stmt_kind_expr() -> Int { return 9 }
/// Number of statement kinds.
pub fn hir_stmt_kind_count() -> Int { return 9 }

// ---- pattern kinds (`PatternKind`, 11) -------------------------------------

/// `PatternKind::Binding`.
pub fn hir_pattern_kind_binding() -> Int { return 1 }
/// `PatternKind::Tuple`.
pub fn hir_pattern_kind_tuple() -> Int { return 2 }
/// `PatternKind::Array`.
pub fn hir_pattern_kind_array() -> Int { return 3 }
/// `PatternKind::Path`.
pub fn hir_pattern_kind_path() -> Int { return 4 }
/// `PatternKind::TupleStruct`.
pub fn hir_pattern_kind_tuple_struct() -> Int { return 5 }
/// `PatternKind::Struct`.
pub fn hir_pattern_kind_struct() -> Int { return 6 }
/// `PatternKind::Integer`.
pub fn hir_pattern_kind_integer() -> Int { return 7 }
/// `PatternKind::String`.
pub fn hir_pattern_kind_string() -> Int { return 8 }
/// `PatternKind::Bool`.
pub fn hir_pattern_kind_bool() -> Int { return 9 }
/// `PatternKind::NoneLiteral`.
pub fn hir_pattern_kind_none() -> Int { return 10 }
/// `PatternKind::Wildcard`.
pub fn hir_pattern_kind_wildcard() -> Int { return 11 }
/// Number of pattern kinds.
pub fn hir_pattern_kind_count() -> Int { return 11 }

// ---- expr kinds (`ExprKind`, 24) -------------------------------------------

/// `ExprKind::Name`.
pub fn hir_expr_kind_name() -> Int { return 1 }
/// `ExprKind::Integer`.
pub fn hir_expr_kind_integer() -> Int { return 2 }
/// `ExprKind::String`.
pub fn hir_expr_kind_string() -> Int { return 3 }
/// `ExprKind::Bool`.
pub fn hir_expr_kind_bool() -> Int { return 4 }
/// `ExprKind::NoneLiteral`.
pub fn hir_expr_kind_none() -> Int { return 5 }
/// `ExprKind::Tuple`.
pub fn hir_expr_kind_tuple() -> Int { return 6 }
/// `ExprKind::Array`.
pub fn hir_expr_kind_array() -> Int { return 7 }
/// `ExprKind::RepeatArray`.
pub fn hir_expr_kind_repeat_array() -> Int { return 8 }
/// `ExprKind::Block`.
pub fn hir_expr_kind_block() -> Int { return 9 }
/// `ExprKind::Unsafe`.
pub fn hir_expr_kind_unsafe() -> Int { return 10 }
/// `ExprKind::Go`.
pub fn hir_expr_kind_go() -> Int { return 11 }
/// `ExprKind::Scope`.
pub fn hir_expr_kind_scope() -> Int { return 12 }
/// `ExprKind::If`.
pub fn hir_expr_kind_if() -> Int { return 13 }
/// `ExprKind::Match`.
pub fn hir_expr_kind_match() -> Int { return 14 }
/// `ExprKind::Closure`.
pub fn hir_expr_kind_closure() -> Int { return 15 }
/// `ExprKind::Call`.
pub fn hir_expr_kind_call() -> Int { return 16 }
/// `ExprKind::Member`.
pub fn hir_expr_kind_member() -> Int { return 17 }
/// `ExprKind::Bracket`.
pub fn hir_expr_kind_bracket() -> Int { return 18 }
/// `ExprKind::StructLiteral`.
pub fn hir_expr_kind_struct_literal() -> Int { return 19 }
/// `ExprKind::Binary`.
pub fn hir_expr_kind_binary() -> Int { return 20 }
/// `ExprKind::Unary`.
pub fn hir_expr_kind_unary() -> Int { return 21 }
/// `ExprKind::Question`.
pub fn hir_expr_kind_question() -> Int { return 22 }
/// `ExprKind::Cast`.
pub fn hir_expr_kind_cast() -> Int { return 23 }
/// `ExprKind::SizeOf`.
pub fn hir_expr_kind_size_of() -> Int { return 24 }
/// Number of expression kinds.
pub fn hir_expr_kind_count() -> Int { return 24 }

// ---- inline discriminator codes -------------------------------------------

/// `Param::Regular`.
pub fn hir_param_kind_regular() -> Int { return 1 }
/// `Param::Receiver`.
pub fn hir_param_kind_receiver() -> Int { return 2 }
/// `ReceiverKind::ReadOnly` (mirrors the AST receiver code table).
pub fn hir_receiver_kind_readonly() -> Int { return 1 }
/// `ReceiverKind::Mutable`.
pub fn hir_receiver_kind_mutable() -> Int { return 2 }
/// `ReceiverKind::Move`.
pub fn hir_receiver_kind_move() -> Int { return 3 }
/// `ReceiverKind::Value`.
pub fn hir_receiver_kind_value() -> Int { return 4 }
/// `ReceiverKind::Shared`.
pub fn hir_receiver_kind_shared() -> Int { return 5 }
/// `VariantFields::Unit`.
pub fn hir_variant_shape_unit() -> Int { return 1 }
/// `VariantFields::Tuple`.
pub fn hir_variant_shape_tuple() -> Int { return 2 }
/// `VariantFields::Struct`.
pub fn hir_variant_shape_struct() -> Int { return 3 }
/// `CallArg::Positional`.
pub fn hir_call_arg_positional() -> Int { return 1 }
/// `CallArg::Named`.
pub fn hir_call_arg_named() -> Int { return 2 }
/// `ArrayLen` absent (unlikely; kept for symmetry).
pub fn hir_array_len_none() -> Int { return 0 }
/// `ArrayLen::Known`.
pub fn hir_array_len_known() -> Int { return 1 }
/// `ArrayLen::Generic`.
pub fn hir_array_len_generic() -> Int { return 2 }
/// "or patterns are only supported at the top level of a match arm".
pub fn hir_diag_or_pattern_top_level() -> Int { return 1 }
/// "range patterns are only supported at the top level of a match arm".
pub fn hir_diag_range_pattern_top_level() -> Int { return 2 }
/// "or-pattern alternatives must bind the same names".
pub fn hir_diag_or_pattern_binding_mismatch() -> Int { return 3 }

// ---- item payload slot codes (width 23) ------------------------------------

/// Slot of the interned item name (`-1` when absent).
pub fn hir_item_slot_name() -> Int { return 0 }
/// Slot of the item name span start.
pub fn hir_item_slot_name_start() -> Int { return 1 }
/// Slot of the item name span end.
pub fn hir_item_slot_name_end() -> Int { return 2 }
/// Slot of the interned ABI string (`ExternBlock`, `Function`).
pub fn hir_item_slot_abi() -> Int { return 3 }
/// Slot of the first generic-parameter record (width 5).
pub fn hir_item_slot_generic_first() -> Int { return 4 }
/// Slot of the generic-parameter record count.
pub fn hir_item_slot_generic_count() -> Int { return 5 }
/// Slot of the first parameter record (width 8).
pub fn hir_item_slot_param_first() -> Int { return 6 }
/// Slot of the parameter record count.
pub fn hir_item_slot_param_count() -> Int { return 7 }
/// Slot of the return type id (`-1` when absent).
pub fn hir_item_slot_ret_ty() -> Int { return 8 }
/// Slot of the first where-predicate record (width 3).
pub fn hir_item_slot_where_first() -> Int { return 9 }
/// Slot of the where-predicate record count.
pub fn hir_item_slot_where_count() -> Int { return 10 }
/// Slot of the function body block id (`-1` when absent).
pub fn hir_item_slot_body() -> Int { return 11 }
/// Slot of the declared/aliased type id (`Const`/`Static`/`TypeAlias`).
pub fn hir_item_slot_value_ty() -> Int { return 12 }
/// Slot of the initializer expression id (`Const`/`Static`).
pub fn hir_item_slot_value_expr() -> Int { return 13 }
/// Slot of the first field record (width 6).
pub fn hir_item_slot_field_first() -> Int { return 14 }
/// Slot of the field record count.
pub fn hir_item_slot_field_count() -> Int { return 15 }
/// Slot of the first variant record (width 8).
pub fn hir_item_slot_variant_first() -> Int { return 16 }
/// Slot of the variant record count.
pub fn hir_item_slot_variant_count() -> Int { return 17 }
/// Slot of the first method item id run (`Trait`/`Impl`/`Extend`/`ExternBlock`).
pub fn hir_item_slot_method_first() -> Int { return 18 }
/// Slot of the method item id count.
pub fn hir_item_slot_method_count() -> Int { return 19 }
/// Slot of the `Impl` trait type id (`-1` for inherent impls).
pub fn hir_item_slot_trait_ty() -> Int { return 20 }
/// Slot of the `Impl`/`Extend` target type id.
pub fn hir_item_slot_target_ty() -> Int { return 21 }
/// Slot of the declaration start offset (`Function`: the `fn` keyword; the
/// entry span keeps the item span with its modifiers).
pub fn hir_item_slot_decl_start() -> Int { return 22 }

// ---- type payload slot codes (width 10) ------------------------------------

/// Slot of the pointee type id.
pub fn hir_type_slot_inner() -> Int { return 0 }
/// Slot of the array element type id.
pub fn hir_type_slot_element() -> Int { return 1 }
/// Slot of the `ArrayLen` discriminator (0 none / 1 known / 2 generic).
pub fn hir_type_slot_len_kind() -> Int { return 2 }
/// Slot of the `ArrayLen` payload (element count or interned generic name).
pub fn hir_type_slot_len_value() -> Int { return 3 }
/// Slot of the AST `Path` node id of a named type.
pub fn hir_type_slot_path() -> Int { return 4 }
/// Slot of the first type-id run (named args / callable params).
pub fn hir_type_slot_arg_first() -> Int { return 5 }
/// Slot of the type-id run count.
pub fn hir_type_slot_arg_count() -> Int { return 6 }
/// Slot of the callable return type id.
pub fn hir_type_slot_ret() -> Int { return 7 }
/// Slot of the first tuple element type id run.
pub fn hir_type_slot_item_first() -> Int { return 8 }
/// Slot of the tuple element type id count.
pub fn hir_type_slot_item_count() -> Int { return 9 }

// ---- block payload slot codes (width 3) ------------------------------------

/// Slot of the first statement id run.
pub fn hir_block_slot_stmt_first() -> Int { return 0 }
/// Slot of the statement id count.
pub fn hir_block_slot_stmt_count() -> Int { return 1 }
/// Slot of the block tail expression id (`-1` when absent).
pub fn hir_block_slot_tail() -> Int { return 2 }

// ---- stmt payload slot codes (width 9) -------------------------------------

/// Slot of the statement pattern id.
pub fn hir_stmt_slot_pattern() -> Int { return 0 }
/// Slot of the statement type id (`Let` annotation).
pub fn hir_stmt_slot_ty() -> Int { return 1 }
/// Slot of the statement value/return/defer expression id.
pub fn hir_stmt_slot_value() -> Int { return 2 }
/// Slot of the `while` condition expression id.
pub fn hir_stmt_slot_condition() -> Int { return 3 }
/// Slot of the loop body block id.
pub fn hir_stmt_slot_body() -> Int { return 4 }
/// Slot of the `for` iterable expression id.
pub fn hir_stmt_slot_iterable() -> Int { return 5 }
/// Slot of the `Expr` statement expression id.
pub fn hir_stmt_slot_expr() -> Int { return 6 }
/// Reserved auxiliary slot 0.
pub fn hir_stmt_slot_aux0() -> Int { return 7 }
/// Reserved auxiliary slot 1.
pub fn hir_stmt_slot_aux1() -> Int { return 8 }

// ---- pattern payload slot codes (width 9) ----------------------------------

/// Slot of the binding local id.
pub fn hir_pattern_slot_local() -> Int { return 0 }
/// Slot of the AST `Path` node id.
pub fn hir_pattern_slot_path() -> Int { return 1 }
/// Slot of the first sub-pattern id run.
pub fn hir_pattern_slot_item_first() -> Int { return 2 }
/// Slot of the sub-pattern id count.
pub fn hir_pattern_slot_item_count() -> Int { return 3 }
/// Slot of the interned literal text (`Integer`/`String`).
pub fn hir_pattern_slot_text() -> Int { return 4 }
/// Slot of the first pattern-field record (width 5).
pub fn hir_pattern_slot_field_first() -> Int { return 5 }
/// Slot of the pattern-field record count.
pub fn hir_pattern_slot_field_count() -> Int { return 6 }
/// Slot of the boolean payload (0/1) for `PatternBool`.
pub fn hir_pattern_slot_detail() -> Int { return 7 }
/// Reserved auxiliary slot.
pub fn hir_pattern_slot_aux0() -> Int { return 8 }

// ---- expr payload slot codes (width 23) ------------------------------------

/// Slot of the interned `Name` text.
pub fn hir_expr_slot_name() -> Int { return 0 }
/// Slot of the interned literal text (`Integer`/`String`).
pub fn hir_expr_slot_text() -> Int { return 1 }
/// Slot of the boolean payload (0/1) for `ExprBool`.
pub fn hir_expr_slot_detail() -> Int { return 2 }
/// Slot of the operator code (`Binary`/`Unary`).
pub fn hir_expr_slot_op() -> Int { return 3 }
/// Slot of the AST `Path` node id (`StructLiteral`).
pub fn hir_expr_slot_path() -> Int { return 4 }
/// Slot of the first expression id run (tuple/array/bracket/closure params).
pub fn hir_expr_slot_list_first() -> Int { return 5 }
/// Slot of the expression id run count.
pub fn hir_expr_slot_list_count() -> Int { return 6 }
/// Slot of the block id (`Block`/`Unsafe`/`Scope`/`If` then branch).
pub fn hir_expr_slot_block() -> Int { return 7 }
/// Slot of the primary child expression id (callee/object/condition/value/left).
pub fn hir_expr_slot_left() -> Int { return 8 }
/// Slot of the cast/sizeof type id.
pub fn hir_expr_slot_ty() -> Int { return 9 }
/// Slot of the interned member field name.
pub fn hir_expr_slot_field() -> Int { return 10 }
/// Slot of the member field name span start.
pub fn hir_expr_slot_field_start() -> Int { return 11 }
/// Slot of the member field name span end.
pub fn hir_expr_slot_field_end() -> Int { return 12 }
/// Slot of the `ArrayLen` discriminator of `RepeatArray`.
pub fn hir_expr_slot_len_kind() -> Int { return 13 }
/// Slot of the `ArrayLen` payload of `RepeatArray`.
pub fn hir_expr_slot_len_value() -> Int { return 14 }
/// Slot of the repeat length span start.
pub fn hir_expr_slot_len_start() -> Int { return 15 }
/// Slot of the repeat length span end.
pub fn hir_expr_slot_len_end() -> Int { return 16 }
/// Slot of the first call-argument record (width 5).
pub fn hir_expr_slot_arg_first() -> Int { return 17 }
/// Slot of the call-argument record count.
pub fn hir_expr_slot_arg_count() -> Int { return 18 }
/// Slot of the first match-arm record (width 3).
pub fn hir_expr_slot_arm_first() -> Int { return 19 }
/// Slot of the match-arm record count.
pub fn hir_expr_slot_arm_count() -> Int { return 20 }
/// Slot of the first struct-literal field record (width 5).
pub fn hir_expr_slot_field_first() -> Int { return 21 }
/// Slot of the struct-literal field record count.
pub fn hir_expr_slot_field_count() -> Int { return 22 }

// ---- local payload slot codes (width 4) ------------------------------------

/// Slot of the interned local name.
pub fn hir_local_slot_name() -> Int { return 0 }
/// Slot of the local type id (`-1` when inferred).
pub fn hir_local_slot_ty() -> Int { return 1 }
/// Slot of the byte offset recorded for a synthesized range binding.
pub fn hir_local_slot_decl_offset() -> Int { return 2 }
/// Reserved auxiliary slot.
pub fn hir_local_slot_aux0() -> Int { return 3 }

// ---- inline record widths and constructors --------------------------------

/// Width of one `GenericParam` record.
pub fn hir_generic_width() -> Int { return 5 }
/// Width of one `WherePredicate` record.
pub fn hir_where_width() -> Int { return 3 }
/// Width of one `Param` record.
pub fn hir_param_width() -> Int { return 8 }
/// Width of one `Field` record.
pub fn hir_field_width() -> Int { return 6 }
/// Width of one `EnumVariant` record.
pub fn hir_variant_width() -> Int { return 8 }
/// Width of one `MatchArm` record.
pub fn hir_arm_width() -> Int { return 3 }
/// Width of one `CallArg` record.
pub fn hir_call_arg_width() -> Int { return 5 }
/// Width of one `StructLiteralField` record.
pub fn hir_litfield_width() -> Int { return 5 }
/// Width of one `PatternField` record.
pub fn hir_patfield_width() -> Int { return 5 }
/// Width of one `PatternLoweringDiagnostic` record.
pub fn hir_diag_width() -> Int { return 3 }

// ---- generic-parameter record slots ---------------------------------------

/// Slot of the generic parameter name (string id).
pub fn hir_generic_slot_name() -> Int { return 0 }
/// Slot of the generic parameter name span start.
pub fn hir_generic_slot_name_start() -> Int { return 1 }
/// Slot of the generic parameter name span end.
pub fn hir_generic_slot_name_end() -> Int { return 2 }
/// Slot of the first AST `Path` bound id run.
pub fn hir_generic_slot_bound_first() -> Int { return 3 }
/// Slot of the bound id count.
pub fn hir_generic_slot_bound_count() -> Int { return 4 }

// ---- where-predicate record slots -----------------------------------------

/// Slot of the constrained type id.
pub fn hir_where_slot_target() -> Int { return 0 }
/// Slot of the first AST `Path` bound id run.
pub fn hir_where_slot_bound_first() -> Int { return 1 }
/// Slot of the bound id count.
pub fn hir_where_slot_bound_count() -> Int { return 2 }

// ---- parameter record slots -----------------------------------------------

/// Slot of the parameter discriminator (1 regular / 2 receiver).
pub fn hir_param_slot_kind() -> Int { return 0 }
/// Slot of the parameter span start.
pub fn hir_param_slot_start() -> Int { return 1 }
/// Slot of the parameter span end.
pub fn hir_param_slot_end() -> Int { return 2 }
/// Slot of the interned parameter name.
pub fn hir_param_slot_name() -> Int { return 3 }
/// Slot of the parameter type id.
pub fn hir_param_slot_ty() -> Int { return 4 }
/// Slot of the default expression id (`-1` when absent).
pub fn hir_param_slot_default() -> Int { return 5 }
/// Slot of the receiver kind code (1..5).
pub fn hir_param_slot_receiver_kind() -> Int { return 6 }
/// Reserved auxiliary slot.
pub fn hir_param_slot_aux0() -> Int { return 7 }

// ---- field record slots ---------------------------------------------------

/// Slot of the field flags (public bit).
pub fn hir_field_slot_flags() -> Int { return 0 }
/// Slot of the interned field name.
pub fn hir_field_slot_name() -> Int { return 1 }
/// Slot of the field name span start.
pub fn hir_field_slot_name_start() -> Int { return 2 }
/// Slot of the field name span end.
pub fn hir_field_slot_name_end() -> Int { return 3 }
/// Slot of the field type id.
pub fn hir_field_slot_ty() -> Int { return 4 }
/// Slot of the default expression id (`-1` when absent).
pub fn hir_field_slot_default() -> Int { return 5 }

// ---- enum variant record slots --------------------------------------------

/// Slot of the interned variant name.
pub fn hir_variant_slot_name() -> Int { return 0 }
/// Slot of the variant name span start.
pub fn hir_variant_slot_name_start() -> Int { return 1 }
/// Slot of the variant name span end.
pub fn hir_variant_slot_name_end() -> Int { return 2 }
/// Slot of the field-shape discriminator (1 unit / 2 tuple / 3 struct).
pub fn hir_variant_slot_shape() -> Int { return 3 }
/// Slot of the first tuple element type id run.
pub fn hir_variant_slot_tuple_first() -> Int { return 4 }
/// Slot of the tuple element type id count.
pub fn hir_variant_slot_tuple_count() -> Int { return 5 }
/// Slot of the first struct field record (width 6).
pub fn hir_variant_slot_field_first() -> Int { return 6 }
/// Slot of the struct field record count.
pub fn hir_variant_slot_field_count() -> Int { return 7 }

// ---- match arm record slots ----------------------------------------------

/// Slot of the arm pattern id.
pub fn hir_arm_slot_pattern() -> Int { return 0 }
/// Slot of the arm guard expression id (`-1` when absent).
pub fn hir_arm_slot_guard() -> Int { return 1 }
/// Slot of the arm body expression id.
pub fn hir_arm_slot_body() -> Int { return 2 }

// ---- call argument record slots ------------------------------------------

/// Slot of the argument discriminator (1 positional / 2 named).
pub fn hir_call_arg_slot_kind() -> Int { return 0 }
/// Slot of the interned argument name (named only).
pub fn hir_call_arg_slot_name() -> Int { return 1 }
/// Slot of the argument name span start.
pub fn hir_call_arg_slot_name_start() -> Int { return 2 }
/// Slot of the argument name span end.
pub fn hir_call_arg_slot_name_end() -> Int { return 3 }
/// Slot of the argument value expression id.
pub fn hir_call_arg_slot_value() -> Int { return 4 }

// ---- struct-literal field record slots ------------------------------------

/// Slot of the interned field name.
pub fn hir_litfield_slot_name() -> Int { return 0 }
/// Slot of the field name span start.
pub fn hir_litfield_slot_name_start() -> Int { return 1 }
/// Slot of the field name span end.
pub fn hir_litfield_slot_name_end() -> Int { return 2 }
/// Slot of the field value expression id.
pub fn hir_litfield_slot_value() -> Int { return 3 }
/// Slot of the shorthand flag.
pub fn hir_litfield_slot_flags() -> Int { return 4 }

// ---- pattern field record slots ------------------------------------------

/// Slot of the interned field name.
pub fn hir_patfield_slot_name() -> Int { return 0 }
/// Slot of the field name span start.
pub fn hir_patfield_slot_name_start() -> Int { return 1 }
/// Slot of the field name span end.
pub fn hir_patfield_slot_name_end() -> Int { return 2 }
/// Slot of the field pattern id.
pub fn hir_patfield_slot_pattern() -> Int { return 3 }
/// Slot of the shorthand flag.
pub fn hir_patfield_slot_flags() -> Int { return 4 }

// ---- diagnostic record slots ---------------------------------------------

/// Slot of the diagnostic kind code (see `hir_diag_*`).
pub fn hir_diag_slot_kind() -> Int { return 0 }
/// Slot of the diagnostic span start.
pub fn hir_diag_slot_start() -> Int { return 1 }
/// Slot of the diagnostic span end.
pub fn hir_diag_slot_end() -> Int { return 2 }

// ---- data model -----------------------------------------------------------

/// One arena slot: kind, byte span, shared flag bits and the first index of
/// the payload run in `HirModule.pool_lists`.
pub struct HirEntry {
    e_kind: Int,
    e_start: Int,
    e_end: Int,
    e_flags: Int,
    e_payload: Int,
}

/// The HIR root: seven append-only arenas of `HirEntry`, one shared scalar
/// pool (`pool_lists`) and one interned string pool (`pool_strings`), plus the
/// four Module-level fields (package, uses run, items run, diagnostics run).
pub struct HirModule {
    arena_items: Vec[HirEntry],
    arena_types: Vec[HirEntry],
    arena_blocks: Vec[HirEntry],
    arena_stmts: Vec[HirEntry],
    arena_patterns: Vec[HirEntry],
    arena_exprs: Vec[HirEntry],
    arena_locals: Vec[HirEntry],
    pool_lists: Vec[Int],
    pool_strings: Vec[String],
    module_package: Int,
    module_uses_first: Int,
    module_uses_count: Int,
    module_items_first: Int,
    module_items_count: Int,
    module_diag_first: Int,
    module_diag_count: Int,
}

impl HirModule {
    /// Empty module: seven empty arenas, one empty pool and the interned
    /// empty string at id `0` (so `0` is never a name).
    pub fn new() -> HirModule {
        let items: Vec[HirEntry] = Vec.new(8)
        let types: Vec[HirEntry] = Vec.new(8)
        let blocks: Vec[HirEntry] = Vec.new(8)
        let stmts: Vec[HirEntry] = Vec.new(8)
        let patterns: Vec[HirEntry] = Vec.new(8)
        let exprs: Vec[HirEntry] = Vec.new(8)
        let locals: Vec[HirEntry] = Vec.new(8)
        let pool: Vec[Int] = Vec.new(32)
        var strings: Vec[String] = Vec.new(8)
        strings.push("")
        return HirModule { arena_items: items, arena_types: types, arena_blocks: blocks, arena_stmts: stmts, arena_patterns: patterns, arena_exprs: exprs, arena_locals: locals, pool_lists: pool, pool_strings: strings, module_package: 0 - 1, module_uses_first: 0, module_uses_count: 0, module_items_first: 0, module_items_count: 0, module_diag_first: 0, module_diag_count: 0 }
    }
}

// ---- opaque-handle helpers ------------------------------------------------

fn module_typed(handle: *mut U8) -> *mut HirModule {
    let typed: *mut HirModule = unsafe {
        handle as *mut HirModule
    }
    return typed
}

fn module_read(handle: *mut U8) -> HirModule {
    let typed: *mut HirModule = module_typed(handle)
    let value: HirModule = unsafe {
        *typed
    }
    return value
}

fn module_write(handle: *mut U8, value: HirModule) -> Int {
    let typed: *mut HirModule = module_typed(handle)
    unsafe {
        *typed = value;
    }
    return 0
}

fn pool_load(handle: *mut U8) -> Vec[Int] {
    let typed: *mut HirModule = module_typed(handle)
    let pool: Vec[Int] = unsafe {
        (*typed).pool_lists
    }
    return pool
}

fn strings_load(handle: *mut U8) -> Vec[String] {
    let typed: *mut HirModule = module_typed(handle)
    let strings: Vec[String] = unsafe {
        (*typed).pool_strings
    }
    return strings
}

fn arena_load(handle: *mut U8, arena: Int) -> Vec[HirEntry] {
    let typed: *mut HirModule = module_typed(handle)
    if arena == 0 {
        let entries: Vec[HirEntry] = unsafe {
            (*typed).arena_items
        }
        return entries
    }
    if arena == 1 {
        let entries: Vec[HirEntry] = unsafe {
            (*typed).arena_types
        }
        return entries
    }
    if arena == 2 {
        let entries: Vec[HirEntry] = unsafe {
            (*typed).arena_blocks
        }
        return entries
    }
    if arena == 3 {
        let entries: Vec[HirEntry] = unsafe {
            (*typed).arena_stmts
        }
        return entries
    }
    if arena == 4 {
        let entries: Vec[HirEntry] = unsafe {
            (*typed).arena_patterns
        }
        return entries
    }
    if arena == 5 {
        let entries: Vec[HirEntry] = unsafe {
            (*typed).arena_exprs
        }
        return entries
    }
    if arena == 6 {
        let entries: Vec[HirEntry] = unsafe {
            (*typed).arena_locals
        }
        return entries
    }
    let empty_entries: Vec[HirEntry] = Vec.new(1)
    return empty_entries
}

fn range_ok(handle: *mut U8, first: Int, count: Int) -> Bool {
    if first < 0 {
        return false
    }
    if count < 0 {
        return false
    }
    let pool: Vec[Int] = pool_load(handle)
    let total: Int = first + count
    return total <= pool.len()
}

// ---- module lifecycle -----------------------------------------------------

/// Allocates an empty HIR root on the heap and returns its address as an
/// opaque handle. `none` means the allocation failed.
pub fn hir_module_new() -> *mut U8 {
    let raw: *mut U8 = alloc_bytes(sizeof(HirModule))
    let empty: *mut U8 = none
    if raw == empty {
        return empty
    }
    let typed: *mut HirModule = module_typed(raw)
    let value: HirModule = HirModule.new()
    unsafe {
        *typed = value;
    }
    return raw
}

/// Whether `handle` is a live handle (not `none`).
pub fn hir_module_ok(handle: *mut U8) -> Bool {
    let empty: *mut U8 = none
    return handle != empty
}

/// Releases the seven arenas, the shared pool and the string pool, then the
/// handle block itself. Returns the `release_bytes` result (`0` on success).
pub fn hir_module_free(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let typed: *mut HirModule = module_typed(handle)
    let strings: Vec[String] = unsafe {
        (*typed).pool_strings
    }
    var index: Int = 0
    while index < strings.len() {
        let slot: *mut String = strings.get(index)
        let no_slot: *mut String = none
        if slot != no_slot {
            let owned: String = unsafe {
                *slot
            }
            let freed: Int = free_string(owned)
        }
        index = index + 1
    }
    strings.free()
    let items: Vec[HirEntry] = unsafe {
        (*typed).arena_items
    }
    items.free()
    let types: Vec[HirEntry] = unsafe {
        (*typed).arena_types
    }
    types.free()
    let blocks: Vec[HirEntry] = unsafe {
        (*typed).arena_blocks
    }
    blocks.free()
    let stmts: Vec[HirEntry] = unsafe {
        (*typed).arena_stmts
    }
    stmts.free()
    let patterns: Vec[HirEntry] = unsafe {
        (*typed).arena_patterns
    }
    patterns.free()
    let exprs: Vec[HirEntry] = unsafe {
        (*typed).arena_exprs
    }
    exprs.free()
    let locals: Vec[HirEntry] = unsafe {
        (*typed).arena_locals
    }
    locals.free()
    let pool: Vec[Int] = unsafe {
        (*typed).pool_lists
    }
    pool.free()
    let released: Int = release_bytes(handle)
    return released
}

// ---- module fields --------------------------------------------------------

/// Id of the AST `Package` node this HIR was lowered from (`0 - 1` absent).
pub fn hir_module_package(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let root: HirModule = module_read(handle)
    return root.module_package
}

/// Sets the AST `Package` node id. Always succeeds for a live handle.
pub fn hir_module_set_package(handle: *mut U8, ast_package: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var root: HirModule = module_read(handle)
    root.module_package = ast_package
    let written: Int = module_write(handle, root)
    return true
}

/// First pool index of the use run.
pub fn hir_module_uses_first(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let root: HirModule = module_read(handle)
    return root.module_uses_first
}

/// Length of the use run.
pub fn hir_module_uses_count(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let root: HirModule = module_read(handle)
    return root.module_uses_count
}

/// Replaces the use run with `[first, first + count)`. Rejects an out-of-range
/// run (returns `false`).
pub fn hir_module_set_uses(handle: *mut U8, first: Int, count: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    if !range_ok(handle, first, count) {
        return false
    }
    var root: HirModule = module_read(handle)
    root.module_uses_first = first
    root.module_uses_count = count
    let written: Int = module_write(handle, root)
    return true
}

/// AST `Use` node id at `index` of the use run (`0 - 1` when out of range).
pub fn hir_module_use_at(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    if index < 0 {
        return 0 - 1
    }
    let root: HirModule = module_read(handle)
    if index >= root.module_uses_count {
        return 0 - 1
    }
    let pool: Vec[Int] = root.pool_lists
    let position: Int = root.module_uses_first + index
    if position < 0 {
        return 0 - 1
    }
    if position >= pool.len() {
        return 0 - 1
    }
    let slot: *mut Int = pool.get(position)
    let no_slot: *mut Int = none
    if slot == no_slot {
        return 0 - 1
    }
    return unsafe {
        *slot
    }
}

/// Appends one AST `Use` node id to the use run and returns its pool index.
pub fn hir_module_add_use(handle: *mut U8, ast_use: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    var root: HirModule = module_read(handle)
    var pool: Vec[Int] = root.pool_lists
    let index: Int = pool.len()
    pool.push(ast_use)
    root.pool_lists = pool
    if root.module_uses_count == 0 {
        root.module_uses_first = index
    }
    root.module_uses_count = root.module_uses_count + 1
    let written: Int = module_write(handle, root)
    return index
}

/// First pool index of the item run.
pub fn hir_module_items_first(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let root: HirModule = module_read(handle)
    return root.module_items_first
}

/// Length of the item run.
pub fn hir_module_items_count(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let root: HirModule = module_read(handle)
    return root.module_items_count
}

/// Replaces the item id run with `[first, first + count)`.
pub fn hir_module_set_items(handle: *mut U8, first: Int, count: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    if !range_ok(handle, first, count) {
        return false
    }
    var root: HirModule = module_read(handle)
    root.module_items_first = first
    root.module_items_count = count
    let written: Int = module_write(handle, root)
    return true
}

/// Item id at `index` of the item run (`0 - 1` when out of range).
pub fn hir_module_item_at(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    if index < 0 {
        return 0 - 1
    }
    let root: HirModule = module_read(handle)
    if index >= root.module_items_count {
        return 0 - 1
    }
    let pool: Vec[Int] = root.pool_lists
    let position: Int = root.module_items_first + index
    if position < 0 {
        return 0 - 1
    }
    if position >= pool.len() {
        return 0 - 1
    }
    let slot: *mut Int = pool.get(position)
    let no_slot: *mut Int = none
    if slot == no_slot {
        return 0 - 1
    }
    return unsafe {
        *slot
    }
}

/// Appends one item id to the item run and returns its pool index.
pub fn hir_module_add_item(handle: *mut U8, item: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    var root: HirModule = module_read(handle)
    var pool: Vec[Int] = root.pool_lists
    let index: Int = pool.len()
    pool.push(item)
    root.pool_lists = pool
    if root.module_items_count == 0 {
        root.module_items_first = index
    }
    root.module_items_count = root.module_items_count + 1
    let written: Int = module_write(handle, root)
    return index
}

/// First pool index of the pattern-diagnostics run (records of width 3).
pub fn hir_module_diag_first(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let root: HirModule = module_read(handle)
    return root.module_diag_first
}

/// Number of recorded pattern-lowering diagnostics.
pub fn hir_module_diag_count(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let root: HirModule = module_read(handle)
    return root.module_diag_count
}

/// Replaces the diagnostics run with `count` records starting at `first`.
pub fn hir_module_set_diags(handle: *mut U8, first: Int, count: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    let width: Int = count * hir_diag_width()
    if !range_ok(handle, first, width) {
        return false
    }
    var root: HirModule = module_read(handle)
    root.module_diag_first = first
    root.module_diag_count = count
    let written: Int = module_write(handle, root)
    return true
}

/// Appends one diagnostic `[kind, start, end]` record and returns its index.
pub fn hir_module_add_diag(handle: *mut U8, kind: Int, start: Int, end: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    var root: HirModule = module_read(handle)
    var pool: Vec[Int] = root.pool_lists
    let first: Int = pool.len()
    pool.push(kind)
    pool.push(start)
    pool.push(end)
    root.pool_lists = pool
    if root.module_diag_count == 0 {
        root.module_diag_first = first
    }
    root.module_diag_count = root.module_diag_count + 1
    let written: Int = module_write(handle, root)
    return root.module_diag_count - 1
}

fn diag_position(handle: *mut U8, index: Int) -> Int {
    if index < 0 {
        return 0 - 1
    }
    let root: HirModule = module_read(handle)
    if index >= root.module_diag_count {
        return 0 - 1
    }
    let position: Int = root.module_diag_first + index * hir_diag_width()
    let pool: Vec[Int] = root.pool_lists
    if position < 0 {
        return 0 - 1
    }
    if position >= pool.len() {
        return 0 - 1
    }
    return position
}

fn diag_field(handle: *mut U8, index: Int, slot: Int) -> Int {
    let position: Int = diag_position(handle, index)
    if position < 0 {
        return 0
    }
    let pool: Vec[Int] = pool_load(handle)
    let target: Int = position + slot
    if target < 0 {
        return 0
    }
    if target >= pool.len() {
        return 0
    }
    let slot_ptr: *mut Int = pool.get(target)
    let no_slot: *mut Int = none
    if slot_ptr == no_slot {
        return 0
    }
    return unsafe {
        *slot_ptr
    }
}

/// Diagnostic kind code at `index` (`0` when out of range).
pub fn hir_module_diag_kind(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    return diag_field(handle, index, hir_diag_slot_kind())
}

/// Diagnostic span start at `index` (`0` when out of range).
pub fn hir_module_diag_start(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    return diag_field(handle, index, hir_diag_slot_start())
}

/// Diagnostic span end at `index` (`0` when out of range).
pub fn hir_module_diag_end(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    return diag_field(handle, index, hir_diag_slot_end())
}

// ---- generic arena API ----------------------------------------------------

/// Entry width of `arena` in scalar slots (`0 - 1` for an unknown arena).
pub fn hir_arena_width(arena: Int) -> Int {
    if arena == 0 {
        return 23
    }
    if arena == 1 {
        return 10
    }
    if arena == 2 {
        return 3
    }
    if arena == 3 {
        return 9
    }
    if arena == 4 {
        return 9
    }
    if arena == 5 {
        return 23
    }
    if arena == 6 {
        return 4
    }
    return 0 - 1
}

/// Stable name of `arena` (`""` for an unknown arena).
pub fn hir_arena_name(arena: Int) -> String {
    if arena == 0 {
        return "item"
    }
    if arena == 1 {
        return "type"
    }
    if arena == 2 {
        return "block"
    }
    if arena == 3 {
        return "stmt"
    }
    if arena == 4 {
        return "pattern"
    }
    if arena == 5 {
        return "expr"
    }
    if arena == 6 {
        return "local"
    }
    return ""
}

fn entry_at(handle: *mut U8, arena: Int, id: Int) -> *mut HirEntry {
    let no_slot: *mut HirEntry = none
    if id < 0 {
        return no_slot
    }
    let entries: Vec[HirEntry] = arena_load(handle, arena)
    if id >= entries.len() {
        return no_slot
    }
    return entries.get(id)
}

/// Appends an entry to `arena` and returns its id, or `0 - 1` when the handle
/// is `none` or `arena` is unknown. `e_payload` is the first slot of a fresh
/// all-zero run of `hir_arena_width(arena)` scalars in the shared pool.
pub fn hir_entry_new(handle: *mut U8, arena: Int, kind: Int, start: Int, end: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let width: Int = hir_arena_width(arena)
    if width < 0 {
        return 0 - 1
    }
    var root: HirModule = module_read(handle)
    var pool: Vec[Int] = root.pool_lists
    let payload: Int = pool.len()
    var index: Int = 0
    while index < width {
        pool.push(0)
        index = index + 1
    }
    root.pool_lists = pool
    if arena == 0 {
        var entries: Vec[HirEntry] = root.arena_items
        let id: Int = entries.len()
        entries.push(HirEntry { e_kind: kind, e_start: start, e_end: end, e_flags: 0, e_payload: payload })
        root.arena_items = entries
        let written: Int = module_write(handle, root)
        return id
    }
    if arena == 1 {
        var entries: Vec[HirEntry] = root.arena_types
        let id: Int = entries.len()
        entries.push(HirEntry { e_kind: kind, e_start: start, e_end: end, e_flags: 0, e_payload: payload })
        root.arena_types = entries
        let written: Int = module_write(handle, root)
        return id
    }
    if arena == 2 {
        var entries: Vec[HirEntry] = root.arena_blocks
        let id: Int = entries.len()
        entries.push(HirEntry { e_kind: kind, e_start: start, e_end: end, e_flags: 0, e_payload: payload })
        root.arena_blocks = entries
        let written: Int = module_write(handle, root)
        return id
    }
    if arena == 3 {
        var entries: Vec[HirEntry] = root.arena_stmts
        let id: Int = entries.len()
        entries.push(HirEntry { e_kind: kind, e_start: start, e_end: end, e_flags: 0, e_payload: payload })
        root.arena_stmts = entries
        let written: Int = module_write(handle, root)
        return id
    }
    if arena == 4 {
        var entries: Vec[HirEntry] = root.arena_patterns
        let id: Int = entries.len()
        entries.push(HirEntry { e_kind: kind, e_start: start, e_end: end, e_flags: 0, e_payload: payload })
        root.arena_patterns = entries
        let written: Int = module_write(handle, root)
        return id
    }
    if arena == 5 {
        var entries: Vec[HirEntry] = root.arena_exprs
        let id: Int = entries.len()
        entries.push(HirEntry { e_kind: kind, e_start: start, e_end: end, e_flags: 0, e_payload: payload })
        root.arena_exprs = entries
        let written: Int = module_write(handle, root)
        return id
    }
    var entries: Vec[HirEntry] = root.arena_locals
    let id: Int = entries.len()
    entries.push(HirEntry { e_kind: kind, e_start: start, e_end: end, e_flags: 0, e_payload: payload })
    root.arena_locals = entries
    let written: Int = module_write(handle, root)
    return id
}

/// Number of entries in `arena` (`0` for `none` or unknown arena).
pub fn hir_entry_len(handle: *mut U8, arena: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    if hir_arena_width(arena) < 0 {
        return 0
    }
    let entries: Vec[HirEntry] = arena_load(handle, arena)
    return entries.len()
}

/// Whether `id` addresses a live entry of `arena`.
pub fn hir_entry_valid(handle: *mut U8, arena: Int, id: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    if hir_arena_width(arena) < 0 {
        return false
    }
    if id < 0 {
        return false
    }
    let entries: Vec[HirEntry] = arena_load(handle, arena)
    return id < entries.len()
}

/// Kind code of entry `id` (`0` when the entry does not exist).
pub fn hir_entry_kind(handle: *mut U8, arena: Int, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let slot: *mut HirEntry = entry_at(handle, arena, id)
    let no_slot: *mut HirEntry = none
    if slot == no_slot {
        return 0
    }
    return unsafe {
        (*slot).e_kind
    }
}

/// Source span start of entry `id` (`0` when the entry does not exist).
pub fn hir_entry_start(handle: *mut U8, arena: Int, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let slot: *mut HirEntry = entry_at(handle, arena, id)
    let no_slot: *mut HirEntry = none
    if slot == no_slot {
        return 0
    }
    return unsafe {
        (*slot).e_start
    }
}

/// Source span end of entry `id` (`0` when the entry does not exist).
pub fn hir_entry_end(handle: *mut U8, arena: Int, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let slot: *mut HirEntry = entry_at(handle, arena, id)
    let no_slot: *mut HirEntry = none
    if slot == no_slot {
        return 0
    }
    return unsafe {
        (*slot).e_end
    }
}

/// Flag word of entry `id` (`0` when the entry does not exist).
pub fn hir_entry_flags(handle: *mut U8, arena: Int, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let slot: *mut HirEntry = entry_at(handle, arena, id)
    let no_slot: *mut HirEntry = none
    if slot == no_slot {
        return 0
    }
    return unsafe {
        (*slot).e_flags
    }
}

/// Whether every bit of `flag` is set on entry `id`.
pub fn hir_entry_has_flag(handle: *mut U8, arena: Int, id: Int, flag: Int) -> Bool {
    let flags: Int = hir_entry_flags(handle, arena, id)
    let masked: Int = flags & flag
    return masked == flag
}

/// Rewrites the source span of entry `id`. `false` when the entry does not
/// exist or the span is negative or reversed.
pub fn hir_entry_set_span(handle: *mut U8, arena: Int, id: Int, start: Int, end: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    if start < 0 {
        return false
    }
    if end < start {
        return false
    }
    let slot: *mut HirEntry = entry_at(handle, arena, id)
    let no_slot: *mut HirEntry = none
    if slot == no_slot {
        return false
    }
    unsafe {
        (*slot).e_start = start;
        (*slot).e_end = end;
    }
    return true
}

/// Replaces the flag word of entry `id` (`false` when the entry does not
/// exist).
pub fn hir_entry_set_flags(handle: *mut U8, arena: Int, id: Int, flags: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    let slot: *mut HirEntry = entry_at(handle, arena, id)
    let no_slot: *mut HirEntry = none
    if slot == no_slot {
        return false
    }
    unsafe {
        (*slot).e_flags = flags;
    }
    return true
}

/// ORs `flag` into the flag word of entry `id` (`false` when the entry does
/// not exist).
pub fn hir_entry_add_flag(handle: *mut U8, arena: Int, id: Int, flag: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    let slot: *mut HirEntry = entry_at(handle, arena, id)
    let no_slot: *mut HirEntry = none
    if slot == no_slot {
        return false
    }
    let current: Int = unsafe {
        (*slot).e_flags
    }
    unsafe {
        (*slot).e_flags = current | flag;
    }
    return true
}

fn payload_position(handle: *mut U8, arena: Int, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let slot: *mut HirEntry = entry_at(handle, arena, id)
    let no_slot: *mut HirEntry = none
    if slot == no_slot {
        return 0 - 1
    }
    let payload: Int = unsafe {
        (*slot).e_payload
    }
    let pool: Vec[Int] = pool_load(handle)
    if payload < 0 {
        return 0 - 1
    }
    if payload >= pool.len() {
        return 0 - 1
    }
    return payload
}

/// Absolute pool index of payload slot `slot` of entry `id` (`0 - 1` when the
/// entry or the slot does not exist). Use it when an AST id has to be stored
/// in a payload slot before the rest of the run is filled in.
pub fn hir_entry_get(handle: *mut U8, arena: Int, id: Int, slot: Int) -> Int {
    let payload: Int = payload_position(handle, arena, id)
    if payload < 0 {
        return 0 - 1
    }
    let width: Int = hir_arena_width(arena)
    if slot < 0 {
        return 0 - 1
    }
    if slot >= width {
        return 0 - 1
    }
    return payload + slot
}

/// Scalar payload value of slot `slot` of entry `id` (`0` when the entry or
/// the slot does not exist). Every AST id defaults to the `0 - 1` sentinel.
pub fn hir_entry_payload(handle: *mut U8, arena: Int, id: Int, slot: Int) -> Int {
    let position: Int = hir_entry_get(handle, arena, id, slot)
    if position < 0 {
        return 0
    }
    let pool: Vec[Int] = pool_load(handle)
    let slot_ptr: *mut Int = pool.get(position)
    let no_slot: *mut Int = none
    if slot_ptr == no_slot {
        return 0
    }
    return unsafe {
        *slot_ptr
    }
}

/// Writes `value` into payload slot `slot` of entry `id` (`false` when the
/// entry or the slot does not exist).
pub fn hir_entry_set(handle: *mut U8, arena: Int, id: Int, slot: Int, value: Int) -> Bool {
    let position: Int = hir_entry_get(handle, arena, id, slot)
    if position < 0 {
        return false
    }
    var pool: Vec[Int] = pool_load(handle)
    let ok: Bool = pool.set(position, value)
    return ok
}

/// Adds `delta` to payload slot `slot` of entry `id` (`false` when the entry
/// or the slot does not exist). Handy for the `111` collected counters.
pub fn hir_entry_add(handle: *mut U8, arena: Int, id: Int, slot: Int, delta: Int) -> Bool {
    let current: Int = hir_entry_payload(handle, arena, id, slot)
    return hir_entry_set(handle, arena, id, slot, current + delta)
}

// ---- shared pool ----------------------------------------------------------

/// Number of scalars in the shared pool.
pub fn hir_pool_len(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let pool: Vec[Int] = pool_load(handle)
    return pool.len()
}

/// Scalar at `index` of the shared pool (`0` when out of range).
pub fn hir_pool_get(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    if index < 0 {
        return 0
    }
    let pool: Vec[Int] = pool_load(handle)
    if index >= pool.len() {
        return 0
    }
    let slot: *mut Int = pool.get(index)
    let no_slot: *mut Int = none
    if slot == no_slot {
        return 0
    }
    return unsafe {
        *slot
    }
}

/// Writes `value` at `index` of the shared pool (`false` when out of range).
pub fn hir_pool_set(handle: *mut U8, index: Int, value: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    if index < 0 {
        return false
    }
    var pool: Vec[Int] = pool_load(handle)
    if index >= pool.len() {
        return false
    }
    let ok: Bool = pool.set(index, value)
    return ok
}

/// Appends one scalar to the shared pool and returns its index (`0 - 1` for a
/// `none` handle).
pub fn hir_pool_append(handle: *mut U8, value: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    var root: HirModule = module_read(handle)
    var pool: Vec[Int] = root.pool_lists
    let index: Int = pool.len()
    pool.push(value)
    root.pool_lists = pool
    let written: Int = module_write(handle, root)
    return index
}

// ---- strings --------------------------------------------------------------

/// Byte length of interned string `id` (`0` when it does not exist).
pub fn hir_string_len(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let strings: Vec[String] = strings_load(handle)
    if id < 0 {
        return 0
    }
    if id >= strings.len() {
        return 0
    }
    let slot: *mut String = strings.get(id)
    let no_slot: *mut String = none
    if slot == no_slot {
        return 0
    }
    let owned: String = unsafe {
        *slot
    }
    return owned.len()
}

/// Borrowed view of interned string `id`. Id `0` is always the empty string;
/// an out-of-range id also borrows the empty string, never a dangling slot.
pub fn hir_string_view(handle: *mut U8, id: Int) -> StringView {
    let empty_text: String = ""
    let empty_view: StringView = empty_text.view()
    let empty: *mut U8 = none
    if handle == empty {
        return empty_view
    }
    let strings: Vec[String] = strings_load(handle)
    if id < 0 {
        return empty_view
    }
    if id >= strings.len() {
        return empty_view
    }
    let slot: *mut String = strings.get(id)
    let no_slot: *mut String = none
    if slot == no_slot {
        return empty_view
    }
    let owned: String = unsafe {
        *slot
    }
    return owned.view()
}

/// Owned empty string. A string literal is not freeable, so callers that hand
/// their result to `free_string` must get a heap copy instead.
fn empty_owned() -> String {
    let literal: String = ""
    let viewed: StringView = literal.view()
    return viewed.copy()
}

/// Owned copy of interned string `id` (`""` when it does not exist).
pub fn hir_string_copy(handle: *mut U8, id: Int) -> String {
    let empty: *mut U8 = none
    if handle == empty {
        return empty_owned()
    }
    let strings: Vec[String] = strings_load(handle)
    if id < 0 {
        return empty_owned()
    }
    if id >= strings.len() {
        return empty_owned()
    }
    let slot: *mut String = strings.get(id)
    let no_slot: *mut String = none
    if slot == no_slot {
        return empty_owned()
    }
    let owned: String = unsafe {
        *slot
    }
    let viewed: StringView = owned.view()
    return viewed.copy()
}

/// Interns `text` and returns its id (`0 - 1` for a `none` handle). Id `0` is
/// reserved for the empty string, so a non-empty text never gets `0`.
pub fn hir_intern(handle: *mut U8, text: StringView) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let owned_text: String = text.copy()
    let owned_view: StringView = owned_text.view()
    let strings: Vec[String] = strings_load(handle)
    var index: Int = 0
    while index < strings.len() {
        let slot: *mut String = strings.get(index)
        let no_slot: *mut String = none
        if slot != no_slot {
            let existing: String = unsafe {
                *slot
            }
            let existing_view: StringView = existing.view()
            if existing_view.order(owned_view) == 0 {
                let freed: Int = free_string(owned_text)
                return index
            }
        }
        index = index + 1
    }
    var root: HirModule = module_read(handle)
    var pool_strings: Vec[String] = root.pool_strings
    let id: Int = pool_strings.len()
    pool_strings.push(owned_text)
    root.pool_strings = pool_strings
    let written: Int = module_write(handle, root)
    return id
}

// ---- inline records -------------------------------------------------------

/// Allocates a zeroed inline record of `width` scalar slots and returns its
/// base pool index (`0 - 1` for a `none` handle). Callers pass the record
/// width (`hir_param_width()`, `hir_arm_width()`, ...) and fill the record
/// with `hir_inline_set`, or use the typed `hir_*_new` constructors below.
pub fn hir_inline_new(handle: *mut U8, width: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    var root: HirModule = module_read(handle)
    var pool: Vec[Int] = root.pool_lists
    let base: Int = pool.len()
    var index: Int = 0
    while index < width {
        pool.push(0)
        index = index + 1
    }
    root.pool_lists = pool
    let written: Int = module_write(handle, root)
    return base
}

/// Field `index` of inline record `base` (`0 - 1` when missing).
pub fn hir_inline_get(handle: *mut U8, base: Int, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    if index < 0 {
        return 0 - 1
    }
    let pool: Vec[Int] = pool_load(handle)
    let position: Int = base + index
    if base < 0 {
        return 0 - 1
    }
    if position < 0 {
        return 0 - 1
    }
    if position >= pool.len() {
        return 0 - 1
    }
    let slot: *mut Int = pool.get(position)
    let no_slot: *mut Int = none
    if slot == no_slot {
        return 0 - 1
    }
    return unsafe {
        *slot
    }
}

/// Writes `value` into field `index` of inline record `base`.
pub fn hir_inline_set(handle: *mut U8, base: Int, index: Int, value: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    if index < 0 {
        return false
    }
    var pool: Vec[Int] = pool_load(handle)
    let position: Int = base + index
    if base < 0 {
        return false
    }
    if position < 0 {
        return false
    }
    if position >= pool.len() {
        return false
    }
    let ok: Bool = pool.set(position, value)
    return ok
}

// ---- typed inline-record constructors -------------------------------------
//
// Each constructor reserves the record with its documented width, fills the
// known slots and leaves the `-1` sentinels explicit (`0 - 1`) so a reader can
// tell "absent" from "id 0". They return the record's base pool index, or
// `0 - 1` for a `none` handle.

/// Builds one `GenericParam` record: name plus name span.
pub fn hir_generic_new(handle: *mut U8, name: Int, name_start: Int, name_end: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_generic_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_generic_slot_name(), name)
    hir_inline_set(handle, base, hir_generic_slot_name_start(), name_start)
    hir_inline_set(handle, base, hir_generic_slot_name_end(), name_end)
    return base
}

/// Builds one `WherePredicate` record from `(target, bounds run)`.
pub fn hir_where_new(handle: *mut U8, target: Int, bound_first: Int, bound_count: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_where_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_where_slot_target(), target)
    hir_inline_set(handle, base, hir_where_slot_bound_first(), bound_first)
    hir_inline_set(handle, base, hir_where_slot_bound_count(), bound_count)
    return base
}

/// Builds one `Param` record; `default` starts absent (`0 - 1`).
pub fn hir_param_new(handle: *mut U8, kind: Int, start: Int, end: Int, name: Int, ty: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_param_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_param_slot_kind(), kind)
    hir_inline_set(handle, base, hir_param_slot_start(), start)
    hir_inline_set(handle, base, hir_param_slot_end(), end)
    hir_inline_set(handle, base, hir_param_slot_name(), name)
    hir_inline_set(handle, base, hir_param_slot_ty(), ty)
    hir_inline_set(handle, base, hir_param_slot_default(), 0 - 1)
    return base
}

/// Builds one `Field` record; `default` starts absent (`0 - 1`).
pub fn hir_field_new(handle: *mut U8, flags: Int, name: Int, name_start: Int, name_end: Int, ty: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_field_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_field_slot_flags(), flags)
    hir_inline_set(handle, base, hir_field_slot_name(), name)
    hir_inline_set(handle, base, hir_field_slot_name_start(), name_start)
    hir_inline_set(handle, base, hir_field_slot_name_end(), name_end)
    hir_inline_set(handle, base, hir_field_slot_ty(), ty)
    hir_inline_set(handle, base, hir_field_slot_default(), 0 - 1)
    return base
}

/// Builds one `EnumVariant` record; tuple/struct runs start empty.
pub fn hir_variant_new(handle: *mut U8, name: Int, name_start: Int, name_end: Int, shape: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_variant_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_variant_slot_name(), name)
    hir_inline_set(handle, base, hir_variant_slot_name_start(), name_start)
    hir_inline_set(handle, base, hir_variant_slot_name_end(), name_end)
    hir_inline_set(handle, base, hir_variant_slot_shape(), shape)
    return base
}

/// Builds one `MatchArm` record; `guard` starts absent (`0 - 1`).
pub fn hir_arm_new(handle: *mut U8, pattern: Int, body: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_arm_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_arm_slot_pattern(), pattern)
    hir_inline_set(handle, base, hir_arm_slot_guard(), 0 - 1)
    hir_inline_set(handle, base, hir_arm_slot_body(), body)
    return base
}

/// Builds one `CallArg` record (`kind` 1 positional / 2 named).
pub fn hir_call_arg_new(handle: *mut U8, kind: Int, name: Int, name_start: Int, name_end: Int, value: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_call_arg_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_call_arg_slot_kind(), kind)
    hir_inline_set(handle, base, hir_call_arg_slot_name(), name)
    hir_inline_set(handle, base, hir_call_arg_slot_name_start(), name_start)
    hir_inline_set(handle, base, hir_call_arg_slot_name_end(), name_end)
    hir_inline_set(handle, base, hir_call_arg_slot_value(), value)
    return base
}

/// Builds one `StructLiteralField` record; `flags` carries the shorthand bit.
pub fn hir_litfield_new(handle: *mut U8, name: Int, name_start: Int, name_end: Int, value: Int, flags: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_litfield_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_litfield_slot_name(), name)
    hir_inline_set(handle, base, hir_litfield_slot_name_start(), name_start)
    hir_inline_set(handle, base, hir_litfield_slot_name_end(), name_end)
    hir_inline_set(handle, base, hir_litfield_slot_value(), value)
    hir_inline_set(handle, base, hir_litfield_slot_flags(), flags)
    return base
}

/// Builds one `PatternField` record; `flags` carries the shorthand bit.
pub fn hir_patfield_new(handle: *mut U8, name: Int, name_start: Int, name_end: Int, pattern: Int, flags: Int) -> Int {
    let base: Int = hir_inline_new(handle, hir_patfield_width())
    if base < 0 {
        return base
    }
    hir_inline_set(handle, base, hir_patfield_slot_name(), name)
    hir_inline_set(handle, base, hir_patfield_slot_name_start(), name_start)
    hir_inline_set(handle, base, hir_patfield_slot_name_end(), name_end)
    hir_inline_set(handle, base, hir_patfield_slot_pattern(), pattern)
    hir_inline_set(handle, base, hir_patfield_slot_flags(), flags)
    return base
}

