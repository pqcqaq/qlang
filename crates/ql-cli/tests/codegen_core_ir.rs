mod support;

use support::codegen::{PassCase, run_pass_case, run_pass_case_with_env};
use support::workspace_root;

struct CoreIrCase {
    name: &'static str,
    source_relative: &'static str,
    expected_relative: &'static str,
    context: &'static str,
}

#[test]
fn core_ir_codegen_cases_match() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for case in core_ir_cases() {
        let pass_case = PassCase {
            name: case.name,
            source_relative: case.source_relative,
            emit: "llvm-ir",
            expected_relative: case.expected_relative,
            mock_compiler: false,
            mock_archiver: false,
            archiver_style: None,
            header_surface: None,
            expected_header_relative: None,
        };

        if let Err(message) = run_pass_case(&workspace_root, &pass_case) {
            failures.push(format!("{}:\n\n{}", case.context, message));
        }
    }

    assert!(
        failures.is_empty(),
        "core LLVM IR codegen regressions:\n\n{}",
        failures.join("\n\n")
    );
}

/// The backend's own output for a generic free function, with the CLI's
/// source-copy pass switched off: one concrete body per instantiation and
/// no `__ql_bridge_local_` symbol anywhere.
#[test]
fn generic_free_function_instantiations_emit_one_body_per_instantiation() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "generic_free_function_instantiations_llvm_ir",
        source_relative: "fixtures/codegen/pass/generic_free_function_instantiations.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/generic_free_function_instantiations.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    let result = run_pass_case_with_env(
        &workspace_root,
        &case,
        &[("QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION", "off")],
    );
    if let Err(message) = result {
        panic!("generic free function instantiations LLVM IR regression:\n\n{message}");
    }
}

/// A call inside a generic body is pinned down by the enclosing instantiation:
/// `inner(wrapped)` with `wrapped: Wrap[T]`, a generic method body calling
/// `identity(self.value)`, and a generic free function whose body calls a
/// generic `impl` method all lower once per concrete enclosing instantiation,
/// with no `__ql_bridge_local_` symbol anywhere.
#[test]
fn deferred_generic_instantiations_emit_one_body_per_enclosing_instantiation() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for (source_relative, expected_relative) in [
        (
            "fixtures/codegen/pass/nested_deferred_instantiation.ql",
            "tests/codegen/pass/nested_deferred_instantiation.ll",
        ),
        (
            "fixtures/codegen/pass/generic_impl_method_body_instantiation.ql",
            "tests/codegen/pass/generic_impl_method_body_instantiation.ll",
        ),
        (
            "fixtures/codegen/pass/generic_function_calls_impl_method.ql",
            "tests/codegen/pass/generic_function_calls_impl_method.ll",
        ),
    ] {
        let case = PassCase {
            name: "deferred_generic_instantiation_llvm_ir",
            source_relative,
            emit: "llvm-ir",
            expected_relative,
            mock_compiler: false,
            mock_archiver: false,
            archiver_style: None,
            header_surface: None,
            expected_header_relative: None,
        };
        let result = run_pass_case_with_env(
            &workspace_root,
            &case,
            &[("QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION", "off")],
        );
        if let Err(message) = result {
            failures.push(format!("{source_relative}:\n\n{message}"));
        }
    }

    assert!(
        failures.is_empty(),
        "deferred generic instantiation LLVM IR regressions:\n\n{}",
        failures.join("\n\n")
    );
}

/// Length-generic arrays monomorphize per length on the instantiation path:
/// `[T; N]` at `N = 3` and `N = 4` must produce two bodies with distinct
/// symbols (`_len3` / `_len4`) and `[3 x i64]` / `[4 x i64]` ABI types, and a
/// generic body that delegates to another length-generic function must reuse
/// the enclosing instantiation's length instead of falling back to the CLI's
/// textual specialization (`__ql_bridge_local_` must not appear).
#[test]
fn generic_array_length_instantiations_emit_one_body_per_length() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "generic_array_length_llvm_ir",
        source_relative: "fixtures/codegen/pass/generic_array_length.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/generic_array_length.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    let result = run_pass_case_with_env(
        &workspace_root,
        &case,
        &[("QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION", "off")],
    );
    if let Err(message) = result {
        panic!("generic array length LLVM IR regression:\n\n{message}");
    }
}

fn core_ir_cases() -> &'static [CoreIrCase] {
    &[
        CoreIrCase {
            name: "type_alias_dispatch_llvm_ir",
            source_relative: "fixtures/codegen/pass/type_alias_dispatch.ql",
            expected_relative: "tests/codegen/pass/type_alias_dispatch.ll",
            context: "transparent type alias dispatch LLVM IR regression",
        },
        CoreIrCase {
            name: "qualified_struct_literal_llvm_ir",
            source_relative: "fixtures/codegen/pass/qualified_struct_literal.ql",
            expected_relative: "tests/codegen/pass/qualified_struct_literal.ll",
            context: "package-qualified struct literal LLVM IR regression",
        },
        CoreIrCase {
            name: "minimal_build_llvm_ir",
            source_relative: "fixtures/codegen/pass/minimal_build.ql",
            expected_relative: "tests/codegen/pass/minimal_build.ll",
            context: "minimal build LLVM IR regression",
        },
        CoreIrCase {
            name: "extern_c_build_llvm_ir",
            source_relative: "fixtures/codegen/pass/extern_c_build.ql",
            expected_relative: "tests/codegen/pass/extern_c_build.ll",
            context: "extern C build LLVM IR regression",
        },
        CoreIrCase {
            name: "extern_c_export_llvm_ir",
            source_relative: "fixtures/codegen/pass/extern_c_export.ql",
            expected_relative: "tests/codegen/pass/extern_c_export.ll",
            context: "extern C export LLVM IR regression",
        },
        CoreIrCase {
            name: "projection_reads_llvm_ir",
            source_relative: "fixtures/codegen/pass/projection_reads.ql",
            expected_relative: "tests/codegen/pass/projection_reads.ll",
            context: "projection read LLVM IR regression",
        },
        CoreIrCase {
            name: "nested_projection_reads_llvm_ir",
            source_relative: "fixtures/codegen/pass/nested_projection_reads.ql",
            expected_relative: "tests/codegen/pass/nested_projection_reads.ll",
            context: "nested projection read LLVM IR regression",
        },
        CoreIrCase {
            name: "empty_array_expected_llvm_ir",
            source_relative: "fixtures/codegen/pass/empty_array_expected.ql",
            expected_relative: "tests/codegen/pass/empty_array_expected.ll",
            context: "empty array expected LLVM IR regression",
        },
        CoreIrCase {
            name: "for_array_llvm_ir",
            source_relative: "fixtures/codegen/pass/for_array.ql",
            expected_relative: "tests/codegen/pass/for_array.ll",
            context: "for-array LLVM IR regression",
        },
        CoreIrCase {
            name: "array_index_bounds_check_llvm_ir",
            source_relative: "fixtures/codegen/pass/array_index_bounds_check.ql",
            expected_relative: "tests/codegen/pass/array_index_bounds_check.ll",
            context: "runtime array index bounds check: `icmp ult` plus `llvm.trap` before every unchecked projection, and plain `inbounds` projections for literal indices and for-array iteration",
        },
        CoreIrCase {
            name: "string_index_bounds_check_llvm_ir",
            source_relative: "fixtures/codegen/pass/string_index_bounds_check.ql",
            expected_relative: "tests/codegen/pass/string_index_bounds_check.ll",
            context: "runtime string index bounds check: every byte projection loads the runtime length, checks it with `icmp ult`, and traps through `llvm.trap`; a `for` byte loop keeps its `inbounds` body load",
        },
        CoreIrCase {
            name: "string_index_and_iteration_llvm_ir",
            source_relative: "fixtures/codegen/pass/string_index_and_iteration.ql",
            expected_relative: "tests/codegen/pass/string_index_and_iteration.ll",
            context: "string indexing and `for` over `String` LLVM IR regression",
        },
        CoreIrCase {
            name: "string_concat_llvm_ir",
            source_relative: "fixtures/codegen/pass/string_concat.ql",
            expected_relative: "tests/codegen/pass/string_concat.ll",
            context: "M4.1 `String + String`: one `Rvalue::StringConcat` lowers to `malloc` + `memcpy` + `{ ptr, i64 }` assembly, with `malloc(1)` for the empty result and a null-block fallback",
        },
        CoreIrCase {
            name: "string_iteration_in_main_llvm_ir",
            source_relative: "fixtures/codegen/pass/string_iteration_in_main.ql",
            expected_relative: "tests/codegen/pass/string_iteration_in_main.ll",
            context: "`for` over a place-rooted `String`: the length `load` sits in the loop header block, after the binding is stored, instead of the entry block",
        },
        CoreIrCase {
            name: "integer_literal_radix_normalization_llvm_ir",
            source_relative: "fixtures/codegen/pass/integer_literal_radix_normalization.ql",
            expected_relative: "tests/codegen/pass/integer_literal_radix_normalization.ll",
            context: "integer literal radix normalization LLVM IR regression",
        },
        CoreIrCase {
            name: "bitwise_operators_llvm_ir",
            source_relative: "fixtures/codegen/pass/bitwise_operators.ql",
            expected_relative: "tests/codegen/pass/bitwise_operators.ll",
            context: "bitwise and shift operator LLVM IR regression",
        },
        CoreIrCase {
            name: "narrow_const_initializer_width_llvm_ir",
            source_relative: "fixtures/codegen/pass/narrow_const_initializer_width.ql",
            expected_relative: "tests/codegen/pass/narrow_const_initializer_width.ll",
            context: "a narrow constant's initializer is truncated to the declared width before it is stored",
        },
        CoreIrCase {
            name: "bitwise_unsigned_widths_llvm_ir",
            source_relative: "fixtures/codegen/pass/bitwise_unsigned_widths.ql",
            expected_relative: "tests/codegen/pass/bitwise_unsigned_widths.ll",
            context: "bitwise operators on unsigned and narrow integer types pin `lshr` against `ashr`",
        },
        CoreIrCase {
            name: "integer_cast_operators_llvm_ir",
            source_relative: "fixtures/codegen/pass/integer_cast_operators.ql",
            expected_relative: "tests/codegen/pass/integer_cast_operators.ll",
            context: "integer cast and narrow literal LLVM IR regression",
        },
        CoreIrCase {
            name: "raw_pointers_llvm_ir",
            source_relative: "fixtures/codegen/pass/raw_pointers.ql",
            expected_relative: "tests/codegen/pass/raw_pointers.ll",
            context: "raw pointer address-of, dereference, and `none` LLVM IR regression",
        },
        CoreIrCase {
            name: "vec_grow_container_llvm_ir",
            source_relative: "fixtures/codegen/pass/vec_grow_container.ql",
            expected_relative: "tests/codegen/pass/vec_grow_container.ll",
            context: "growable vector container LLVM IR regression",
        },
        CoreIrCase {
            name: "main_with_arguments_llvm_ir",
            source_relative: "fixtures/codegen/pass/main_with_arguments.ql",
            expected_relative: "tests/codegen/pass/main_with_arguments.ll",
            context: "argc/argv entry wrapper LLVM IR regression",
        },
        CoreIrCase {
            name: "pointer_casts_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_casts.ql",
            expected_relative: "tests/codegen/pass/pointer_casts.ll",
            context: "raw pointer retyping, pointer to integer casts, and element offsets LLVM IR regression",
        },
        CoreIrCase {
            name: "pointer_equality_and_const_none_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_equality_and_const_none.ql",
            expected_relative: "tests/codegen/pass/pointer_equality_and_const_none.ll",
            context: "raw pointer equality across constness and `none` const initializers LLVM IR regression",
        },
        CoreIrCase {
            name: "pointer_address_of_in_loop_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_address_of_in_loop.ql",
            expected_relative: "tests/codegen/pass/pointer_address_of_in_loop.ll",
            context: "raw pointer address-of inside loop bodies keeps every alloca in the entry block",
        },
        CoreIrCase {
            name: "pointer_address_of_field_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_address_of_field.ql",
            expected_relative: "tests/codegen/pass/pointer_address_of_field.ll",
            context: "`&holder.field`, `&values[index]`, and nested `&outer.inner.value` borrow the projected storage through a `getelementptr` rather than copying the pointee LLVM IR regression",
        },
        CoreIrCase {
            name: "pointer_write_through_and_arithmetic_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_write_through_and_arithmetic.ql",
            expected_relative: "tests/codegen/pass/pointer_write_through_and_arithmetic.ll",
            context: "raw pointer write through, element-scaled offsets, pointer difference, and ordered comparisons LLVM IR regression",
        },
        CoreIrCase {
            name: "raw_pointer_heap_allocation_llvm_ir",
            source_relative: "fixtures/codegen/pass/raw_pointer_heap_allocation.ql",
            expected_relative: "tests/codegen/pass/raw_pointer_heap_allocation.ll",
            context: "C-ABI `malloc`/`free` declarations with heap allocation, write through a retyped raw pointer, read back, and release LLVM IR regression",
        },
        CoreIrCase {
            name: "drop_glue_llvm_ir",
            source_relative: "fixtures/codegen/pass/drop_glue.ql",
            expected_relative: "tests/codegen/pass/drop_glue.ll",
            context: "language-level `Drop` destructor: drop flag alloca, flag init, `br` on the flag, destructor call, and storage_dead ordering LLVM IR regression",
        },
        CoreIrCase {
            name: "drop_glue_array_llvm_ir",
            source_relative: "fixtures/codegen/pass/drop_glue_array.ql",
            expected_relative: "tests/codegen/pass/drop_glue_array.ll",
            context: "array element destructors: index projections into the array local, one destructor call per element in index order",
        },
        CoreIrCase {
            name: "cleanup_string_literal_argument_llvm_ir",
            source_relative: "fixtures/codegen/pass/cleanup_string_literal_argument.ql",
            expected_relative: "tests/codegen/pass/cleanup_string_literal_argument.ll",
            context: "a deferred call argument may be a string literal: the cleanup whitelist covers `ExprKind::String` and the literal is materialized at the scope-exit site",
        },
        CoreIrCase {
            name: "drop_glue_nested_llvm_ir",
            source_relative: "fixtures/codegen/pass/drop_glue_nested.ql",
            expected_relative: "tests/codegen/pass/drop_glue_nested.ll",
            context: "destructor of a wrapper runs before its droppable field is destroyed LLVM IR regression",
        },
        CoreIrCase {
            name: "ref_self_receiver_call_llvm_ir",
            source_relative: "fixtures/codegen/pass/ref_self_receiver_call.ql",
            expected_relative: "tests/codegen/pass/ref_self_receiver_call.ll",
            context: "`&self` receiver passed by address as the first LLVM parameter, callable through a `let` binding, a member projection and a temporary LLVM IR regression",
        },
        CoreIrCase {
            name: "var_self_receiver_write_back_llvm_ir",
            source_relative: "fixtures/codegen/pass/var_self_receiver_write_back.ql",
            expected_relative: "tests/codegen/pass/var_self_receiver_write_back.ll",
            context: "`var self` receiver passed by reference with caller-visible write back through bindings, member projections, and array elements LLVM IR regression",
        },
        CoreIrCase {
            name: "ref_mut_self_receiver_write_back_llvm_ir",
            source_relative: "fixtures/codegen/pass/ref_mut_self_receiver_write_back.ql",
            expected_relative: "tests/codegen/pass/ref_mut_self_receiver_write_back.ll",
            context: "`&mut self` is the `var self` receiver in a reference spelling: its LLVM IR is byte-identical to `var_self_receiver_write_back.ll` except function names and `source_filename`",
        },
        CoreIrCase {
            name: "pair_method_single_instantiation_llvm_ir",
            source_relative: "fixtures/codegen/pass/pair_method_single.ql",
            expected_relative: "tests/codegen/pass/pair_method_single.ll",
            context: "generic `impl[T] Pair[T]` method instantiated at one type: receiver layout, `T`-typed parameter and return, and the `__inst_Int` symbol suffix LLVM IR regression",
        },
        CoreIrCase {
            name: "pair_method_instantiations_llvm_ir",
            source_relative: "fixtures/codegen/pass/pair_method_instantiations.ql",
            expected_relative: "tests/codegen/pass/pair_method_instantiations.ll",
            context: "one generic method lowered once per instantiation: `Pair[Int]` and `Pair[Bool]` get distinct `__inst_` symbols and distinct `{ i64, i64 }` / `{ i1, i1 }` receiver layouts LLVM IR regression",
        },
        CoreIrCase {
            name: "cleanup_method_call_llvm_ir",
            source_relative: "fixtures/codegen/pass/cleanup_method_call.ql",
            expected_relative: "tests/codegen/pass/cleanup_method_call.ll",
            context: "`defer` of a method call lowers to a direct call at scope exit with the receiver as argument zero, alongside a free-function `defer`, in reverse registration order LLVM IR regression",
        },
        CoreIrCase {
            name: "match_nested_enum_payload_llvm_ir",
            source_relative: "fixtures/codegen/pass/match_nested_enum_payload.ql",
            expected_relative: "tests/codegen/pass/match_nested_enum_payload.ll",
            context: "enum `match` on a nested variant pattern compares the outer tag and the payload's tag, so `Outer.Wrap(Inner.Empty)` and `Outer.Wrap(Inner.Full)` are separate arms and `Outer.Wrap(inner)` keeps binding its payload LLVM IR regression",
        },
        CoreIrCase {
            name: "match_struct_destructuring_llvm_ir",
            source_relative: "fixtures/codegen/pass/match_struct_destructuring.ql",
            expected_relative: "tests/codegen/pass/match_struct_destructuring.ll",
            context: "`match` on a struct scrutinee tests each literal field of `Point { x: 0, y }` / `Point { x: 1, y: 2 }` with `extractvalue` + `icmp eq` + `and i1` dispatch blocks and binds the shorthand fields in the arm block LLVM IR regression",
        },
        CoreIrCase {
            name: "question_mark_early_return_llvm_ir",
            source_relative: "fixtures/codegen/pass/question_mark_early_return.ql",
            expected_relative: "tests/codegen/pass/question_mark_early_return.ll",
            context: "`?` on a `Outcome` value carries both edges: `extractvalue` + `icmp eq` on the tag, a success edge storing the payload into the local, and an error edge that rebuilds the error value and runs the frame's `defer` and drop glue before the return block LLVM IR regression",
        },
        CoreIrCase {
            name: "extern_result_question_mark_llvm_ir",
            source_relative: "fixtures/codegen/pass/extern_result_question_mark.ql",
            expected_relative: "tests/codegen/pass/extern_result_question_mark.ll",
            context: "`?` on a `pub extern enum` declaration the dependency bridge copies in, not a locally declared enum: the plan comes from the bridged declaration, so the error edge must still be emitted LLVM IR regression",
        },
        CoreIrCase {
            name: "question_mark_generic_enum_early_return_llvm_ir",
            source_relative: "fixtures/codegen/pass/question_mark_generic_enum_early_return.ql",
            expected_relative: "tests/codegen/pass/question_mark_generic_enum_early_return.ll",
            context: "`?` on a generic enum whose error variant is a unit variant defines the `bb0_question_error` block the tag branch names, and that block skips the payload store while still rebuilding `Maybe.None` and returning it LLVM IR regression",
        },
        CoreIrCase {
            name: "result_void_payload_llvm_ir",
            source_relative: "fixtures/codegen/pass/result_void_payload.ql",
            expected_relative: "tests/codegen/pass/result_void_payload.ll",
            context: "an enum variant whose payload is `Void` (so `Result[Void, Int]` exists) lowers that payload as a zero-sized field spelled `{}` beside a `[0 x i8]` payload storage, so the enum's size and alignment stay tag-only, the `Ok(())` payload store is elided and the `Ok` arm binds a slot-less local LLVM IR regression",
        },
        CoreIrCase {
            name: "never_returning_call_llvm_ir",
            source_relative: "fixtures/codegen/pass/never_returning_call_build.ql",
            expected_relative: "tests/codegen/pass/never_returning_call_build.ll",
            context: "a call whose callee returns `Never` ends its block with `unreachable` after a `call void`: no store into the return slot and no `ret` is emitted after it, so the diverging path never reads a value LLVM IR regression",
        },
        CoreIrCase {
            name: "static_storage_mutation_llvm_ir",
            source_relative: "fixtures/codegen/pass/static_storage_mutation.ql",
            expected_relative: "tests/codegen/pass/static_storage_mutation.ll",
            context: "a scalar `static` is one module-level `internal global` that the loader initializes before `main`, and every read and write of it goes through that global, so an assignment to it is observable LLVM IR regression",
        },
        CoreIrCase {
            name: "match_flow_diverging_arms_llvm_ir",
            source_relative: "fixtures/codegen/pass/match_flow_diverging_arms.ql",
            expected_relative: "tests/codegen/pass/match_flow_diverging_arms.ll",
            context: "a `match` arm that leaves the expression through a call whose callee returns `Never` ends its own arm block with `unreachable` after a `call void`, while the arms that do produce a value still write the arm's temporary and the join block stores it, so the diverging arm costs no store into the match temporary LLVM IR regression",
        },
        CoreIrCase {
            name: "diverging_if_statement_llvm_ir",
            source_relative: "fixtures/codegen/pass/diverging_if_statement.ql",
            expected_relative: "tests/codegen/pass/diverging_if_statement.ll",
            context: "an `if` whose every arm leaves the function never produces a value, so in statement position it allocates no destination temporary and both branches end with `unreachable`, and the same `if` bound by a `let` without an annotation lowers the same way instead of writing an untyped temporary (a `store void void` before) LLVM IR regression",
        },
        CoreIrCase {
            name: "sizeof_builtin_llvm_ir",
            source_relative: "fixtures/codegen/pass/sizeof_builtin.ql",
            expected_relative: "tests/codegen/pass/sizeof_builtin.ll",
            context: "`sizeof`/`alignof` fold to integer literals in the IR: `sizeof(Int)`=8, `sizeof(U8)`=1, `sizeof(Pair)`=16, `sizeof(*mut Int)`=8, `alignof(U16)`=2, `alignof(Pair)`=8, and `sizeof(Pair) * 2` is a constant `mul i64 16, 2`, with no `sizeof` call and no `sizeof` symbol anywhere",
        },
        CoreIrCase {
            name: "aggregate_equality_llvm_ir",
            source_relative: "fixtures/codegen/pass/aggregate_equality.ql",
            expected_relative: "tests/codegen/pass/aggregate_equality.ll",
            context: "`==`/`!=` on a struct, a fixed array, a tuple and an enum compares one component at a time: every field of a struct, every element of an array or tuple and every field of the enum's active variant is read with `extractvalue` (or a `getelementptr` into the payload slot) and folded with `and i1`, an enum also compares the two tags first, a `String` field reuses the `memcmp` helper, and `!=` is one `xor i1 ... , true` over the same comparison LLVM IR regression",
        },
        CoreIrCase {
            name: "operator_protocol_llvm_ir",
            source_relative: "fixtures/codegen/pass/operator_protocol.ql",
            expected_relative: "tests/codegen/pass/operator_protocol.ll",
            context: "M4.2a `Point + Point`: the binary expression lowers to one ordinary method call to `@...op_add` with the receiver as the first argument and the right operand as the only positional argument, both `{ i64, i64 }` by value; no integer `add` and no new `Rvalue` kind appears in the IR",
        },
        CoreIrCase {
            name: "operator_protocol_generic_llvm_ir",
            source_relative: "fixtures/codegen/pass/operator_protocol_generic.ql",
            expected_relative: "tests/codegen/pass/operator_protocol_generic.ll",
            context: "M4.2a generic receiver `extend [T] Pair[T]`: `Pair[Int] + Pair[Int]` calls the single monomorphized `@...op_add__inst_Int`; the block generic is pinned by the receiver's type argument and the return type is the concrete `{ i64, i64 }`, not a generic leftover",
        },
        CoreIrCase {
            name: "callable_env_representation_llvm_ir",
            source_relative: "fixtures/codegen/pass/callable_env_representation.ql",
            expected_relative: "tests/codegen/pass/callable_env_representation.ll",
            context: "P2a callable representation: a `Ty::Callable` value is the `{ ptr, ptr }` aggregate of `code` and `env`; a capturing closure allocates its capture block with `@malloc`, stores the capture at its aligned offset (reusing the `free` of a moved-out `String`), and the call site loads both halves and calls `code(env, args...)`; a named function value and a non-capturing closure share the same aggregate with a `null` env through their env-first thunk; leaving scope frees the env exactly once",
        },
        CoreIrCase {
            name: "callable_c_fn_pointer_boundary_llvm_ir",
            source_relative: "fixtures/codegen/pass/callable_c_fn_pointer_boundary.ql",
            expected_relative: "tests/codegen/pass/callable_c_fn_pointer_boundary.ll",
            context: "P2a.1 C function pointer boundary: a non-capturing callable value that is only known at run time (a parameter) is staged into an internal `{ ptr, ptr }` module slot and forwarded to an `extern \"c\"` callable parameter through an `internal` C-convention trampoline that loads `code`/`env` from the slot, branches to `trap` when `env` is not null, and otherwise calls the env-first thunk with the null env; a compile-time-known named function value keeps the direct `@<thunk>__c_abi` adapter path",
        },
        CoreIrCase {
            name: "match_multi_field_binding_llvm_ir",
            source_relative: "fixtures/codegen/pass/match_multi_field_binding.ql",
            expected_relative: "tests/codegen/pass/match_multi_field_binding.ll",
            context: "a `match` over a struct, tuple or array scrutinee is a single-shape match: a total pattern ends the arm chain, so a `match` whose only arm binds `Point { x, y }` (or three fields, a nested `Segment { head: Point { .. }, tail: Point { .. } }`, or a two-field enum variant) and returns from its body types as `Never` and lowers with no destination temporary, instead of materializing an untyped `_t` local that made codegen report `could not infer LLVM type for MIR local`; every bound field is still projected out of the materialized scrutinee with `extractvalue` and stored into its own slot",
        },
        CoreIrCase {
            name: "p2_stmt_if_tail_temp_llvm_ir",
            source_relative: "fixtures/codegen/pass/p2_stmt_if_tail_temp.ql",
            expected_relative: "tests/codegen/pass/p2_stmt_if_tail_temp.ll",
            context: "P2 statement-position `if` without `else`: the then block's discarded tail value lowers to one destructor call inside the then edge, emitted after the temporary has been materialized and before the edge joins the continuation, followed by the block-local `inner`'s destructor in the same edge; the `Int`-returning control `if` has no destructor call",
        },
        CoreIrCase {
            name: "p2_enum_drop_match_payload_llvm_ir",
            source_relative: "fixtures/codegen/pass/p2_enum_drop_match_payload.ql",
            expected_relative: "tests/codegen/pass/p2_enum_drop_match_payload.ll",
            context: "P2 `match` consuming an enum by value whose `Full` variant owns a payload: the wildcard arm pattern binds nothing, so the matched enum is destroyed exactly once through its per-variant drop glue -- the tag switch selects the `Full` variant, projects that payload out of the enum storage and runs exactly one destructor call, while the `Empty` tag continues without a destructor call; the matched payload is destroyed before the still-live `guard`, whose destructor runs in the function exit block",
        },
        CoreIrCase {
            name: "p2_reassign_drops_old_llvm_ir",
            source_relative: "fixtures/codegen/pass/p2_reassign_drops_old.ql",
            expected_relative: "tests/codegen/pass/p2_reassign_drops_old.ll",
            context: "P2 reassignment of a `var` that still holds an owning value: each assignment after the initializer tests the place's drop flag and calls the old value's destructor, and only then is the fresh value stored into the same place; the value held at the end is destroyed in the exit block, and each tag read sits between the two reassignment drop sites",
        },
        CoreIrCase {
            name: "p2_qmark_cleanup_branch_llvm_ir",
            source_relative: "fixtures/codegen/pass/p2_qmark_cleanup_branch.ql",
            expected_relative: "tests/codegen/pass/p2_qmark_cleanup_branch.ll",
            context: "P2 `?` cleanup branch: the question-error edge of `advance(seed)?` tests and calls `guard`'s destructor, then rebuilds `Outcome.Err(payload)` and returns, while the success edge continues to `Outcome.Ok` and destroys `guard` at scope exit; both edges carry the guard's drop glue exactly once and the error payload is moved into the rebuilt enum without a second drop",
        },
        CoreIrCase {
            name: "readonly_borrow_parameter_llvm_ir",
            source_relative: "fixtures/codegen/pass/readonly_borrow_parameter.ql",
            expected_relative: "tests/codegen/pass/readonly_borrow_parameter.ll",
            context: "P2 `&T` read-only borrow parameters: a `&T` parameter has the `*const T` ABI (a pointer passed by value), `*value` loads the pointee with no `unsafe` block, `&local` and `&projected.field` call-site borrows take the address of the caller's storage, and forwarding a `&T` parameter copies the pointer again",
        },
    ]
}

#[test]
fn pointer_ir_keeps_every_alloca_in_the_entry_block() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for case in core_ir_cases() {
        if !case.context.contains("alloca in the entry block") {
            continue;
        }
        let path = workspace_root.join(case.expected_relative);
        let text = support::read_normalized_file(&path, "generated artifact");
        let mut block = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("define ") || trimmed.starts_with("declare ") {
                block = "signature".to_owned();
                continue;
            }
            if trimmed.ends_with(':') && !trimmed.starts_with(';') {
                block = trimmed.trim_end_matches(':').to_owned();
                continue;
            }
            if trimmed.starts_with("alloca ") || trimmed.contains(" = alloca ") {
                if block != "entry" {
                    failures.push(format!(
                        "{}: `{}` lowered outside the entry block (in `{}`)",
                        case.context, trimmed, block
                    ));
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "alloca placement regressions:\n\n{}",
        failures.join("\n\n")
    );
}
