package selfhost.frontend.lower

// H1b: AST arena -> HIR arena lowering.
//
// The lowerer is a post-order traversal: every child is lowered before its
// parent, so HIR entry ids grow monotonically with creation order and a parent
// always refers to smaller ids. Spans are copied from the AST verbatim (the
// arena span, and the aux span where a name has one); nothing is recomputed
// from the token stream.
//
// Coverage on the current parser slice: module package/uses, all ten item kinds
// (`function`, `const`, `static`, `struct`, `enum`, `trait`, `impl`, `extend`,
// `type_alias`, `extern_block`), the full statement/expression/pattern/type
// vocabularies of the frozen AST table (later parser slices may not populate
// every node yet, the lowerer handles them as soon as they appear), plus
// local/type payload arenas.
//
// Conventions this module owns (H1a left them to the lowering slice; `hir_dump`
// renders them back and this comment is the contract for both):
//
//   * absent child / absent name / unused slot = `-1`; unused count = `0`.
//   * `*_first` is a pool index and `*_count` an element count. Record runs
//     (generics/params/wheres/fields/variants/arms/call args/literal fields/
//     pattern fields) are allocated in one contiguous pass *after* their
//     payload children; plain id runs (exprs/types/stmt ids/item ids/local ids/
//     Path ids) append one int per element in source order.
//   * `ExprIf` else branch: `list_first`/`list_count` hold a one-element run
//     (`count == 0` when there is no else); `condition` = `left`, `then` =
//     `block`.
//   * `ExprBinary` right operand: `list_first`/`list_count` one-element run;
//     `left` = left operand; `op` = the frozen AST operator code (node detail).
//     `ExprUnary` operand = `left`, `op` = AST operator code.
//   * `ExprQuestion` operand = `left`.
//   * `ExprClosure` body = `left`; params = `list_first`/`list_count` run of
//     `Local` ids; `move` payload = `hir_flag_move_closure`.
//   * `ExprMatch` value = `left`; arms = `arm_first`/`arm_count`.
//   * `ExprBracket` target = `left`; items = `list_first`/`list_count`.
//   * literal / member names: interned string id + `*_start`/`*_end`.
//   * bool payloads (expr/pattern bool) are the `hir_flag_bool_value` entry
//     flag, not a slot.
//   * array/repeat lengths: `len_kind` (`none`/`known`/`generic`), `len_value`
//     (integer value or interned name), `len_start`/`len_end` from the AST text
//     span; the const table collected in the first pass turns `const` names
//     into `known`.
//   * local entries use kind `0` (H1a has no local kind table); `decl_offset`
//     starts at `-1`.
//   * diagnostics: top-level or-patterns, range patterns outside match arms and
//     or-pattern binding-name mismatches are recorded through
//     `hir_module_add_diag` (kinds `hir_diag_or_pattern_top_level` /
//     `hir_diag_range_pattern_top_level` /
//     `hir_diag_or_pattern_binding_mismatch`); lowering continues, the pattern
//     degrades to its usable part.
//   * a top-level or-pattern expands to one HIR arm per alternative; each
//     alternative gets its own guard/body lowering (own expr ids), matching the
//     reference `flat_map(lower_single_match_arm)`.
//   * range-pattern guard synthesis: a range arm (`0..10 =>`, `10.. =>`,
//     `..10 =>`) is rewritten into a binding arm plus a synthesized comparison
//     guard, exactly like the reference lowerer: the binding is
//     `__range_<span.start>`, the guard is `name >= lo && name < hi` (half-open;
//     each side present only when the AST recorded that bound), the synthesized
//     `Name`/`Integer`/`Binary` nodes all take the range pattern's span, and the
//     arm's own guard, when it has one, becomes the right operand of the final
//     `&&`.

use selfhost.frontend.ast.arena_node_aux_span_end as arena_node_aux_span_end
use selfhost.frontend.ast.arena_node_aux_span_start as arena_node_aux_span_start
use selfhost.frontend.ast.arena_node_child_at as arena_node_child_at
use selfhost.frontend.ast.arena_node_child_count as arena_node_child_count
use selfhost.frontend.ast.arena_node_detail as arena_node_detail
use selfhost.frontend.ast.arena_node_has_flag as arena_node_has_flag
use selfhost.frontend.ast.arena_node_kind_index as arena_node_kind_index
use selfhost.frontend.ast.arena_node_name as arena_node_name
use selfhost.frontend.ast.arena_node_span_end as arena_node_span_end
use selfhost.frontend.ast.arena_node_span_start as arena_node_span_start
use selfhost.frontend.ast.arena_node_text as arena_node_text
use std.option.Option as Option
use selfhost.frontend.ast.flag_async as ast_flag_async
use selfhost.frontend.ast.flag_bool_value as ast_flag_bool_value
use selfhost.frontend.ast.flag_borrow as ast_flag_borrow
use selfhost.frontend.ast.flag_data as ast_flag_data
use selfhost.frontend.ast.flag_extern as ast_flag_extern
use selfhost.frontend.ast.flag_format_string as ast_flag_format_string
use selfhost.frontend.ast.flag_for_await as ast_flag_for_await
use selfhost.frontend.ast.flag_is_align as ast_flag_is_align
use selfhost.frontend.ast.flag_move_closure as ast_flag_move_closure
use selfhost.frontend.ast.flag_mutable as ast_flag_mutable
use selfhost.frontend.ast.flag_opaque as ast_flag_opaque
use selfhost.frontend.ast.flag_pointer_const as ast_flag_pointer_const
use selfhost.frontend.ast.flag_public as ast_flag_public
use selfhost.frontend.ast.flag_rest as ast_flag_rest
use selfhost.frontend.ast.flag_terminated as ast_flag_terminated
use selfhost.frontend.ast.flag_unsafe as ast_flag_unsafe
use selfhost.frontend.hir.hir_entry_add_flag as hir_entry_add_flag
use selfhost.frontend.hir.hir_entry_new as hir_entry_new
use selfhost.frontend.hir.hir_entry_payload as hir_entry_payload
use selfhost.frontend.hir.hir_entry_set as hir_entry_set
use selfhost.frontend.hir.hir_flag_async as hir_flag_async
use selfhost.frontend.hir.hir_flag_bool_value as hir_flag_bool_value
use selfhost.frontend.hir.hir_flag_data as hir_flag_data
use selfhost.frontend.hir.hir_flag_extern as hir_flag_extern
use selfhost.frontend.hir.hir_flag_format_string as hir_flag_format_string
use selfhost.frontend.hir.hir_flag_for_await as hir_flag_for_await
use selfhost.frontend.hir.hir_flag_is_align as hir_flag_is_align
use selfhost.frontend.hir.hir_flag_move_closure as hir_flag_move_closure
use selfhost.frontend.hir.hir_flag_mutable as hir_flag_mutable
use selfhost.frontend.hir.hir_flag_opaque as hir_flag_opaque
use selfhost.frontend.hir.hir_flag_pointer_const as hir_flag_pointer_const
use selfhost.frontend.hir.hir_flag_public as hir_flag_public
use selfhost.frontend.hir.hir_flag_has_rest as hir_flag_has_rest
use selfhost.frontend.hir.hir_flag_shorthand as hir_flag_shorthand
use selfhost.frontend.hir.hir_flag_terminated as hir_flag_terminated
use selfhost.frontend.hir.hir_flag_unsafe as hir_flag_unsafe
use selfhost.frontend.hir.hir_inline_new as hir_inline_new
use selfhost.frontend.hir.hir_inline_set as hir_inline_set
use selfhost.frontend.hir.hir_module_add_diag as hir_module_add_diag
use selfhost.frontend.hir.hir_module_add_item as hir_module_add_item
use selfhost.frontend.hir.hir_module_add_use as hir_module_add_use
use selfhost.frontend.hir.hir_module_free as hir_module_free
use selfhost.frontend.hir.hir_module_new as hir_module_new
use selfhost.frontend.hir.hir_module_set_package as hir_module_set_package
use selfhost.frontend.hir.hir_pool_append as hir_pool_append
use selfhost.frontend.hir.hir_pool_get as hir_pool_get
use selfhost.frontend.hir.hir_intern as hir_intern
use selfhost.frontend.parser.parser_arena as parser_arena
use selfhost.frontend.parser.parser_item_at as parser_item_at
use selfhost.frontend.parser.parser_item_count as parser_item_count
use selfhost.frontend.parser.parser_ok as parser_ok
use selfhost.frontend.parser.parser_package as parser_package
use selfhost.frontend.parser.parser_use_at as parser_use_at
use selfhost.frontend.parser.parser_use_count as parser_use_count
use std.array.Vec as Vec
use std.io.free_string as free_string
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{byte_at, len, view}
use std.string.StringView as StringView

const NONE: Int = 0 - 1

// HIR arena tags (mirror `hir.ql`).
const ARENA_ITEM: Int = 0
const ARENA_TYPE: Int = 1
const ARENA_BLOCK: Int = 2
const ARENA_STMT: Int = 3
const ARENA_PATTERN: Int = 4
const ARENA_EXPR: Int = 5
const ARENA_LOCAL: Int = 6

// HIR item kinds.
const ITEM_FUNCTION: Int = 1
const ITEM_CONST: Int = 2
const ITEM_STATIC: Int = 3
const ITEM_STRUCT: Int = 4
const ITEM_ENUM: Int = 5
const ITEM_TRAIT: Int = 6
const ITEM_IMPL: Int = 7
const ITEM_EXTEND: Int = 8
const ITEM_TYPE_ALIAS: Int = 9
const ITEM_EXTERN_BLOCK: Int = 10

// HIR type kinds.
const TYPE_POINTER: Int = 1
const TYPE_ARRAY: Int = 2
const TYPE_NAMED: Int = 3
const TYPE_TUPLE: Int = 4
const TYPE_CALLABLE: Int = 5

// HIR statement kinds.
const STMT_LET: Int = 1
const STMT_RETURN: Int = 2
const STMT_DEFER: Int = 3
const STMT_BREAK: Int = 4
const STMT_CONTINUE: Int = 5
const STMT_WHILE: Int = 6
const STMT_LOOP: Int = 7
const STMT_FOR: Int = 8
const STMT_KIND_EXPR: Int = 9

// HIR pattern kinds.
const PAT_BINDING: Int = 1
const PAT_TUPLE: Int = 2
const PAT_ARRAY: Int = 3
const PAT_PATH: Int = 4
const PAT_TUPLE_STRUCT: Int = 5
const PAT_STRUCT: Int = 6
const PAT_INTEGER: Int = 7
const PAT_STRING: Int = 8
const PAT_BOOL: Int = 9
const PAT_NONE: Int = 10
const PAT_WILDCARD: Int = 11

// HIR expression kinds.
const EXPR_NAME: Int = 1
const EXPR_INTEGER: Int = 2
const EXPR_STRING: Int = 3
const EXPR_BOOL: Int = 4
const EXPR_NONE: Int = 5
const EXPR_TUPLE: Int = 6
const EXPR_ARRAY: Int = 7
const EXPR_REPEAT_ARRAY: Int = 8
const EXPR_BLOCK: Int = 9
const EXPR_UNSAFE: Int = 10
const EXPR_GO: Int = 11
const EXPR_SCOPE: Int = 12
const EXPR_IF: Int = 13
const EXPR_MATCH: Int = 14
const EXPR_CLOSURE: Int = 15
const EXPR_CALL: Int = 16
const EXPR_MEMBER: Int = 17
const EXPR_BRACKET: Int = 18
const EXPR_STRUCT_LITERAL: Int = 19
const EXPR_BINARY: Int = 20
const EXPR_UNARY: Int = 21
const EXPR_QUESTION: Int = 22
const EXPR_CAST: Int = 23
const EXPR_SIZE_OF: Int = 24

// HIR param / receiver / variant / call-arg / array-length kinds.
const PARAM_REGULAR: Int = 1
const PARAM_RECEIVER: Int = 2
const RECEIVER_READONLY: Int = 1
const RECEIVER_MUTABLE: Int = 2
const RECEIVER_MOVE: Int = 3
const RECEIVER_VALUE: Int = 4
const RECEIVER_SHARED: Int = 5
const VARIANT_UNIT: Int = 1
const VARIANT_TUPLE: Int = 2
const VARIANT_STRUCT: Int = 3
const CALL_ARG_POSITIONAL: Int = 1
const CALL_ARG_NAMED: Int = 2
const LEN_NONE: Int = 0
const LEN_KNOWN: Int = 1
const LEN_GENERIC: Int = 2

// HIR diagnostic kinds.
const DIAG_OR_TOP_LEVEL: Int = 1
const DIAG_RANGE_TOP_LEVEL: Int = 2
const DIAG_OR_BINDING_MISMATCH: Int = 3

// Inline record widths and slots (mirror the frozen `hir.ql` tables).
const W_GENERIC: Int = 5
const W_WHERE: Int = 3
const W_PARAM: Int = 8
const W_FIELD: Int = 6
const W_VARIANT: Int = 8
const W_ARM: Int = 3
const W_CALL_ARG: Int = 5
const W_LITFIELD: Int = 5
const W_PATFIELD: Int = 5

const GENERIC_NAME: Int = 0
const GENERIC_NAME_START: Int = 1
const GENERIC_NAME_END: Int = 2
const GENERIC_BOUND_FIRST: Int = 3
const GENERIC_BOUND_COUNT: Int = 4

const WHERE_TARGET: Int = 0
const WHERE_BOUND_FIRST: Int = 1
const WHERE_BOUND_COUNT: Int = 2

const PARAM_KIND: Int = 0
const PARAM_START: Int = 1
const PARAM_END: Int = 2
const PARAM_NAME: Int = 3
const PARAM_TY: Int = 4
const PARAM_DEFAULT: Int = 5
const PARAM_RECEIVER_KIND: Int = 6
const PARAM_AUX0: Int = 7

const FIELD_FLAGS: Int = 0
const FIELD_NAME: Int = 1
const FIELD_NAME_START: Int = 2
const FIELD_NAME_END: Int = 3
const FIELD_TY: Int = 4
const FIELD_DEFAULT: Int = 5

const VARIANT_NAME: Int = 0
const VARIANT_NAME_START: Int = 1
const VARIANT_NAME_END: Int = 2
const VARIANT_SHAPE: Int = 3
const VARIANT_TUPLE_FIRST: Int = 4
const VARIANT_TUPLE_COUNT: Int = 5
const VARIANT_FIELD_FIRST: Int = 6
const VARIANT_FIELD_COUNT: Int = 7

const ARM_PATTERN: Int = 0
const ARM_GUARD: Int = 1
const ARM_BODY: Int = 2

const CALL_ARG_KIND: Int = 0
const CALL_ARG_NAME: Int = 1
const CALL_ARG_NAME_START: Int = 2
const CALL_ARG_NAME_END: Int = 3
const CALL_ARG_VALUE: Int = 4

const LITFIELD_NAME: Int = 0
const LITFIELD_NAME_START: Int = 1
const LITFIELD_NAME_END: Int = 2
const LITFIELD_VALUE: Int = 3
const LITFIELD_FLAGS: Int = 4

const PATFIELD_NAME: Int = 0
const PATFIELD_NAME_START: Int = 1
const PATFIELD_NAME_END: Int = 2
const PATFIELD_PATTERN: Int = 3
const PATFIELD_FLAGS: Int = 4

// HIR item payload slots.
const ITEM_NAME: Int = 0
const ITEM_NAME_START: Int = 1
const ITEM_NAME_END: Int = 2
const ITEM_ABI: Int = 3
const ITEM_GENERIC_FIRST: Int = 4
const ITEM_GENERIC_COUNT: Int = 5
const ITEM_PARAM_FIRST: Int = 6
const ITEM_PARAM_COUNT: Int = 7
const ITEM_RET_TY: Int = 8
const ITEM_WHERE_FIRST: Int = 9
const ITEM_WHERE_COUNT: Int = 10
const ITEM_BODY: Int = 11
const ITEM_VALUE_TY: Int = 12
const ITEM_VALUE_EXPR: Int = 13
const ITEM_FIELD_FIRST: Int = 14
const ITEM_FIELD_COUNT: Int = 15
const ITEM_VARIANT_FIRST: Int = 16
const ITEM_VARIANT_COUNT: Int = 17
const ITEM_METHOD_FIRST: Int = 18
const ITEM_METHOD_COUNT: Int = 19
const ITEM_TRAIT_TY: Int = 20
const ITEM_TARGET_TY: Int = 21
const ITEM_DECL_START: Int = 22

// HIR type payload slots.
const TYPE_INNER: Int = 0
const TYPE_ELEMENT: Int = 1
const TYPE_LEN_KIND: Int = 2
const TYPE_LEN_VALUE: Int = 3
const TYPE_PATH: Int = 4
const TYPE_ARG_FIRST: Int = 5
const TYPE_ARG_COUNT: Int = 6
const TYPE_RET: Int = 7
const TYPE_ITEM_FIRST: Int = 8
const TYPE_ITEM_COUNT: Int = 9

// HIR block payload slots.
const BLOCK_STMT_FIRST: Int = 0
const BLOCK_STMT_COUNT: Int = 1
const BLOCK_TAIL: Int = 2

// HIR statement payload slots.
const STMT_PATTERN: Int = 0
const STMT_TY: Int = 1
const STMT_VALUE: Int = 2
const STMT_CONDITION: Int = 3
const STMT_BODY: Int = 4
const STMT_ITERABLE: Int = 5
const STMT_EXPR: Int = 6
const STMT_AUX0: Int = 7
const STMT_AUX1: Int = 8

// HIR pattern payload slots.
const PATTERN_LOCAL: Int = 0
const PATTERN_PATH: Int = 1
const PATTERN_ITEM_FIRST: Int = 2
const PATTERN_ITEM_COUNT: Int = 3
const PATTERN_TEXT: Int = 4
const PATTERN_FIELD_FIRST: Int = 5
const PATTERN_FIELD_COUNT: Int = 6
const PATTERN_DETAIL: Int = 7
const PATTERN_AUX0: Int = 8

// HIR expression payload slots.
const EXPR_S_NAME: Int = 0
const EXPR_S_TEXT: Int = 1
const EXPR_S_DETAIL: Int = 2
const EXPR_S_OP: Int = 3
const EXPR_S_PATH: Int = 4
const EXPR_S_LIST_FIRST: Int = 5
const EXPR_S_LIST_COUNT: Int = 6
const EXPR_S_BLOCK: Int = 7
const EXPR_S_LEFT: Int = 8
const EXPR_S_TY: Int = 9
const EXPR_S_FIELD: Int = 10
const EXPR_S_FIELD_START: Int = 11
const EXPR_S_FIELD_END: Int = 12
const EXPR_S_LEN_KIND: Int = 13
const EXPR_S_LEN_VALUE: Int = 14
const EXPR_S_LEN_START: Int = 15
const EXPR_S_LEN_END: Int = 16
const EXPR_S_ARG_FIRST: Int = 17
const EXPR_S_ARG_COUNT: Int = 18
const EXPR_S_ARM_FIRST: Int = 19
const EXPR_S_ARM_COUNT: Int = 20
const EXPR_S_FIELD_FIRST: Int = 21
const EXPR_S_FIELD_COUNT: Int = 22

// HIR local payload slots.
const LOCAL_NAME: Int = 0
const LOCAL_TY: Int = 1
const LOCAL_DECL_OFFSET: Int = 2
const LOCAL_AUX0: Int = 3

// Frozen AST kind table (mirror `src/ast.ql`; kind order is frozen).
const K_FUNCTION: Int = 5
const K_PARAM_REGULAR: Int = 6
const K_PARAM_RECEIVER: Int = 7
const K_GENERIC_PARAM: Int = 8
const K_WHERE: Int = 9
const K_CONST: Int = 10
const K_STATIC: Int = 11
const K_STRUCT: Int = 12
const K_FIELD: Int = 13
const K_ENUM: Int = 14
const K_VARIANT: Int = 15
const K_TRAIT: Int = 16
const K_IMPL: Int = 17
const K_EXTEND: Int = 18
const K_TYPE_ALIAS: Int = 19
const K_EXTERN_BLOCK: Int = 20
const K_TYPE_POINTER: Int = 21
const K_TYPE_ARRAY: Int = 22
const K_TYPE_NAMED: Int = 23
const K_TYPE_TUPLE: Int = 24
const K_TYPE_CALLABLE: Int = 25
const K_BLOCK: Int = 26
const K_STMT_LET: Int = 27
const K_STMT_RETURN: Int = 28
const K_STMT_DEFER: Int = 29
const K_STMT_BREAK: Int = 30
const K_STMT_CONTINUE: Int = 31
const K_STMT_WHILE: Int = 32
const K_STMT_LOOP: Int = 33
const K_STMT_FOR: Int = 34
const K_STMT_EXPR: Int = 35
const K_EXPR_NAME: Int = 36
const K_EXPR_INTEGER: Int = 37
const K_EXPR_STRING: Int = 38
const K_EXPR_BOOL: Int = 39
const K_EXPR_NONE: Int = 40
const K_EXPR_TUPLE: Int = 41
const K_EXPR_ARRAY: Int = 42
const K_EXPR_REPEAT_ARRAY: Int = 43
const K_EXPR_BLOCK: Int = 44
const K_EXPR_UNSAFE: Int = 45
const K_EXPR_GO: Int = 46
const K_EXPR_SCOPE: Int = 47
const K_EXPR_IF: Int = 48
const K_EXPR_MATCH: Int = 49
const K_EXPR_CLOSURE: Int = 50
const K_EXPR_CALL: Int = 51
const K_EXPR_MEMBER: Int = 52
const K_EXPR_BRACKET: Int = 53
const K_EXPR_STRUCT_LITERAL: Int = 54
const K_EXPR_BINARY: Int = 55
const K_EXPR_UNARY: Int = 56
const K_EXPR_QUESTION: Int = 57
const K_EXPR_CAST: Int = 58
const K_EXPR_SIZE_OF: Int = 59
const K_MATCH_ARM: Int = 60
const K_CALL_ARG_POSITIONAL: Int = 61
const K_CALL_ARG_NAMED: Int = 62
const K_STRUCT_FIELD: Int = 63
const K_CLOSURE_PARAM: Int = 64
const K_PAT_NAME: Int = 65
const K_PAT_OR: Int = 66
const K_PAT_TUPLE: Int = 67
const K_PAT_ARRAY: Int = 68
const K_PAT_PATH: Int = 69
const K_PAT_TUPLE_STRUCT: Int = 70
const K_PAT_STRUCT: Int = 71
const K_PAT_INTEGER: Int = 72
const K_PAT_RANGE: Int = 73
const K_PAT_STRING: Int = 74
const K_PAT_BOOL: Int = 75
const K_PAT_NONE: Int = 76
const K_PAT_WILDCARD: Int = 77
const K_PAT_FIELD: Int = 78
const K_PATH: Int = 3

// AST child categories (frozen kind ranges).
const CAT_TYPE_FIRST: Int = 21
const CAT_TYPE_LAST: Int = 25
const CAT_STMT_FIRST: Int = 27
const CAT_STMT_LAST: Int = 35
const CAT_EXPR_FIRST: Int = 36
const CAT_EXPR_LAST: Int = 59
const CAT_CALL_ARG_FIRST: Int = 61
const CAT_CALL_ARG_LAST: Int = 62
const CAT_PAT_FIRST: Int = 65
const CAT_PAT_LAST: Int = 78

/// 1-based codes from the frozen AST binary-operator table (`ast.ql`
/// `BINARY_OP_TEXT`, the same numbering `ExprBinary.op` stores): `&&`, `>=` and
/// `<` are entries 3, 17 and 18. Synthesized range guards reuse that table
/// instead of defining a second operator enum.
const BIN_OP_AND_AND: Int = 3
const BIN_OP_GT_EQ: Int = 17
const BIN_OP_LT: Int = 18

/// A slice of the HIR pool: `run_first` is a pool index (`-1` when empty),
/// `run_count` the number of elements.
struct Run {
    run_first: Int,
    run_count: Int,
}

fn empty_run() -> Run {
    return Run { run_first: NONE, run_count: 0 }
}

/// The HIR arm pieces one range-pattern alternative lowers to. The pattern and
/// the guard are synthesized (binding plus comparisons), so they cannot be
/// pushed to the arm metadata straight from the lowering loop.
struct RangeArm {
    range_pattern: Int,
    range_guard: Int,
    range_body: Int,
}

/// Lowering state: the HIR handle, the input AST arena, the top-level const
/// table (for `[T; N]` lengths) and the recorded diagnostic offsets.
struct Lower {
    low_hir: *mut U8,
    low_arena: *mut U8,
    low_const_names: Vec[Int],
    low_const_values: Vec[Int],
    low_diags: Vec[Int],
    low_items: Vec[Int],
}

impl Lower {
    fn make(hir: *mut U8, arena: *mut U8) -> Lower {
        return Lower {
            low_hir: hir,
            low_arena: arena,
            low_const_names: Vec.new(0),
            low_const_values: Vec.new(0),
            low_diags: Vec.new(0),
            low_items: Vec.new(0),
        }
    }

    fn cleanup(&self) -> Int {
        self.low_const_names.free()
        self.low_const_values.free()
        self.low_diags.free()
        self.low_items.free()
        return 0
    }

    // ---- AST arena queries --------------------------------------------

    fn ast_kind(&self, id: Int) -> Int {
        if id < 0 {
            return NONE
        }
        return arena_node_kind_index(self.low_arena, id)
    }

    fn ast_start(&self, id: Int) -> Int {
        if id < 0 {
            return 0
        }
        return arena_node_span_start(self.low_arena, id)
    }

    fn ast_end(&self, id: Int) -> Int {
        if id < 0 {
            return 0
        }
        return arena_node_span_end(self.low_arena, id)
    }

    /// `Function` declaration start (the `fn` keyword); 0 when unset.
    fn ast_decl_start(&self, id: Int) -> Int {
        if id < 0 {
            return 0
        }
        return arena_node_detail(self.low_arena, id)
    }

    fn ast_aux_start(&self, id: Int) -> Int {
        if id < 0 {
            return 0
        }
        return arena_node_aux_span_start(self.low_arena, id)
    }

    fn ast_aux_end(&self, id: Int) -> Int {
        if id < 0 {
            return 0
        }
        return arena_node_aux_span_end(self.low_arena, id)
    }

    /// Whether the arena recorded a name/payload span for this node.
    fn ast_has_aux(&self, id: Int) -> Bool {
        let start: Int = self.ast_aux_start(id)
        let end: Int = self.ast_aux_end(id)
        if start == 0 {
            if end == 0 {
                return false
            }
        }
        return start < end
    }

    fn ast_name_start(&self, id: Int, fallback: Int) -> Int {
        if self.ast_has_aux(id) {
            return self.ast_aux_start(id)
        }
        return fallback
    }

    fn ast_name_end(&self, id: Int, fallback: Int) -> Int {
        if self.ast_has_aux(id) {
            return self.ast_aux_end(id)
        }
        return fallback
    }

    fn ast_detail(&self, id: Int) -> Int {
        if id < 0 {
            return 0
        }
        return arena_node_detail(self.low_arena, id)
    }

    fn ast_child_count(&self, id: Int) -> Int {
        if id < 0 {
            return 0
        }
        return arena_node_child_count(self.low_arena, id)
    }

    fn ast_child(&self, id: Int, index: Int) -> Int {
        if id < 0 {
            return NONE
        }
        return arena_node_child_at(self.low_arena, id, index)
    }

    fn ast_has_flag(&self, id: Int, flag: Int) -> Bool {
        if id < 0 {
            return false
        }
        return arena_node_has_flag(self.low_arena, id, flag)
    }

    /// The node name if the arena has one, else its text payload.
    fn ast_name_text(&self, id: Int) -> String {
        if id < 0 {
            return ""
        }
        let name: String = arena_node_name(self.low_arena, id)
        if len(name) > 0 {
            return name
        }
        free_string(name)
        return arena_node_text(self.low_arena, id)
    }

    fn ast_text(&self, id: Int) -> String {
        if id < 0 {
            return ""
        }
        return arena_node_text(self.low_arena, id)
    }

    fn at(&self, values: Vec[Int], index: Int) -> Int {
        let slot: *mut Int = values.get(index)
        return unsafe { *slot }
    }

    /// Children whose kind falls in the frozen `[first, last]` category range.
    fn ast_kids_in(&self, id: Int, first: Int, last: Int) -> Vec[Int] {
        var ids: Vec[Int] = Vec.new(0)
        let total: Int = self.ast_child_count(id)
        var index: Int = 0
        while index < total {
            let child: Int = self.ast_child(id, index)
            let kind: Int = self.ast_kind(child)
            if kind >= first {
                if kind <= last {
                    ids.push(child)
                }
            }
            index = index + 1
        }
        return ids
    }

    fn ast_first_in(&self, id: Int, first: Int, last: Int) -> Int {
        let total: Int = self.ast_child_count(id)
        var index: Int = 0
        while index < total {
            let child: Int = self.ast_child(id, index)
            let kind: Int = self.ast_kind(child)
            if kind >= first {
                if kind <= last {
                    return child
                }
            }
            index = index + 1
        }
        return NONE
    }

    fn ast_nth_in(&self, id: Int, first: Int, last: Int, ordinal: Int) -> Int {
        var seen: Int = 0
        let total: Int = self.ast_child_count(id)
        var index: Int = 0
        while index < total {
            let child: Int = self.ast_child(id, index)
            let kind: Int = self.ast_kind(child)
            if kind >= first {
                if kind <= last {
                    if seen == ordinal {
                        return child
                    }
                    seen = seen + 1
                }
            }
            index = index + 1
        }
        return NONE
    }

    fn ast_count_in(&self, id: Int, first: Int, last: Int) -> Int {
        var seen: Int = 0
        let total: Int = self.ast_child_count(id)
        var index: Int = 0
        while index < total {
            let child: Int = self.ast_child(id, index)
            let kind: Int = self.ast_kind(child)
            if kind >= first {
                if kind <= last {
                    seen = seen + 1
                }
            }
            index = index + 1
        }
        return seen
    }

    fn ast_first_type(&self, id: Int) -> Int {
        return self.ast_first_in(id, CAT_TYPE_FIRST, CAT_TYPE_LAST)
    }

    fn ast_first_pattern(&self, id: Int) -> Int {
        return self.ast_first_in(id, CAT_PAT_FIRST, CAT_PAT_LAST)
    }

    fn ast_first_expr(&self, id: Int) -> Int {
        return self.ast_first_in(id, CAT_EXPR_FIRST, CAT_EXPR_LAST)
    }

    fn ast_first_block(&self, id: Int) -> Int {
        return self.ast_first_in(id, K_BLOCK, K_BLOCK)
    }

    fn ast_first_path(&self, id: Int) -> Int {
        return self.ast_first_in(id, K_PATH, K_PATH)
    }

    // ---- HIR writes ---------------------------------------------------

    fn entry(&self, arena: Int, kind: Int, start: Int, end: Int) -> Int {
        return hir_entry_new(self.low_hir, arena, kind, start, end)
    }

    fn set_slot(&self, arena: Int, id: Int, slot: Int, value: Int) -> Int {
        let stored: Bool = hir_entry_set(self.low_hir, arena, id, slot, value)
        return 0
    }

    fn get_slot(&self, arena: Int, id: Int, slot: Int) -> Int {
        return hir_entry_payload(self.low_hir, arena, id, slot)
    }

    fn set_inline(&self, base: Int, slot: Int, value: Int) -> Int {
        let stored: Bool = hir_inline_set(self.low_hir, base, slot, value)
        return 0
    }

    fn inline_new(&self, width: Int) -> Int {
        return hir_inline_new(self.low_hir, width)
    }

    fn pool_append(&self, value: Int) -> Int {
        return hir_pool_append(self.low_hir, value)
    }

    fn add_flag(&self, arena: Int, id: Int, flag: Int) -> Int {
        let added: Bool = hir_entry_add_flag(self.low_hir, arena, id, flag)
        return 0
    }

    fn intern(&self, text: String) -> Int {
        if len(text) == 0 {
            free_string(text)
            return NONE
        }
        let slice: StringView = view(text)
        let id: Int = hir_intern(self.low_hir, slice)
        free_string(text)
        return id
    }

    fn intern_name(&self, id: Int) -> Int {
        let text: String = self.ast_name_text(id)
        return self.intern(text)
    }

    /// Parses an all-digit string, releasing `text`; `-1` when not a number.
    fn parse_digits(&self, text: String) -> Int {
        let total: Int = len(text)
        if total == 0 {
            free_string(text)
            return NONE
        }
        var value: Int = 0
        var all_digits: Bool = true
        var index: Int = 0
        while index < total {
            let found: Option[Int] = byte_at(text, index)
            let byte: Int = match found {
                Option.Some(digit) => digit,
                Option.None => 0,
            }
            if byte < 48 {
                all_digits = false
            }
            if byte > 57 {
                all_digits = false
            }
            if all_digits {
                value = value * 10 + (byte - 48)
            }
            index = index + 1
        }
        free_string(text)
        if all_digits {
            return value
        }
        return NONE
    }

    /// Appends every id of `ids` to the pool as one contiguous run, releasing
    /// `ids`.
    fn append_run(&self, ids: Vec[Int]) -> Run {
        let total: Int = ids.len()
        if total == 0 {
            ids.free()
            return empty_run()
        }
        var first: Int = NONE
        var index: Int = 0
        while index < total {
            let offset: Int = self.pool_append(self.at(ids, index))
            if index == 0 {
                first = offset
            }
            index = index + 1
        }
        ids.free()
        return Run { run_first: first, run_count: total }
    }

    // ---- const table --------------------------------------------------

    fn collect_consts(var self, parser: *mut U8) -> Int {
        let total: Int = parser_item_count(parser)
        var index: Int = 0
        while index < total {
            let item: Int = parser_item_at(parser, index)
            if self.ast_kind(item) == K_CONST {
                let value_ast: Int = self.ast_first_expr(item)
                if self.ast_kind(value_ast) == K_EXPR_INTEGER {
                    let text: String = self.ast_text(value_ast)
                    let value: Int = self.parse_digits(text)
                    if value >= 0 {
                        let name_id: Int = self.intern_name(item)
                        var names: Vec[Int] = self.low_const_names
                        names.push(name_id)
                        self.low_const_names = names
                        var values: Vec[Int] = self.low_const_values
                        values.push(value)
                        self.low_const_values = values
                    }
                }
            }
            index = index + 1
        }
        return 0
    }

    fn const_value(&self, name_id: Int) -> Int {
        if name_id < 0 {
            return NONE
        }
        let total: Int = self.low_const_values.len()
        var index: Int = 0
        while index < total {
            if self.at(self.low_const_names, index) == name_id {
                return self.at(self.low_const_values, index)
            }
            index = index + 1
        }
        return NONE
    }

    // ---- diagnostics --------------------------------------------------

    fn record_diag(var self, kind: Int, start: Int, end: Int) -> Int {
        var recorded: Vec[Int] = self.low_diags
        recorded.push(kind)
        recorded.push(start)
        recorded.push(end)
        self.low_diags = recorded
        return 0 - 1
    }

    // ---- module -------------------------------------------------------

    fn run(var self, parser: *mut U8) -> Int {
        let package_index: Int = parser_package(parser)
        if package_index >= 0 {
            let stored: Bool = hir_module_set_package(self.low_hir, package_index)
            if !stored {
                return 1
            }
        }
        let use_total: Int = parser_use_count(parser)
        var index: Int = 0
        while index < use_total {
            let use_ast: Int = parser_use_at(parser, index)
            hir_module_add_use(self.low_hir, use_ast)
            index = index + 1
        }
        self.collect_consts(parser)
        let item_total: Int = parser_item_count(parser)
        // First pass: allocate every top-level item entry before any child is
        // lowered. The oracle gives top-level items the id run 0..N-1 even when
        // they own methods; lowering children first shifted `item.<n> id=` by
        // the number of trait/impl/extend methods that precede the item.
        var item_asts: Vec[Int] = Vec.new(0)
        var item_entries: Vec[Int] = Vec.new(0)
        index = 0
        while index < item_total {
            let item_ast: Int = parser_item_at(parser, index)
            let item_kind: Int = self.item_kind_of(self.ast_kind(item_ast))
            if item_kind >= 0 {
                var asts: Vec[Int] = item_asts
                asts.push(item_ast)
                item_asts = asts
                var entries: Vec[Int] = item_entries
                entries.push(self.entry(ARENA_ITEM, item_kind, self.ast_start(item_ast), self.ast_end(item_ast)))
                item_entries = entries
            }
            index = index + 1
        }
        let lower_total: Int = item_asts.len()
        index = 0
        while index < lower_total {
            let item_ast: Int = self.at(item_asts, index)
            let entry: Int = self.at(item_entries, index)
            let item: Int = self.lower_item_into(item_ast, entry)
            if item >= 0 {
                var lowered: Vec[Int] = self.low_items
                lowered.push(item)
                self.low_items = lowered
            }
            index = index + 1
        }
        item_asts.free()
        item_entries.free()
        // Item ids live in the shared scalar pool: lowering appends payload and
        // inline records between items, so the run must be pushed after every
        // item is lowered, or `hir_module_item_at(first + index)` reads foreign
        // slots (struct duplicated as item.3, functions missing).
        let item_run: Int = self.low_items.len()
        index = 0
        while index < item_run {
            let item_id: Int = self.at(self.low_items, index)
            hir_module_add_item(self.low_hir, item_id)
            index = index + 1
        }
        // Diagnostics are the last run for the same reason.
        let diag_width: Int = 3
        let diag_run: Int = self.low_diags.len()
        index = 0
        while index + diag_width <= diag_run {
            let kind: Int = self.at(self.low_diags, index)
            let start: Int = self.at(self.low_diags, index + 1)
            let end: Int = self.at(self.low_diags, index + 2)
            hir_module_add_diag(self.low_hir, kind, start, end)
            index = index + diag_width
        }
        return 0
    }
    // ---- items --------------------------------------------------------

    /// HIR item kind for an AST top-level item kind, or `-1` when the node is
    /// not lowered as an item.
    fn item_kind_of(&self, ast_kind: Int) -> Int {
        if ast_kind == K_FUNCTION {
            return ITEM_FUNCTION
        }
        if ast_kind == K_CONST {
            return ITEM_CONST
        }
        if ast_kind == K_STATIC {
            return ITEM_STATIC
        }
        if ast_kind == K_STRUCT {
            return ITEM_STRUCT
        }
        if ast_kind == K_ENUM {
            return ITEM_ENUM
        }
        if ast_kind == K_TRAIT {
            return ITEM_TRAIT
        }
        if ast_kind == K_IMPL {
            return ITEM_IMPL
        }
        if ast_kind == K_EXTEND {
            return ITEM_EXTEND
        }
        if ast_kind == K_TYPE_ALIAS {
            return ITEM_TYPE_ALIAS
        }
        if ast_kind == K_EXTERN_BLOCK {
            return ITEM_EXTERN_BLOCK
        }
        return NONE
    }

    fn lower_item_into(var self, item: Int, entry: Int) -> Int {
        let kind: Int = self.ast_kind(item)
        if kind == K_FUNCTION {
            return self.lower_function_into(item, entry)
        }
        if kind == K_CONST {
            return self.lower_global_into(item, ITEM_CONST, entry)
        }
        if kind == K_STATIC {
            return self.lower_global_into(item, ITEM_STATIC, entry)
        }
        if kind == K_STRUCT {
            return self.lower_struct_into(item, entry)
        }
        if kind == K_ENUM {
            return self.lower_enum_into(item, entry)
        }
        if kind == K_TRAIT {
            return self.lower_trait_into(item, entry)
        }
        if kind == K_IMPL {
            return self.lower_impl_into(item, entry)
        }
        if kind == K_EXTEND {
            return self.lower_extend_into(item, entry)
        }
        if kind == K_TYPE_ALIAS {
            return self.lower_alias_into(item, entry)
        }
        if kind == K_EXTERN_BLOCK {
            return self.lower_extern_block_into(item, entry)
        }
        return NONE
    }

    fn lower_function(var self, item: Int) -> Int {
        let entry: Int = self.entry(ARENA_ITEM, ITEM_FUNCTION, self.ast_start(item), self.ast_end(item))
        return self.lower_function_into(item, entry)
    }

    fn lower_global(var self, item: Int, hir_kind: Int) -> Int {
        let entry: Int = self.entry(ARENA_ITEM, hir_kind, self.ast_start(item), self.ast_end(item))
        return self.lower_global_into(item, hir_kind, entry)
    }
    fn lower_item(var self, item: Int) -> Int {
        let kind: Int = self.item_kind_of(self.ast_kind(item))
        if kind < 0 {
            return NONE
        }
        let entry: Int = self.entry(ARENA_ITEM, kind, self.ast_start(item), self.ast_end(item))
        return self.lower_item_into(item, entry)
    }

    fn lower_function_into(var self, item: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let generics: Run = self.lower_generics(item)
        let params: Run = self.lower_params(item)
        let ret_ty: Int = self.lower_type(self.ast_first_type(item))
        let wheres: Run = self.lower_wheres(item)
        let body: Int = self.lower_block(self.ast_first_block(item))
        self.fill_item_head(entry, item, start, end)
        // `Function.span` starts at the `fn` keyword; the item entry span keeps
        // the modifiers (see `FunctionDecl` in the AST).
        self.set_slot(ARENA_ITEM, entry, ITEM_DECL_START, self.ast_decl_start(item))
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_FIRST, generics.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_COUNT, generics.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_PARAM_FIRST, params.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_PARAM_COUNT, params.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_RET_TY, ret_ty)
        self.set_slot(ARENA_ITEM, entry, ITEM_WHERE_FIRST, wheres.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_WHERE_COUNT, wheres.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_BODY, body)
        if self.ast_has_flag(item, ast_flag_async()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_async())
        }
        if self.ast_has_flag(item, ast_flag_unsafe()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_unsafe())
        }
        return entry
    }

    fn lower_global_into(var self, item: Int, hir_kind: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let ty: Int = self.lower_type(self.ast_first_type(item))
        let value: Int = self.lower_expr(self.ast_first_expr(item))
        self.fill_item_head(entry, item, start, end)
        self.set_slot(ARENA_ITEM, entry, ITEM_VALUE_TY, ty)
        self.set_slot(ARENA_ITEM, entry, ITEM_VALUE_EXPR, value)
        return entry
    }

    fn lower_struct_into(var self, item: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let generics: Run = self.lower_generics(item)
        let fields: Run = self.lower_fields(item)
        self.fill_item_head(entry, item, start, end)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_FIRST, generics.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_COUNT, generics.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_FIELD_FIRST, fields.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_FIELD_COUNT, fields.run_count)
        if self.ast_has_flag(item, ast_flag_extern()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_extern())
        }
        if self.ast_has_flag(item, ast_flag_data()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_data())
        }
        return entry
    }

    fn lower_enum_into(var self, item: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let generics: Run = self.lower_generics(item)
        let variants: Run = self.lower_variants(item)
        self.fill_item_head(entry, item, start, end)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_FIRST, generics.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_COUNT, generics.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_VARIANT_FIRST, variants.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_VARIANT_COUNT, variants.run_count)
        // 接口工件（`.qi`）里的每个类型声明都是 `extern`：parser 只为 struct
        // 写了这条规则，enum 的 AST 旗标由 interface 模式补上（同 struct），
        // HIR 这里把同一个旗标继续传递下去。
        if self.ast_has_flag(item, ast_flag_extern()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_extern())
        }
        return entry
    }

    fn lower_trait_into(var self, item: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let generics: Run = self.lower_generics(item)
        let methods: Run = self.lower_methods(item)
        self.fill_item_head(entry, item, start, end)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_FIRST, generics.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_COUNT, generics.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_FIRST, methods.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_COUNT, methods.run_count)
        if self.ast_has_flag(item, ast_flag_unsafe()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_unsafe())
        }
        return entry
    }

    fn lower_impl_into(var self, item: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let generics: Run = self.lower_generics(item)
        let trait_ast: Int = self.ast_first_type(item)
        let target_ast: Int = self.ast_nth_in(item, CAT_TYPE_FIRST, CAT_TYPE_LAST, 1)
        var trait_ty: Int = NONE
        var target_ty: Int = NONE
        if target_ast >= 0 {
            trait_ty = self.lower_type(trait_ast)
            target_ty = self.lower_type(target_ast)
        } else {
            target_ty = self.lower_type(trait_ast)
        }
        let wheres: Run = self.lower_wheres(item)
        let methods: Run = self.lower_methods(item)
        self.fill_item_head(entry, item, start, end)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_FIRST, generics.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_COUNT, generics.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_WHERE_FIRST, wheres.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_WHERE_COUNT, wheres.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_FIRST, methods.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_COUNT, methods.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_TRAIT_TY, trait_ty)
        self.set_slot(ARENA_ITEM, entry, ITEM_TARGET_TY, target_ty)
        if self.ast_has_flag(item, ast_flag_unsafe()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_unsafe())
        }
        return entry
    }

    fn lower_extend_into(var self, item: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let generics: Run = self.lower_generics(item)
        let target_ty: Int = self.lower_type(self.ast_first_type(item))
        let wheres: Run = self.lower_wheres(item)
        let methods: Run = self.lower_methods(item)
        self.fill_item_head(entry, item, start, end)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_FIRST, generics.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_COUNT, generics.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_WHERE_FIRST, wheres.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_WHERE_COUNT, wheres.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_FIRST, methods.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_COUNT, methods.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_TARGET_TY, target_ty)
        return entry
    }

    fn lower_alias_into(var self, item: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let generics: Run = self.lower_generics(item)
        let ty: Int = self.lower_type(self.ast_first_type(item))
        self.fill_item_head(entry, item, start, end)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_FIRST, generics.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_COUNT, generics.run_count)
        self.set_slot(ARENA_ITEM, entry, ITEM_VALUE_TY, ty)
        if self.ast_has_flag(item, ast_flag_opaque()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_opaque())
        }
        return entry
    }

    fn lower_extern_block_into(var self, item: Int, entry: Int) -> Int {
        let start: Int = self.ast_start(item)
        let end: Int = self.ast_end(item)
        let abi_text: String = self.ast_text(item)
        let abi: Int = self.intern(abi_text)
        let functions: Run = self.lower_methods(item)
        self.set_slot(ARENA_ITEM, entry, ITEM_NAME, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_NAME_START, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_NAME_END, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_ABI, abi)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_FIRST, functions.run_first)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_COUNT, functions.run_count)
        if self.ast_has_flag(item, ast_flag_public()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_public())
        }
        // Oracle HIR gives every function nested in an extern block the block's
        // ABI (the AST only flags the block, not each declaration).
        var fn_index: Int = 0
        while fn_index < functions.run_count {
            let fn_id: Int = hir_pool_get(self.low_hir, functions.run_first + fn_index)
            self.set_slot(ARENA_ITEM, fn_id, ITEM_ABI, abi)
            fn_index = fn_index + 1
        }
        return entry
    }

    /// Writes the shared item payload head (name/name span/abi and the absent
    /// child sentinels) for every item kind.
    fn fill_item_head(var self, entry: Int, item: Int, start: Int, end: Int) -> Int {
        let name: Int = self.intern_name(item)
        let abi: Int = self.abi_of(item)
        self.set_slot(ARENA_ITEM, entry, ITEM_NAME, name)
        self.set_slot(ARENA_ITEM, entry, ITEM_NAME_START, self.ast_name_start(item, start))
        self.set_slot(ARENA_ITEM, entry, ITEM_NAME_END, self.ast_name_end(item, end))
        self.set_slot(ARENA_ITEM, entry, ITEM_ABI, abi)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_FIRST, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_GENERIC_COUNT, 0)
        self.set_slot(ARENA_ITEM, entry, ITEM_PARAM_FIRST, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_PARAM_COUNT, 0)
        self.set_slot(ARENA_ITEM, entry, ITEM_RET_TY, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_WHERE_FIRST, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_WHERE_COUNT, 0)
        self.set_slot(ARENA_ITEM, entry, ITEM_BODY, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_VALUE_TY, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_VALUE_EXPR, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_FIELD_FIRST, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_FIELD_COUNT, 0)
        self.set_slot(ARENA_ITEM, entry, ITEM_VARIANT_FIRST, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_VARIANT_COUNT, 0)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_FIRST, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_METHOD_COUNT, 0)
        self.set_slot(ARENA_ITEM, entry, ITEM_TRAIT_TY, NONE)
        self.set_slot(ARENA_ITEM, entry, ITEM_TARGET_TY, NONE)
        if self.ast_has_flag(item, ast_flag_public()) {
            self.add_flag(ARENA_ITEM, entry, hir_flag_public())
        }
        return entry
    }

    /// `extern "abi"` text, `-1` when the item has no ABI. `extern` functions
    /// carry the ABI string in their text attribute but the parser only sets
    /// the extern flag on `extern` blocks, so key off the text (intern maps the
    /// empty string to `-1`).
    fn abi_of(&self, item: Int) -> Int {
        return self.intern(self.ast_text(item))
    }

    // ---- signature payloads -------------------------------------------

    fn lower_generics(&self, owner: Int) -> Run {
        let ids: Vec[Int] = self.ast_kids_in(owner, K_GENERIC_PARAM, K_GENERIC_PARAM)
        let total: Int = ids.len()
        if total == 0 {
            ids.free()
            return empty_run()
        }
        var meta: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            let generic: Int = self.at(ids, index)
            let start: Int = self.ast_start(generic)
            let end: Int = self.ast_end(generic)
            let bounds: Vec[Int] = self.ast_kids_in(generic, K_PATH, K_PATH)
            let bound_run: Run = self.append_run(bounds)
            meta.push(self.intern_name(generic))
            meta.push(self.ast_name_start(generic, start))
            meta.push(self.ast_name_end(generic, end))
            meta.push(bound_run.run_first)
            meta.push(bound_run.run_count)
            index = index + 1
        }
        ids.free()
        var first_base: Int = NONE
        index = 0
        while index < total {
            let base: Int = self.inline_new(W_GENERIC)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_GENERIC
            self.set_inline(base, GENERIC_NAME, self.at(meta, offset + GENERIC_NAME))
            self.set_inline(base, GENERIC_NAME_START, self.at(meta, offset + GENERIC_NAME_START))
            self.set_inline(base, GENERIC_NAME_END, self.at(meta, offset + GENERIC_NAME_END))
            self.set_inline(base, GENERIC_BOUND_FIRST, self.at(meta, offset + GENERIC_BOUND_FIRST))
            self.set_inline(base, GENERIC_BOUND_COUNT, self.at(meta, offset + GENERIC_BOUND_COUNT))
            index = index + 1
        }
        meta.free()
        return Run { run_first: first_base, run_count: total }
    }

    fn lower_wheres(&self, owner: Int) -> Run {
        let ids: Vec[Int] = self.ast_kids_in(owner, K_WHERE, K_WHERE)
        let total: Int = ids.len()
        if total == 0 {
            ids.free()
            return empty_run()
        }
        var meta: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            let where_ast: Int = self.at(ids, index)
            let target: Int = self.lower_type(self.ast_first_type(where_ast))
            let bounds: Vec[Int] = self.ast_kids_in(where_ast, K_PATH, K_PATH)
            let bound_run: Run = self.append_run(bounds)
            meta.push(target)
            meta.push(bound_run.run_first)
            meta.push(bound_run.run_count)
            index = index + 1
        }
        ids.free()
        var first_base: Int = NONE
        index = 0
        while index < total {
            let base: Int = self.inline_new(W_WHERE)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_WHERE
            self.set_inline(base, WHERE_TARGET, self.at(meta, offset + WHERE_TARGET))
            self.set_inline(base, WHERE_BOUND_FIRST, self.at(meta, offset + WHERE_BOUND_FIRST))
            self.set_inline(base, WHERE_BOUND_COUNT, self.at(meta, offset + WHERE_BOUND_COUNT))
            index = index + 1
        }
        meta.free()
        return Run { run_first: first_base, run_count: total }
    }

    fn lower_params(var self, owner: Int) -> Run {
        var ids: Vec[Int] = Vec.new(0)
        let child_total: Int = self.ast_child_count(owner)
        var index: Int = 0
        while index < child_total {
            let child: Int = self.ast_child(owner, index)
            let kind: Int = self.ast_kind(child)
            if kind == K_PARAM_REGULAR {
                ids.push(child)
            }
            if kind == K_PARAM_RECEIVER {
                ids.push(child)
            }
            index = index + 1
        }
        let total: Int = ids.len()
        if total == 0 {
            ids.free()
            return empty_run()
        }
        var meta: Vec[Int] = Vec.new(0)
        index = 0
        while index < total {
            let param: Int = self.at(ids, index)
            let start: Int = self.ast_start(param)
            let end: Int = self.ast_end(param)
            if self.ast_kind(param) == K_PARAM_RECEIVER {
                meta.push(PARAM_RECEIVER)
                meta.push(start)
                meta.push(end)
                meta.push(NONE)
                meta.push(self.lower_type(self.ast_first_type(param)))
                meta.push(NONE)
                meta.push(self.receiver_kind(param))
                meta.push(NONE)
            } else {
                meta.push(PARAM_REGULAR)
                meta.push(self.ast_name_start(param, start))
                meta.push(self.ast_name_end(param, end))
                meta.push(self.intern_name(param))
                meta.push(self.lower_param_type(param))
                meta.push(self.lower_expr(self.ast_first_expr(param)))
                meta.push(NONE)
                if self.ast_has_flag(param, ast_flag_borrow()) {
                    meta.push(1)
                } else {
                    meta.push(0)
                }
            }
            index = index + 1
        }
        ids.free()
        var first_base: Int = NONE
        index = 0
        while index < total {
            let base: Int = self.inline_new(W_PARAM)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_PARAM
            self.set_inline(base, PARAM_KIND, self.at(meta, offset + PARAM_KIND))
            self.set_inline(base, PARAM_START, self.at(meta, offset + PARAM_START))
            self.set_inline(base, PARAM_END, self.at(meta, offset + PARAM_END))
            self.set_inline(base, PARAM_NAME, self.at(meta, offset + PARAM_NAME))
            self.set_inline(base, PARAM_TY, self.at(meta, offset + PARAM_TY))
            self.set_inline(base, PARAM_DEFAULT, self.at(meta, offset + PARAM_DEFAULT))
            self.set_inline(base, PARAM_RECEIVER_KIND, self.at(meta, offset + PARAM_RECEIVER_KIND))
            self.set_inline(base, PARAM_AUX0, self.at(meta, offset + PARAM_AUX0))
            index = index + 1
        }
        meta.free()
        return Run { run_first: first_base, run_count: total }
    }

    /// Maps the frozen AST receiver code onto the HIR receiver kind.
    fn receiver_kind(&self, param: Int) -> Int {
        let code: Int = self.ast_detail(param)
        if code == 1 {
            return RECEIVER_READONLY
        }
        if code == 2 {
            return RECEIVER_MUTABLE
        }
        if code == 3 {
            return RECEIVER_MOVE
        }
        if code == 4 {
            return RECEIVER_VALUE
        }
        if code == 5 {
            return RECEIVER_SHARED
        }
        return NONE
    }

    fn lower_fields(var self, owner: Int) -> Run {
        let ids: Vec[Int] = self.ast_kids_in(owner, K_FIELD, K_FIELD)
        let total: Int = ids.len()
        if total == 0 {
            ids.free()
            return empty_run()
        }
        var meta: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            let field_ast: Int = self.at(ids, index)
            let start: Int = self.ast_start(field_ast)
            let end: Int = self.ast_end(field_ast)
            var flags: Int = 0
            if self.ast_has_flag(field_ast, ast_flag_public()) {
                flags = hir_flag_public()
            }
            let ty: Int = self.lower_type(self.ast_first_type(field_ast))
            let default_value: Int = self.lower_expr(self.ast_first_expr(field_ast))
            meta.push(flags)
            meta.push(self.intern_name(field_ast))
            meta.push(self.ast_name_start(field_ast, start))
            meta.push(self.ast_name_end(field_ast, end))
            meta.push(ty)
            meta.push(default_value)
            index = index + 1
        }
        ids.free()
        var first_base: Int = NONE
        index = 0
        while index < total {
            let base: Int = self.inline_new(W_FIELD)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_FIELD
            self.set_inline(base, FIELD_FLAGS, self.at(meta, offset + FIELD_FLAGS))
            self.set_inline(base, FIELD_NAME, self.at(meta, offset + FIELD_NAME))
            self.set_inline(base, FIELD_NAME_START, self.at(meta, offset + FIELD_NAME_START))
            self.set_inline(base, FIELD_NAME_END, self.at(meta, offset + FIELD_NAME_END))
            self.set_inline(base, FIELD_TY, self.at(meta, offset + FIELD_TY))
            self.set_inline(base, FIELD_DEFAULT, self.at(meta, offset + FIELD_DEFAULT))
            index = index + 1
        }
        meta.free()
        return Run { run_first: first_base, run_count: total }
    }

    fn lower_variants(var self, owner: Int) -> Run {
        let ids: Vec[Int] = self.ast_kids_in(owner, K_VARIANT, K_VARIANT)
        let total: Int = ids.len()
        if total == 0 {
            ids.free()
            return empty_run()
        }
        var meta: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            let variant_ast: Int = self.at(ids, index)
            let start: Int = self.ast_start(variant_ast)
            let end: Int = self.ast_end(variant_ast)
            let shape: Int = self.variant_shape(variant_ast)
            var tuple_run: Run = empty_run()
            var field_run: Run = empty_run()
            if shape == VARIANT_TUPLE {
                let types: Vec[Int] = self.ast_kids_in(variant_ast, CAT_TYPE_FIRST, CAT_TYPE_LAST)
                var lowered: Vec[Int] = Vec.new(0)
                var type_index: Int = 0
                while type_index < types.len() {
                    lowered.push(self.lower_type(self.at(types, type_index)))
                    type_index = type_index + 1
                }
                types.free()
                tuple_run = self.append_run(lowered)
            }
            if shape == VARIANT_STRUCT {
                field_run = self.lower_fields(variant_ast)
            }
            meta.push(self.intern_name(variant_ast))
            meta.push(self.ast_name_start(variant_ast, start))
            meta.push(self.ast_name_end(variant_ast, end))
            meta.push(shape)
            meta.push(tuple_run.run_first)
            meta.push(tuple_run.run_count)
            meta.push(field_run.run_first)
            meta.push(field_run.run_count)
            index = index + 1
        }
        ids.free()
        var first_base: Int = NONE
        index = 0
        while index < total {
            let base: Int = self.inline_new(W_VARIANT)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_VARIANT
            self.set_inline(base, VARIANT_NAME, self.at(meta, offset + VARIANT_NAME))
            self.set_inline(base, VARIANT_NAME_START, self.at(meta, offset + VARIANT_NAME_START))
            self.set_inline(base, VARIANT_NAME_END, self.at(meta, offset + VARIANT_NAME_END))
            self.set_inline(base, VARIANT_SHAPE, self.at(meta, offset + VARIANT_SHAPE))
            self.set_inline(base, VARIANT_TUPLE_FIRST, self.at(meta, offset + VARIANT_TUPLE_FIRST))
            self.set_inline(base, VARIANT_TUPLE_COUNT, self.at(meta, offset + VARIANT_TUPLE_COUNT))
            self.set_inline(base, VARIANT_FIELD_FIRST, self.at(meta, offset + VARIANT_FIELD_FIRST))
            self.set_inline(base, VARIANT_FIELD_COUNT, self.at(meta, offset + VARIANT_FIELD_COUNT))
            index = index + 1
        }
        meta.free()
        return Run { run_first: first_base, run_count: total }
    }

    fn variant_shape(&self, variant_ast: Int) -> Int {
        let shape: Int = self.ast_detail(variant_ast)
        if shape == 2 {
            return VARIANT_TUPLE
        }
        if shape == 3 {
            return VARIANT_STRUCT
        }
        return VARIANT_UNIT
    }

    fn lower_methods(var self, owner: Int) -> Run {
        let ids: Vec[Int] = self.ast_kids_in(owner, K_FUNCTION, K_FUNCTION)
        let total: Int = ids.len()
        if total == 0 {
            ids.free()
            return empty_run()
        }
        var lowered: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            lowered.push(self.lower_function(self.at(ids, index)))
            index = index + 1
        }
        ids.free()
        return self.append_run(lowered)
    }

    // ---- types --------------------------------------------------------

    fn lower_type(&self, ast_id: Int) -> Int {
        if ast_id < 0 {
            return NONE
        }
        let kind: Int = self.ast_kind(ast_id)
        if kind == K_TYPE_POINTER {
            return self.lower_type_pointer(ast_id)
        }
        if kind == K_TYPE_ARRAY {
            return self.lower_type_array(ast_id)
        }
        if kind == K_TYPE_NAMED {
            return self.lower_type_named(ast_id)
        }
        if kind == K_TYPE_TUPLE {
            return self.lower_type_tuple(ast_id)
        }
        if kind == K_TYPE_CALLABLE {
            return self.lower_type_callable(ast_id)
        }
        return NONE
    }

    /// The HIR type of a regular parameter.
    ///
    /// A plain parameter lowers its declared type. `&T` keeps the `&` out of
    /// the AST, so it lowers to a read-only pointer (`*const T`) over the
    /// underlying type - the ABI the reference frontend uses for a borrow
    /// parameter - and the inner type is allocated first so type ids match the
    /// oracle.
    fn lower_param_type(&self, param: Int) -> Int {
        let ast_id: Int = self.ast_first_type(param)
        if ast_id < 0 {
            return NONE
        }
        if !self.ast_has_flag(param, ast_flag_borrow()) {
            return self.lower_type(ast_id)
        }
        return self.lower_type_borrow(ast_id)
    }

    fn lower_type_pointer(&self, ast_id: Int) -> Int {
        let inner: Int = self.lower_type(self.ast_first_type(ast_id))
        let entry: Int = self.lower_pointer_entry(inner, self.ast_start(ast_id), self.ast_end(ast_id))
        if self.ast_has_flag(ast_id, ast_flag_pointer_const()) {
            self.add_flag(ARENA_TYPE, entry, hir_flag_pointer_const())
        }
        return entry
    }

    /// `&T` parameter type: a `*const T` whose span is the underlying type's
    /// span (the reference lowers it that way; the AST never holds the `&`).
    fn lower_type_borrow(&self, ast_id: Int) -> Int {
        let inner: Int = self.lower_type(ast_id)
        let entry: Int = self.lower_pointer_entry(inner, self.ast_start(ast_id), self.ast_end(ast_id))
        self.add_flag(ARENA_TYPE, entry, hir_flag_pointer_const())
        return entry
    }

    /// A `Pointer` type entry with every non-pointer slot cleared.
    fn lower_pointer_entry(&self, inner: Int, start: Int, end: Int) -> Int {
        let entry: Int = self.entry(ARENA_TYPE, TYPE_POINTER, start, end)
        self.set_slot(ARENA_TYPE, entry, TYPE_INNER, inner)
        self.set_slot(ARENA_TYPE, entry, TYPE_ELEMENT, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_KIND, LEN_NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_VALUE, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_PATH, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_FIRST, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_COUNT, 0)
        self.set_slot(ARENA_TYPE, entry, TYPE_RET, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_FIRST, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_COUNT, 0)
        return entry
    }

    fn lower_type_array(&self, ast_id: Int) -> Int {
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        let element: Int = self.lower_type(self.ast_first_type(ast_id))
        let text: String = self.ast_text(ast_id)
        var len_kind: Int = LEN_NONE
        var len_value: Int = NONE
        let digits: Int = self.parse_digits(text)
        if digits >= 0 {
            len_kind = LEN_KNOWN
            len_value = digits
        } else {
            let again: String = self.ast_text(ast_id)
            if len(again) > 0 {
                let name_id: Int = self.intern(again)
                let const_value: Int = self.const_value(name_id)
                if const_value >= 0 {
                    len_kind = LEN_KNOWN
                    len_value = const_value
                } else {
                    len_kind = LEN_GENERIC
                    len_value = name_id
                }
            } else {
                free_string(again)
            }
        }
        let entry: Int = self.entry(ARENA_TYPE, TYPE_ARRAY, start, end)
        self.set_slot(ARENA_TYPE, entry, TYPE_INNER, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ELEMENT, element)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_KIND, len_kind)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_VALUE, len_value)
        self.set_slot(ARENA_TYPE, entry, TYPE_PATH, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_FIRST, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_COUNT, 0)
        self.set_slot(ARENA_TYPE, entry, TYPE_RET, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_FIRST, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_COUNT, 0)
        return entry
    }

    fn lower_type_named(&self, ast_id: Int) -> Int {
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        let path: Int = self.ast_first_path(ast_id)
        let args: Vec[Int] = self.ast_kids_in(ast_id, CAT_TYPE_FIRST, CAT_TYPE_LAST)
        var lowered: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < args.len() {
            lowered.push(self.lower_type(self.at(args, index)))
            index = index + 1
        }
        args.free()
        let arg_run: Run = self.append_run(lowered)
        let entry: Int = self.entry(ARENA_TYPE, TYPE_NAMED, start, end)
        self.set_slot(ARENA_TYPE, entry, TYPE_INNER, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ELEMENT, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_KIND, LEN_NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_VALUE, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_PATH, path)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_FIRST, arg_run.run_first)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_COUNT, arg_run.run_count)
        self.set_slot(ARENA_TYPE, entry, TYPE_RET, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_FIRST, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_COUNT, 0)
        return entry
    }

    fn lower_type_tuple(&self, ast_id: Int) -> Int {
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        let items: Vec[Int] = self.ast_kids_in(ast_id, CAT_TYPE_FIRST, CAT_TYPE_LAST)
        var lowered: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < items.len() {
            lowered.push(self.lower_type(self.at(items, index)))
            index = index + 1
        }
        items.free()
        let item_run: Run = self.append_run(lowered)
        let entry: Int = self.entry(ARENA_TYPE, TYPE_TUPLE, start, end)
        self.set_slot(ARENA_TYPE, entry, TYPE_INNER, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ELEMENT, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_KIND, LEN_NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_VALUE, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_PATH, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_FIRST, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_COUNT, 0)
        self.set_slot(ARENA_TYPE, entry, TYPE_RET, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_FIRST, item_run.run_first)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_COUNT, item_run.run_count)
        return entry
    }

    fn lower_type_callable(&self, ast_id: Int) -> Int {
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        let parts: Vec[Int] = self.ast_kids_in(ast_id, CAT_TYPE_FIRST, CAT_TYPE_LAST)
        let total: Int = parts.len()
        var lowered: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index + 1 < total {
            lowered.push(self.lower_type(self.at(parts, index)))
            index = index + 1
        }
        let ret: Int = self.lower_type(self.at(parts, total - 1))
        parts.free()
        let arg_run: Run = self.append_run(lowered)
        let entry: Int = self.entry(ARENA_TYPE, TYPE_CALLABLE, start, end)
        self.set_slot(ARENA_TYPE, entry, TYPE_INNER, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ELEMENT, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_KIND, LEN_NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_LEN_VALUE, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_PATH, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_FIRST, arg_run.run_first)
        self.set_slot(ARENA_TYPE, entry, TYPE_ARG_COUNT, arg_run.run_count)
        self.set_slot(ARENA_TYPE, entry, TYPE_RET, ret)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_FIRST, NONE)
        self.set_slot(ARENA_TYPE, entry, TYPE_ITEM_COUNT, 0)
        return entry
    }

    // ---- blocks and statements ---------------------------------------

    fn lower_block(var self, ast_id: Int) -> Int {
        if ast_id < 0 {
            return NONE
        }
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        let stmts: Vec[Int] = self.ast_kids_in(ast_id, CAT_STMT_FIRST, CAT_STMT_LAST)
        var stmt_ids: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < stmts.len() {
            stmt_ids.push(self.lower_stmt(self.at(stmts, index)))
            index = index + 1
        }
        stmts.free()
        let tail: Int = self.lower_expr(self.ast_first_expr(ast_id))
        let stmt_run: Run = self.append_run(stmt_ids)
        let entry: Int = self.entry(ARENA_BLOCK, 0, start, end)
        self.set_slot(ARENA_BLOCK, entry, BLOCK_STMT_FIRST, stmt_run.run_first)
        self.set_slot(ARENA_BLOCK, entry, BLOCK_STMT_COUNT, stmt_run.run_count)
        self.set_slot(ARENA_BLOCK, entry, BLOCK_TAIL, tail)
        return entry
    }

    fn lower_stmt(var self, ast_id: Int) -> Int {
        if ast_id < 0 {
            return NONE
        }
        let kind: Int = self.ast_kind(ast_id)
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        if kind == K_STMT_LET {
            let pattern: Int = self.lower_pattern(self.ast_first_pattern(ast_id))
            let ty: Int = self.lower_type(self.ast_first_type(ast_id))
            let value: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let entry: Int = self.entry(ARENA_STMT, STMT_LET, start, end)
            self.fill_stmt(entry, pattern, ty, value, NONE, NONE, NONE, NONE)
            if self.ast_has_flag(ast_id, ast_flag_mutable()) {
                self.add_flag(ARENA_STMT, entry, hir_flag_mutable())
            }
            return entry
        }
        if kind == K_STMT_RETURN {
            let value: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let entry: Int = self.entry(ARENA_STMT, STMT_RETURN, start, end)
            self.fill_stmt(entry, NONE, NONE, value, NONE, NONE, NONE, NONE)
            return entry
        }
        if kind == K_STMT_DEFER {
            let value: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let entry: Int = self.entry(ARENA_STMT, STMT_DEFER, start, end)
            self.fill_stmt(entry, NONE, NONE, value, NONE, NONE, NONE, NONE)
            return entry
        }
        if kind == K_STMT_BREAK {
            let entry: Int = self.entry(ARENA_STMT, STMT_BREAK, start, end)
            self.fill_stmt(entry, NONE, NONE, NONE, NONE, NONE, NONE, NONE)
            return entry
        }
        if kind == K_STMT_CONTINUE {
            let entry: Int = self.entry(ARENA_STMT, STMT_CONTINUE, start, end)
            self.fill_stmt(entry, NONE, NONE, NONE, NONE, NONE, NONE, NONE)
            return entry
        }
        if kind == K_STMT_WHILE {
            let condition: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let body: Int = self.lower_block(self.ast_first_block(ast_id))
            let entry: Int = self.entry(ARENA_STMT, STMT_WHILE, start, end)
            self.fill_stmt(entry, NONE, NONE, NONE, condition, body, NONE, NONE)
            return entry
        }
        if kind == K_STMT_LOOP {
            let body: Int = self.lower_block(self.ast_first_block(ast_id))
            let entry: Int = self.entry(ARENA_STMT, STMT_LOOP, start, end)
            self.fill_stmt(entry, NONE, NONE, NONE, NONE, body, NONE, NONE)
            return entry
        }
        if kind == K_STMT_FOR {
            let pattern: Int = self.lower_pattern(self.ast_first_pattern(ast_id))
            let iterable: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let body: Int = self.lower_block(self.ast_first_block(ast_id))
            let entry: Int = self.entry(ARENA_STMT, STMT_FOR, start, end)
            self.fill_stmt(entry, pattern, NONE, NONE, NONE, body, iterable, NONE)
            if self.ast_has_flag(ast_id, ast_flag_for_await()) {
                self.add_flag(ARENA_STMT, entry, hir_flag_for_await())
            }
            return entry
        }
        if kind == K_STMT_EXPR {
            let expr: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let entry: Int = self.entry(ARENA_STMT, STMT_KIND_EXPR, start, end)
            self.fill_stmt(entry, NONE, NONE, NONE, NONE, NONE, NONE, expr)
            if self.ast_has_flag(ast_id, ast_flag_terminated()) {
                self.add_flag(ARENA_STMT, entry, hir_flag_terminated())
            }
            return entry
        }
        return NONE
    }

    fn fill_stmt(&self, entry: Int, pattern: Int, ty: Int, value: Int, condition: Int, body: Int, iterable: Int, expr: Int) -> Int {
        self.set_slot(ARENA_STMT, entry, STMT_PATTERN, pattern)
        self.set_slot(ARENA_STMT, entry, STMT_TY, ty)
        self.set_slot(ARENA_STMT, entry, STMT_VALUE, value)
        self.set_slot(ARENA_STMT, entry, STMT_CONDITION, condition)
        self.set_slot(ARENA_STMT, entry, STMT_BODY, body)
        self.set_slot(ARENA_STMT, entry, STMT_ITERABLE, iterable)
        self.set_slot(ARENA_STMT, entry, STMT_EXPR, expr)
        self.set_slot(ARENA_STMT, entry, STMT_AUX0, NONE)
        self.set_slot(ARENA_STMT, entry, STMT_AUX1, NONE)
        return entry
    }

    // ---- patterns -----------------------------------------------------

    fn lower_pattern(var self, ast_id: Int) -> Int {
        if ast_id < 0 {
            return NONE
        }
        let kind: Int = self.ast_kind(ast_id)
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        if kind == K_PAT_NAME {
            return self.lower_binding(ast_id, start, end)
        }
        if kind == K_PAT_OR {
            self.record_diag(DIAG_OR_TOP_LEVEL, start, end)
            let total: Int = self.ast_count_in(ast_id, CAT_PAT_FIRST, CAT_PAT_LAST)
            if total == 0 {
                return self.lower_wildcard(start, end)
            }
            return self.lower_pattern(self.ast_first_in(ast_id, CAT_PAT_FIRST, CAT_PAT_LAST))
        }
        if kind == K_PAT_RANGE {
            self.record_diag(DIAG_RANGE_TOP_LEVEL, start, end)
            let binding_ast: Int = self.ast_first_in(ast_id, CAT_PAT_FIRST, CAT_PAT_LAST)
            if binding_ast < 0 {
                return self.lower_wildcard(start, end)
            }
            return self.lower_pattern(binding_ast)
        }
        if kind == K_PAT_WILDCARD {
            return self.lower_wildcard(start, end)
        }
        if kind == K_PAT_TUPLE {
            return self.lower_pattern_tuple(ast_id, PAT_TUPLE, start, end)
        }
        if kind == K_PAT_ARRAY {
            return self.lower_pattern_tuple(ast_id, PAT_ARRAY, start, end)
        }
        if kind == K_PAT_PATH {
            return self.lower_pattern_path(ast_id, start, end)
        }
        if kind == K_PAT_TUPLE_STRUCT {
            return self.lower_pattern_tuple_struct(ast_id, start, end)
        }
        if kind == K_PAT_STRUCT {
            return self.lower_pattern_struct(ast_id, start, end)
        }
        if kind == K_PAT_INTEGER {
            return self.lower_pattern_text(ast_id, PAT_INTEGER, start, end)
        }
        if kind == K_PAT_STRING {
            return self.lower_pattern_text(ast_id, PAT_STRING, start, end)
        }
        if kind == K_PAT_NONE {
            let entry: Int = self.entry(ARENA_PATTERN, PAT_NONE, start, end)
            self.fill_pattern(entry, NONE, NONE, empty_run(), NONE, empty_run(), NONE)
            return entry
        }
        if kind == K_PAT_BOOL {
            let entry: Int = self.entry(ARENA_PATTERN, PAT_BOOL, start, end)
            self.fill_pattern(entry, NONE, NONE, empty_run(), NONE, empty_run(), NONE)
            if self.ast_has_flag(ast_id, ast_flag_bool_value()) {
                self.add_flag(ARENA_PATTERN, entry, hir_flag_bool_value())
            }
            return entry
        }
        return self.lower_wildcard(start, end)
    }

    fn fill_pattern(&self, entry: Int, local: Int, path: Int, items: Run, text: Int, fields: Run, detail: Int) -> Int {
        self.set_slot(ARENA_PATTERN, entry, PATTERN_LOCAL, local)
        self.set_slot(ARENA_PATTERN, entry, PATTERN_PATH, path)
        self.set_slot(ARENA_PATTERN, entry, PATTERN_ITEM_FIRST, items.run_first)
        self.set_slot(ARENA_PATTERN, entry, PATTERN_ITEM_COUNT, items.run_count)
        self.set_slot(ARENA_PATTERN, entry, PATTERN_TEXT, text)
        self.set_slot(ARENA_PATTERN, entry, PATTERN_FIELD_FIRST, fields.run_first)
        self.set_slot(ARENA_PATTERN, entry, PATTERN_FIELD_COUNT, fields.run_count)
        self.set_slot(ARENA_PATTERN, entry, PATTERN_DETAIL, detail)
        self.set_slot(ARENA_PATTERN, entry, PATTERN_AUX0, NONE)
        return entry
    }

    fn lower_wildcard(&self, start: Int, end: Int) -> Int {
        let entry: Int = self.entry(ARENA_PATTERN, PAT_WILDCARD, start, end)
        self.fill_pattern(entry, NONE, NONE, empty_run(), NONE, empty_run(), NONE)
        return entry
    }

    /// A `PatternName` (or shorthand field) binding: the local entry is created
    /// before the pattern entry, exactly like the reference lowerer.
    fn lower_binding(&self, ast_id: Int, start: Int, end: Int) -> Int {
        let name: Int = self.intern_name(ast_id)
        let local: Int = self.entry(ARENA_LOCAL, 0, start, end)
        self.set_slot(ARENA_LOCAL, local, LOCAL_NAME, name)
        self.set_slot(ARENA_LOCAL, local, LOCAL_TY, NONE)
        self.set_slot(ARENA_LOCAL, local, LOCAL_DECL_OFFSET, NONE)
        self.set_slot(ARENA_LOCAL, local, LOCAL_AUX0, NONE)
        let entry: Int = self.entry(ARENA_PATTERN, PAT_BINDING, start, end)
        self.fill_pattern(entry, local, NONE, empty_run(), NONE, empty_run(), NONE)
        return entry
    }

    /// A synthetic binding local for a name that the AST stores as text (range
    /// pattern start, shorthand struct field).
    fn lower_named_binding(&self, name: Int, start: Int, end: Int) -> Int {
        let local: Int = self.entry(ARENA_LOCAL, 0, start, end)
        self.set_slot(ARENA_LOCAL, local, LOCAL_NAME, name)
        self.set_slot(ARENA_LOCAL, local, LOCAL_TY, NONE)
        self.set_slot(ARENA_LOCAL, local, LOCAL_DECL_OFFSET, NONE)
        self.set_slot(ARENA_LOCAL, local, LOCAL_AUX0, NONE)
        let entry: Int = self.entry(ARENA_PATTERN, PAT_BINDING, start, end)
        self.fill_pattern(entry, local, NONE, empty_run(), NONE, empty_run(), NONE)
        return entry
    }

    fn lower_pattern_tuple(var self, ast_id: Int, hir_kind: Int, start: Int, end: Int) -> Int {
        let items: Vec[Int] = self.ast_kids_in(ast_id, CAT_PAT_FIRST, CAT_PAT_LAST)
        var lowered: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < items.len() {
            lowered.push(self.lower_pattern(self.at(items, index)))
            index = index + 1
        }
        items.free()
        let item_run: Run = self.append_run(lowered)
        let entry: Int = self.entry(ARENA_PATTERN, hir_kind, start, end)
        self.fill_pattern(entry, NONE, NONE, item_run, NONE, empty_run(), NONE)
        return entry
    }

    fn lower_pattern_path(&self, ast_id: Int, start: Int, end: Int) -> Int {
        var path: Int = self.ast_first_path(ast_id)
        if path < 0 {
            // The AST stores bare paths as the pattern node itself in the
            // current slice; the id stays a valid AST path handle for the
            // resolver either way.
            path = ast_id
        }
        let entry: Int = self.entry(ARENA_PATTERN, PAT_PATH, start, end)
        self.fill_pattern(entry, NONE, path, empty_run(), NONE, empty_run(), NONE)
        return entry
    }

    fn lower_pattern_tuple_struct(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let path: Int = self.ast_first_path(ast_id)
        let items: Vec[Int] = self.ast_kids_in(ast_id, CAT_PAT_FIRST, CAT_PAT_LAST)
        var lowered: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < items.len() {
            lowered.push(self.lower_pattern(self.at(items, index)))
            index = index + 1
        }
        items.free()
        let item_run: Run = self.append_run(lowered)
        let entry: Int = self.entry(ARENA_PATTERN, PAT_TUPLE_STRUCT, start, end)
        self.fill_pattern(entry, NONE, path, item_run, NONE, empty_run(), NONE)
        return entry
    }

    fn lower_pattern_struct(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let path: Int = self.ast_first_path(ast_id)
        let field_ids: Vec[Int] = self.ast_kids_in(ast_id, K_PAT_FIELD, K_PAT_FIELD)
        let total: Int = field_ids.len()
        var meta: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            let field_ast: Int = self.at(field_ids, index)
            let field_start: Int = self.ast_start(field_ast)
            let field_end: Int = self.ast_end(field_ast)
            let name: Int = self.intern_name(field_ast)
            let name_start: Int = self.ast_name_start(field_ast, field_start)
            let name_end: Int = self.ast_name_end(field_ast, field_end)
            let sub_ast: Int = self.ast_first_in(field_ast, CAT_PAT_FIRST, CAT_PAT_LAST)
            var sub: Int = NONE
            var flags: Int = 0
            if sub_ast < 0 {
                sub = self.lower_named_binding(name, name_start, name_end)
                flags = hir_flag_shorthand()
            } else {
                sub = self.lower_pattern(sub_ast)
            }
            meta.push(name)
            meta.push(name_start)
            meta.push(name_end)
            meta.push(sub)
            meta.push(flags)
            index = index + 1
        }
        field_ids.free()
        var first_base: Int = NONE
        index = 0
        while index < total {
            let base: Int = self.inline_new(W_PATFIELD)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_PATFIELD
            self.set_inline(base, PATFIELD_NAME, self.at(meta, offset + PATFIELD_NAME))
            self.set_inline(base, PATFIELD_NAME_START, self.at(meta, offset + PATFIELD_NAME_START))
            self.set_inline(base, PATFIELD_NAME_END, self.at(meta, offset + PATFIELD_NAME_END))
            self.set_inline(base, PATFIELD_PATTERN, self.at(meta, offset + PATFIELD_PATTERN))
            self.set_inline(base, PATFIELD_FLAGS, self.at(meta, offset + PATFIELD_FLAGS))
            index = index + 1
        }
        meta.free()
        let field_run: Run = Run { run_first: first_base, run_count: total }
        let entry: Int = self.entry(ARENA_PATTERN, PAT_STRUCT, start, end)
        self.fill_pattern(entry, NONE, path, empty_run(), NONE, field_run, NONE)
        if self.ast_has_flag(ast_id, ast_flag_rest()) {
            self.add_flag(ARENA_PATTERN, entry, hir_flag_has_rest())
        }
        return entry
    }

    fn lower_pattern_text(&self, ast_id: Int, hir_kind: Int, start: Int, end: Int) -> Int {
        let text: Int = self.intern(self.ast_text(ast_id))
        let entry: Int = self.entry(ARENA_PATTERN, hir_kind, start, end)
        self.fill_pattern(entry, NONE, NONE, empty_run(), text, empty_run(), NONE)
        return entry
    }

    // ---- expressions --------------------------------------------------

    fn lower_expr(var self, ast_id: Int) -> Int {
        if ast_id < 0 {
            return NONE
        }
        let kind: Int = self.ast_kind(ast_id)
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        if kind == K_EXPR_NAME {
            let entry: Int = self.entry(ARENA_EXPR, EXPR_NAME, start, end)
            self.fill_expr(entry, self.intern_name(ast_id), NONE, NONE, NONE, empty_run(), NONE, NONE, NONE, NONE, empty_run(), empty_run())
            return entry
        }
        if kind == K_EXPR_INTEGER {
            let entry: Int = self.entry(ARENA_EXPR, EXPR_INTEGER, start, end)
            self.fill_expr(entry, NONE, self.intern(self.ast_text(ast_id)), NONE, NONE, empty_run(), NONE, NONE, NONE, NONE, empty_run(), empty_run())
            return entry
        }
        if kind == K_EXPR_STRING {
            let entry: Int = self.entry(ARENA_EXPR, EXPR_STRING, start, end)
            self.fill_expr(entry, NONE, self.intern(self.ast_text(ast_id)), NONE, NONE, empty_run(), NONE, NONE, NONE, NONE, empty_run(), empty_run())
            if self.ast_has_flag(ast_id, ast_flag_format_string()) {
                self.add_flag(ARENA_EXPR, entry, hir_flag_format_string())
            }
            return entry
        }
        if kind == K_EXPR_BOOL {
            let entry: Int = self.entry(ARENA_EXPR, EXPR_BOOL, start, end)
            self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, NONE, NONE, NONE, empty_run(), empty_run())
            if self.ast_has_flag(ast_id, ast_flag_bool_value()) {
                self.add_flag(ARENA_EXPR, entry, hir_flag_bool_value())
            }
            return entry
        }
        if kind == K_EXPR_NONE {
            let entry: Int = self.entry(ARENA_EXPR, EXPR_NONE, start, end)
            self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, NONE, NONE, NONE, empty_run(), empty_run())
            return entry
        }
        if kind == K_EXPR_TUPLE {
            return self.lower_expr_list(ast_id, EXPR_TUPLE, start, end)
        }
        if kind == K_EXPR_ARRAY {
            return self.lower_expr_list(ast_id, EXPR_ARRAY, start, end)
        }
        if kind == K_EXPR_REPEAT_ARRAY {
            return self.lower_repeat_array(ast_id, start, end)
        }
        if kind == K_EXPR_BLOCK {
            return self.lower_expr_block(ast_id, EXPR_BLOCK, start, end)
        }
        if kind == K_EXPR_UNSAFE {
            return self.lower_expr_block(ast_id, EXPR_UNSAFE, start, end)
        }
        if kind == K_EXPR_SCOPE {
            return self.lower_expr_block(ast_id, EXPR_SCOPE, start, end)
        }
        if kind == K_EXPR_GO {
            let operand: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let entry: Int = self.entry(ARENA_EXPR, EXPR_GO, start, end)
            self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, operand, NONE, NONE, empty_run(), empty_run())
            return entry
        }
        if kind == K_EXPR_IF {
            return self.lower_if(ast_id, start, end)
        }
        if kind == K_EXPR_MATCH {
            return self.lower_match(ast_id, start, end)
        }
        if kind == K_EXPR_CLOSURE {
            return self.lower_closure(ast_id, start, end)
        }
        if kind == K_EXPR_CALL {
            return self.lower_call(ast_id, start, end)
        }
        if kind == K_EXPR_MEMBER {
            let object: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let name: Int = self.intern_name(ast_id)
            let name_start: Int = self.ast_name_start(ast_id, start)
            let name_end: Int = self.ast_name_end(ast_id, end)
            let entry: Int = self.entry(ARENA_EXPR, EXPR_MEMBER, start, end)
            self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, object, NONE, NONE, empty_run(), empty_run())
            self.set_slot(ARENA_EXPR, entry, EXPR_S_FIELD, name)
            self.set_slot(ARENA_EXPR, entry, EXPR_S_FIELD_START, name_start)
            self.set_slot(ARENA_EXPR, entry, EXPR_S_FIELD_END, name_end)
            return entry
        }
        if kind == K_EXPR_BRACKET {
            return self.lower_bracket(ast_id, start, end)
        }
        if kind == K_EXPR_STRUCT_LITERAL {
            return self.lower_struct_literal(ast_id, start, end)
        }
        if kind == K_EXPR_BINARY {
            return self.lower_binary(ast_id, start, end)
        }
        if kind == K_EXPR_UNARY {
            let operand: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let entry: Int = self.entry(ARENA_EXPR, EXPR_UNARY, start, end)
            self.fill_expr(entry, NONE, NONE, NONE, self.ast_detail(ast_id), empty_run(), NONE, operand, NONE, NONE, empty_run(), empty_run())
            return entry
        }
        if kind == K_EXPR_QUESTION {
            let operand: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let entry: Int = self.entry(ARENA_EXPR, EXPR_QUESTION, start, end)
            self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, operand, NONE, NONE, empty_run(), empty_run())
            return entry
        }
        if kind == K_EXPR_CAST {
            let operand: Int = self.lower_expr(self.ast_first_expr(ast_id))
            let ty: Int = self.lower_type(self.ast_first_type(ast_id))
            let entry: Int = self.entry(ARENA_EXPR, EXPR_CAST, start, end)
            self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, operand, ty, NONE, empty_run(), empty_run())
            return entry
        }
        if kind == K_EXPR_SIZE_OF {
            let ty: Int = self.lower_type(self.ast_first_type(ast_id))
            let entry: Int = self.entry(ARENA_EXPR, EXPR_SIZE_OF, start, end)
            self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, NONE, ty, NONE, empty_run(), empty_run())
            if self.ast_has_flag(ast_id, ast_flag_is_align()) {
                self.add_flag(ARENA_EXPR, entry, hir_flag_is_align())
            }
            return entry
        }
        return NONE
    }

    fn fill_expr(&self, entry: Int, name: Int, text: Int, detail: Int, op: Int, list: Run, block: Int, left: Int, ty: Int, path: Int, args: Run, fields: Run) -> Int {
        self.set_slot(ARENA_EXPR, entry, EXPR_S_NAME, name)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_TEXT, text)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_DETAIL, detail)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_OP, op)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_PATH, path)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LIST_FIRST, list.run_first)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LIST_COUNT, list.run_count)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_BLOCK, block)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEFT, left)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_TY, ty)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_FIELD, NONE)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_FIELD_START, NONE)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_FIELD_END, NONE)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEN_KIND, LEN_NONE)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEN_VALUE, NONE)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEN_START, NONE)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEN_END, NONE)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_ARG_FIRST, args.run_first)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_ARG_COUNT, args.run_count)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_ARM_FIRST, NONE)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_ARM_COUNT, 0)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_FIELD_FIRST, fields.run_first)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_FIELD_COUNT, fields.run_count)
        return entry
    }

    fn lower_expr_list(var self, ast_id: Int, hir_kind: Int, start: Int, end: Int) -> Int {
        let items: Vec[Int] = self.ast_kids_in(ast_id, CAT_EXPR_FIRST, CAT_EXPR_LAST)
        var lowered: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < items.len() {
            lowered.push(self.lower_expr(self.at(items, index)))
            index = index + 1
        }
        items.free()
        let list_run: Run = self.append_run(lowered)
        let entry: Int = self.entry(ARENA_EXPR, hir_kind, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, list_run, NONE, NONE, NONE, NONE, empty_run(), empty_run())
        return entry
    }

    fn lower_repeat_array(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let value: Int = self.lower_expr(self.ast_first_expr(ast_id))
        let len_text: String = self.ast_text(ast_id)
        var len_kind: Int = LEN_NONE
        var len_value: Int = NONE
        let len_start: Int = self.ast_name_start(ast_id, start)
        let len_end: Int = self.ast_name_end(ast_id, end)
        let digits: Int = self.parse_digits(len_text)
        if digits >= 0 {
            len_kind = LEN_KNOWN
            len_value = digits
        } else {
            let again: String = self.ast_text(ast_id)
            if len(again) > 0 {
                let name_id: Int = self.intern(again)
                let const_value: Int = self.const_value(name_id)
                if const_value >= 0 {
                    len_kind = LEN_KNOWN
                    len_value = const_value
                } else {
                    len_kind = LEN_GENERIC
                    len_value = name_id
                }
            } else {
                free_string(again)
            }
        }
        let entry: Int = self.entry(ARENA_EXPR, EXPR_REPEAT_ARRAY, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, value, NONE, NONE, empty_run(), empty_run())
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEN_KIND, len_kind)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEN_VALUE, len_value)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEN_START, len_start)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_LEN_END, len_end)
        return entry
    }

    fn lower_expr_block(var self, ast_id: Int, hir_kind: Int, start: Int, end: Int) -> Int {
        let block: Int = self.lower_block(self.ast_first_block(ast_id))
        let entry: Int = self.entry(ARENA_EXPR, hir_kind, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), block, NONE, NONE, NONE, empty_run(), empty_run())
        return entry
    }

    fn lower_if(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let condition: Int = self.lower_expr(self.ast_first_expr(ast_id))
        let then_block: Int = self.lower_block(self.ast_first_block(ast_id))
        let else_block_ast: Int = self.ast_nth_in(ast_id, K_BLOCK, K_BLOCK, 1)
        let else_ast: Int = self.ast_nth_in(ast_id, CAT_EXPR_FIRST, CAT_EXPR_LAST, 1)
        var else_branch: Int = NONE
        if else_block_ast >= 0 {
            else_branch = self.lower_block(else_block_ast)
        } else {
            else_branch = self.lower_expr(else_ast)
        }
        var else_run: Run = empty_run()
        if else_branch >= 0 {
            var ids: Vec[Int] = Vec.new(0)
            ids.push(else_branch)
            else_run = self.append_run(ids)
        }
        let entry: Int = self.entry(ARENA_EXPR, EXPR_IF, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, else_run, then_block, condition, NONE, NONE, empty_run(), empty_run())
        return entry
    }

    /// `ExprMatch` 的 HIR entry id 必须在 value 与所有 arm 之后分配：HIR dump 按
    /// AST 顺序打印记录，id 由 arena 分配顺序决定（oracle 的 alloc_expr 也在整个
    /// match 表达式 lowering 完之后才调用）。169 的 oracle 因此给出 value=0、
    /// arm bodies=1..7、match=8；不要把 `entry` 提前到 `lower_arms` 之前。
    fn lower_match(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let value: Int = self.lower_expr(self.ast_first_expr(ast_id))
        let arms: Run = self.lower_arms(ast_id)
        let entry: Int = self.entry(ARENA_EXPR, EXPR_MATCH, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, value, NONE, NONE, empty_run(), empty_run())
        self.set_slot(ARENA_EXPR, entry, EXPR_S_ARM_FIRST, arms.run_first)
        self.set_slot(ARENA_EXPR, entry, EXPR_S_ARM_COUNT, arms.run_count)
        return entry
    }

    /// Flattens top-level or-pattern alternatives and allocates the arm record
    /// run contiguously (width `W_ARM`), as the HIR contract requires.
    ///
    /// 一个 AST MatchArm 可能因顶层 or-pattern 拆成多个 HIR MatchArm（`1 | 2 =>`
    /// 拆成两个）。参考实现为每个拆出的 arm 独立 lowering 一份 guard/body，
    /// 因此每个 arm 的 body 都有各自的 expr id；这里不能复用同一份 lowering。
    fn lower_arms(var self, match_ast: Int) -> Run {
        let arm_ids: Vec[Int] = self.ast_kids_in(match_ast, K_MATCH_ARM, K_MATCH_ARM)
        let total: Int = arm_ids.len()
        if total == 0 {
            arm_ids.free()
            return empty_run()
        }
        var meta: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            let arm_ast: Int = self.at(arm_ids, index)
            let pattern_ast: Int = self.ast_first_pattern(arm_ast)
            // Arms carry 0/1/2 expression children: the body is the last one, and
            // only an arm with two expressions (or a block body plus a guard, or
            // `expr if guard => body`) has a guard. Treating the single body
            // expression as a guard left every guardless arm with a bogus
            // `.guard` subtree and an empty body.
            let expr_total: Int = self.ast_count_in(arm_ast, CAT_EXPR_FIRST, CAT_EXPR_LAST)
            let block_ast: Int = self.ast_first_block(arm_ast)
            var guard_ast: Int = NONE
            var body_ast: Int = NONE
            if expr_total >= 2 {
                guard_ast = self.ast_nth_in(arm_ast, CAT_EXPR_FIRST, CAT_EXPR_LAST, 0)
                body_ast = self.ast_nth_in(arm_ast, CAT_EXPR_FIRST, CAT_EXPR_LAST, 1)
            } else if block_ast >= 0 {
                if expr_total == 1 {
                    guard_ast = self.ast_nth_in(arm_ast, CAT_EXPR_FIRST, CAT_EXPR_LAST, 0)
                }
                body_ast = block_ast
            } else {
                body_ast = self.ast_nth_in(arm_ast, CAT_EXPR_FIRST, CAT_EXPR_LAST, 0)
            }
            var alternatives: Vec[Int] = Vec.new(0)
            alternatives = self.flatten_or(pattern_ast, alternatives)
            let alt_total: Int = alternatives.len()
            if alt_total == 0 {
                let guard: Int = self.lower_expr(guard_ast)
                let body: Int = self.lower_arm_body(body_ast)
                let wildcard: Int = self.lower_wildcard(self.ast_start(arm_ast), self.ast_end(arm_ast))
                meta.push(wildcard)
                meta.push(guard)
                meta.push(body)
            } else {
                self.check_or_bindings(alternatives, arm_ast)
                var alt_index: Int = 0
                while alt_index < alt_total {
                    // Rust 参考实现 lower_match_arm 对每个 or-pattern 备选把同一
                    // MatchArm 交给 lower_single_match_arm，即**每个拆出的 arm 各自
                    // lowering 一份 guard/body**（各自分配新的 expr id），再 lowering
                    // 该备选的 pattern。qlf 曾只 lowering 一次并共享 id（169 的
                    // arm.0.body/arm.1.body 都是 id=1，oracle 为 1/2）。顺序也须与参考
                    // 一致：guard → body → pattern（pattern 里的绑定 local 因此分配在
                    // body 之后，但 local 与 expr 分属不同 arena，不影响 expr id）。
                    let alt_guard: Int = self.lower_expr(guard_ast)
                    let alt_body: Int = self.lower_arm_body(body_ast)
                    let alternative: Int = self.at(alternatives, alt_index)
                    if self.ast_kind(alternative) == K_PAT_RANGE {
                        // 区间模式不能直接当 PAT_BINDING：参考实现把它改写成
                        // 「绑定 + 比较守卫」，pattern/guard 都是合成节点，且合成
                        // 表达式在 body 之后分配（170 的 oracle：body=1，然后是
                        // Name/Int/Binary 2..8）。
                        let parts: RangeArm = self.lower_range_arm(alternative, alt_guard, alt_body)
                        meta.push(parts.range_pattern)
                        meta.push(parts.range_guard)
                        meta.push(parts.range_body)
                    } else {
                        let pattern: Int = self.lower_pattern(alternative)
                        meta.push(pattern)
                        meta.push(alt_guard)
                        meta.push(alt_body)
                    }
                    alt_index = alt_index + 1
                }
            }
            alternatives.free()
            index = index + 1
        }
        arm_ids.free()
        let arm_total: Int = meta.len() / W_ARM
        var first_base: Int = NONE
        index = 0
        while index < arm_total {
            let base: Int = self.inline_new(W_ARM)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_ARM
            self.set_inline(base, ARM_PATTERN, self.at(meta, offset + ARM_PATTERN))
            self.set_inline(base, ARM_GUARD, self.at(meta, offset + ARM_GUARD))
            self.set_inline(base, ARM_BODY, self.at(meta, offset + ARM_BODY))
            index = index + 1
        }
        meta.free()
        return Run { run_first: first_base, run_count: arm_total }
    }

    /// Match arm bodies are expressions or blocks; blocks are lowered as an
    /// `ExprBlock` when the arm body is written as one.
    fn lower_arm_body(var self, body_ast: Int) -> Int {
        if body_ast < 0 {
            return NONE
        }
        if self.ast_kind(body_ast) == K_BLOCK {
            let start: Int = self.ast_start(body_ast)
            let end: Int = self.ast_end(body_ast)
            return self.lower_expr_block(body_ast, EXPR_BLOCK, start, end)
        }
        return self.lower_expr(body_ast)
    }

    fn flatten_or(&self, pattern_ast: Int, out: Vec[Int]) -> Vec[Int] {
        var acc: Vec[Int] = out
        if pattern_ast < 0 {
            return acc
        }
        if self.ast_kind(pattern_ast) != K_PAT_OR {
            acc.push(pattern_ast)
            return acc
        }
        let total: Int = self.ast_child_count(pattern_ast)
        var index: Int = 0
        while index < total {
            let child: Int = self.ast_child(pattern_ast, index)
            if self.ast_kind(child) == K_PAT_OR {
                acc = self.flatten_or(child, acc)
            } else {
                acc.push(child)
            }
            index = index + 1
        }
        return acc
    }

    /// Or-pattern alternatives must bind the same names; record the mismatch
    /// diagnostic at the match-arm span (the reference compares the ordered
    /// binding-name lists).
    fn check_or_bindings(var self, alternatives: Vec[Int], arm_ast: Int) -> Int {
        let total: Int = alternatives.len()
        if total < 2 {
            return 0
        }
        var expected: Vec[Int] = Vec.new(0)
        expected = self.collect_binding_names(self.at(alternatives, 0), expected)
        var index: Int = 1
        while index < total {
            var actual: Vec[Int] = Vec.new(0)
            actual = self.collect_binding_names(self.at(alternatives, index), actual)
            if !self.same_ids(expected, actual) {
                self.record_diag(DIAG_OR_BINDING_MISMATCH, self.ast_start(arm_ast), self.ast_end(arm_ast))
            }
            actual.free()
            index = index + 1
        }
        expected.free()
        return 0
    }

    fn same_ids(&self, left: Vec[Int], right: Vec[Int]) -> Bool {
        if left.len() != right.len() {
            return false
        }
        var index: Int = 0
        while index < left.len() {
            if self.at(left, index) != self.at(right, index) {
                return false
            }
            index = index + 1
        }
        return true
    }

    fn collect_binding_names(&self, pattern_ast: Int, out: Vec[Int]) -> Vec[Int] {
        var acc: Vec[Int] = out
        if pattern_ast < 0 {
            return acc
        }
        let kind: Int = self.ast_kind(pattern_ast)
        if kind == K_PAT_NAME {
            acc.push(self.intern_name(pattern_ast))
            return acc
        }
        if kind == K_PAT_TUPLE {
            acc = self.collect_children_patterns(pattern_ast, acc)
            return acc
        }
        if kind == K_PAT_ARRAY {
            acc = self.collect_children_patterns(pattern_ast, acc)
            return acc
        }
        if kind == K_PAT_TUPLE_STRUCT {
            acc = self.collect_children_patterns(pattern_ast, acc)
            return acc
        }
        if kind == K_PAT_OR {
            acc = self.collect_children_patterns(pattern_ast, acc)
            return acc
        }
        if kind == K_PAT_STRUCT {
            let fields: Vec[Int] = self.ast_kids_in(pattern_ast, K_PAT_FIELD, K_PAT_FIELD)
            var index: Int = 0
            while index < fields.len() {
                let field_ast: Int = self.at(fields, index)
                let sub: Int = self.ast_first_in(field_ast, CAT_PAT_FIRST, CAT_PAT_LAST)
                if sub < 0 {
                    acc.push(self.intern_name(field_ast))
                } else {
                    acc = self.collect_binding_names(sub, acc)
                }
                index = index + 1
            }
            fields.free()
            return acc
        }
        return acc
    }

    fn collect_children_patterns(&self, pattern_ast: Int, out: Vec[Int]) -> Vec[Int] {
        var acc: Vec[Int] = out
        let children: Vec[Int] = self.ast_kids_in(pattern_ast, CAT_PAT_FIRST, CAT_PAT_LAST)
        var index: Int = 0
        while index < children.len() {
            acc = self.collect_binding_names(self.at(children, index), acc)
            index = index + 1
        }
        children.free()
        return acc
    }

    fn lower_closure(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let params: Vec[Int] = self.ast_kids_in(ast_id, K_CLOSURE_PARAM, K_CLOSURE_PARAM)
        var locals: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < params.len() {
            let param: Int = self.at(params, index)
            let param_start: Int = self.ast_name_start(param, self.ast_start(param))
            let param_end: Int = self.ast_name_end(param, self.ast_end(param))
            let name: Int = self.intern_name(param)
            let ty: Int = self.lower_type(self.ast_first_type(param))
            let local: Int = self.entry(ARENA_LOCAL, 0, param_start, param_end)
            self.set_slot(ARENA_LOCAL, local, LOCAL_NAME, name)
            self.set_slot(ARENA_LOCAL, local, LOCAL_TY, ty)
            self.set_slot(ARENA_LOCAL, local, LOCAL_DECL_OFFSET, NONE)
            self.set_slot(ARENA_LOCAL, local, LOCAL_AUX0, NONE)
            locals.push(local)
            index = index + 1
        }
        params.free()
        let body: Int = self.lower_expr(self.ast_first_expr(ast_id))
        let local_run: Run = self.append_run(locals)
        let entry: Int = self.entry(ARENA_EXPR, EXPR_CLOSURE, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, local_run, NONE, body, NONE, NONE, empty_run(), empty_run())
        if self.ast_has_flag(ast_id, ast_flag_move_closure()) {
            self.add_flag(ARENA_EXPR, entry, hir_flag_move_closure())
        }
        return entry
    }

    fn lower_call(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let callee: Int = self.lower_expr(self.ast_first_expr(ast_id))
        let arg_ids: Vec[Int] = self.ast_kids_in(ast_id, CAT_CALL_ARG_FIRST, CAT_CALL_ARG_LAST)
        let total: Int = arg_ids.len()
        var meta: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            let arg_ast: Int = self.at(arg_ids, index)
            let arg_start: Int = self.ast_start(arg_ast)
            let arg_end: Int = self.ast_end(arg_ast)
            let value: Int = self.lower_expr(self.ast_first_expr(arg_ast))
            if self.ast_kind(arg_ast) == K_CALL_ARG_NAMED {
                meta.push(CALL_ARG_NAMED)
                meta.push(self.intern_name(arg_ast))
                meta.push(self.ast_name_start(arg_ast, arg_start))
                meta.push(self.ast_name_end(arg_ast, arg_end))
                meta.push(value)
            } else {
                meta.push(CALL_ARG_POSITIONAL)
                meta.push(NONE)
                meta.push(NONE)
                meta.push(NONE)
                meta.push(value)
            }
            index = index + 1
        }
        arg_ids.free()
        var first_base: Int = NONE
        index = 0
        while index < total {
            let base: Int = self.inline_new(W_CALL_ARG)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_CALL_ARG
            self.set_inline(base, CALL_ARG_KIND, self.at(meta, offset + CALL_ARG_KIND))
            self.set_inline(base, CALL_ARG_NAME, self.at(meta, offset + CALL_ARG_NAME))
            self.set_inline(base, CALL_ARG_NAME_START, self.at(meta, offset + CALL_ARG_NAME_START))
            self.set_inline(base, CALL_ARG_NAME_END, self.at(meta, offset + CALL_ARG_NAME_END))
            self.set_inline(base, CALL_ARG_VALUE, self.at(meta, offset + CALL_ARG_VALUE))
            index = index + 1
        }
        meta.free()
        let arg_run: Run = Run { run_first: first_base, run_count: total }
        let entry: Int = self.entry(ARENA_EXPR, EXPR_CALL, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, callee, NONE, NONE, arg_run, empty_run())
        return entry
    }

    fn lower_bracket(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let target_ast: Int = self.ast_nth_in(ast_id, CAT_EXPR_FIRST, CAT_EXPR_LAST, 0)
        let target: Int = self.lower_expr(target_ast)
        let items: Vec[Int] = self.ast_kids_in(ast_id, CAT_EXPR_FIRST, CAT_EXPR_LAST)
        var lowered: Vec[Int] = Vec.new(0)
        var index: Int = 1
        while index < items.len() {
            lowered.push(self.lower_expr(self.at(items, index)))
            index = index + 1
        }
        items.free()
        let item_run: Run = self.append_run(lowered)
        let entry: Int = self.entry(ARENA_EXPR, EXPR_BRACKET, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, item_run, NONE, target, NONE, NONE, empty_run(), empty_run())
        return entry
    }

    fn lower_struct_literal(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let path: Int = self.ast_first_path(ast_id)
        let field_ids: Vec[Int] = self.ast_kids_in(ast_id, K_STRUCT_FIELD, K_STRUCT_FIELD)
        let total: Int = field_ids.len()
        var meta: Vec[Int] = Vec.new(0)
        var index: Int = 0
        while index < total {
            let field_ast: Int = self.at(field_ids, index)
            let field_start: Int = self.ast_start(field_ast)
            let field_end: Int = self.ast_end(field_ast)
            let name: Int = self.intern_name(field_ast)
            let name_start: Int = self.ast_name_start(field_ast, field_start)
            let name_end: Int = self.ast_name_end(field_ast, field_end)
            let value_ast: Int = self.ast_first_expr(field_ast)
            var value: Int = NONE
            var flags: Int = 0
            if value_ast < 0 {
                value = self.lower_synth_name(name, name_start, name_end)
                flags = hir_flag_shorthand()
            } else {
                value = self.lower_expr(value_ast)
            }
            meta.push(name)
            meta.push(name_start)
            meta.push(name_end)
            meta.push(value)
            meta.push(flags)
            index = index + 1
        }
        field_ids.free()
        var first_base: Int = NONE
        index = 0
        while index < total {
            let base: Int = self.inline_new(W_LITFIELD)
            if index == 0 {
                first_base = base
            }
            let offset: Int = index * W_LITFIELD
            self.set_inline(base, LITFIELD_NAME, self.at(meta, offset + LITFIELD_NAME))
            self.set_inline(base, LITFIELD_NAME_START, self.at(meta, offset + LITFIELD_NAME_START))
            self.set_inline(base, LITFIELD_NAME_END, self.at(meta, offset + LITFIELD_NAME_END))
            self.set_inline(base, LITFIELD_VALUE, self.at(meta, offset + LITFIELD_VALUE))
            self.set_inline(base, LITFIELD_FLAGS, self.at(meta, offset + LITFIELD_FLAGS))
            index = index + 1
        }
        meta.free()
        let field_run: Run = Run { run_first: first_base, run_count: total }
        let entry: Int = self.entry(ARENA_EXPR, EXPR_STRUCT_LITERAL, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, NONE, empty_run(), NONE, NONE, NONE, path, empty_run(), field_run)
        return entry
    }

    /// Synthesized `Name` expression for a shorthand struct-literal field.
    fn lower_synth_name(&self, name: Int, start: Int, end: Int) -> Int {
        let entry: Int = self.entry(ARENA_EXPR, EXPR_NAME, start, end)
        self.fill_expr(entry, name, NONE, NONE, NONE, empty_run(), NONE, NONE, NONE, NONE, empty_run(), empty_run())
        return entry
    }

    /// The bound text of one range-pattern side, interned; `NONE` when that side
    /// is unbounded. The AST stores the start bound in the node name slot and the
    /// end bound in its text slot (`10..` / `..10` leave one slot empty).
    fn intern_range_bound(&self, ast_id: Int, use_name: Bool) -> Int {
        if use_name {
            return self.intern(arena_node_name(self.low_arena, ast_id))
        }
        return self.intern(arena_node_text(self.low_arena, ast_id))
    }

    /// `__range_<span.start>`: the reference lowerer names a synthesized range
    /// binding after the range pattern's span start byte offset.
    fn range_binding_name(&self, start: Int) -> Int {
        var builder: Line = line_new()
        let wrote_prefix: Int = builder.text("__range_")
        let wrote_index: Int = builder.number(start)
        let text: String = builder.finish()
        return self.intern(text)
    }

    /// Rewrites one range-pattern arm into the reference shape: a binding arm
    /// whose guard is `name >= lo && name < hi` (half-open; a side appears only
    /// when the AST recorded it), with the arm's own guard appended to the `&&`
    /// chain. The synthesized `Name`/`Integer`/`Binary` nodes take the range
    /// pattern's span, and the arm body is lowered before them (its expr id
    /// precedes the guard's synthesized ids, as the oracle expects).
    fn lower_range_arm(var self, ast_id: Int, guard: Int, body: Int) -> RangeArm {
        let start: Int = self.ast_start(ast_id)
        let end: Int = self.ast_end(ast_id)
        let name: Int = self.range_binding_name(start)
        let pattern: Int = self.lower_named_binding(name, start, end)
        let start_bound: Int = self.intern_range_bound(ast_id, true)
        let end_bound: Int = self.intern_range_bound(ast_id, false)
        var condition: Int = NONE
        if start_bound >= 0 {
            condition = self.lower_range_bound(name, BIN_OP_GT_EQ, start_bound, start, end)
        }
        if end_bound >= 0 {
            let check: Int = self.lower_range_bound(name, BIN_OP_LT, end_bound, start, end)
            if condition >= 0 {
                condition = self.lower_synth_binary(condition, BIN_OP_AND_AND, check, start, end)
            } else {
                condition = check
            }
        }
        var arm_guard: Int = condition
        if guard >= 0 {
            arm_guard = self.lower_synth_binary(condition, BIN_OP_AND_AND, guard, start, end)
        }
        return RangeArm { range_pattern: pattern, range_guard: arm_guard, range_body: body }
    }

    /// `name <op> bound` for one side of a synthesized range guard.
    fn lower_range_bound(&self, name: Int, op: Int, bound: Int, start: Int, end: Int) -> Int {
        let left: Int = self.lower_synth_name(name, start, end)
        let right: Int = self.lower_synth_integer(bound, start, end)
        return self.lower_synth_binary(left, op, right, start, end)
    }

    /// Synthesized `Integer` expression for an already-interned literal text.
    fn lower_synth_integer(&self, text: Int, start: Int, end: Int) -> Int {
        let entry: Int = self.entry(ARENA_EXPR, EXPR_INTEGER, start, end)
        self.fill_expr(entry, NONE, text, NONE, NONE, empty_run(), NONE, NONE, NONE, NONE, empty_run(), empty_run())
        return entry
    }

    /// Synthesized `Binary` expression over already-lowered operands.
    fn lower_synth_binary(&self, left: Int, op: Int, right: Int, start: Int, end: Int) -> Int {
        var right_run: Run = empty_run()
        if right >= 0 {
            var ids: Vec[Int] = Vec.new(0)
            ids.push(right)
            right_run = self.append_run(ids)
        }
        let entry: Int = self.entry(ARENA_EXPR, EXPR_BINARY, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, op, right_run, NONE, left, NONE, NONE, empty_run(), empty_run())
        return entry
    }

    fn lower_binary(var self, ast_id: Int, start: Int, end: Int) -> Int {
        let left: Int = self.lower_expr(self.ast_nth_in(ast_id, CAT_EXPR_FIRST, CAT_EXPR_LAST, 0))
        let right: Int = self.lower_expr(self.ast_nth_in(ast_id, CAT_EXPR_FIRST, CAT_EXPR_LAST, 1))
        var right_run: Run = empty_run()
        if right >= 0 {
            var ids: Vec[Int] = Vec.new(0)
            ids.push(right)
            right_run = self.append_run(ids)
        }
        let entry: Int = self.entry(ARENA_EXPR, EXPR_BINARY, start, end)
        self.fill_expr(entry, NONE, NONE, NONE, self.ast_detail(ast_id), right_run, NONE, left, NONE, NONE, empty_run(), empty_run())
        return entry
    }
}

/// Lowers a successfully parsed module into a fresh HIR module.
///
/// Returns `none` when the parser did not succeed or when the HIR module could
/// not be built (the partially built module is released before returning).
pub fn lower_module(parser: *mut U8) -> *mut U8 {
    let empty: *mut U8 = none
    if !parser_ok(parser) {
        return empty
    }
    let arena: *mut U8 = parser_arena(parser)
    let hir: *mut U8 = hir_module_new()
    if hir == empty {
        return empty
    }
    var unit: Lower = Lower.make(hir, arena)
    let code: Int = unit.run(parser)
    unit.cleanup()
    if code != 0 {
        hir_module_free(hir)
        return empty
    }
    return hir
}
