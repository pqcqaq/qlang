# Executable Examples

The regression test `executable_examples_build_and_run` builds each of these 70 files with
`ql build --emit exe`, runs the binary, and asserts the recorded exit code.

| File | Covers | Exit |
| --- | --- | --- |
| `01_sync_minimal.ql` | free functions, arithmetic, compare, `if` | `42` |
| `02_sync_data_shapes.ql` | structs, tuples, arrays, nested projections, dynamic array writes | `32` |
| `03_sync_extern_c_export.ql` | top-level `extern "c" pub fn` plus `main` | `42` |
| `04_sync_static_item_values.ql` | static item values | `5` |
| `05_sync_named_call_arguments.ql` | named call arguments | `47` |
| `06_sync_import_alias_named_call_arguments.ql` | import alias named call arguments | `49` |
| `07_sync_for_fixed_array.ql` | for fixed array | `42` |
| `08_sync_for_tuple.ql` | for tuple | `42` |
| `09_sync_for_projected_fixed_shape.ql` | for projected fixed shape | `42` |
| `10_sync_for_const_static_fixed_shape.ql` | for const static fixed shape | `42` |
| `11_sync_match_scrutinee_self_guard.ql` | match scrutinee self guard | `42` |
| `12_sync_match_scrutinee_bool_comparison_guard.ql` | match scrutinee bool comparison guard | `42` |
| `13_sync_match_partial_dynamic_guard.ql` | match partial dynamic guard | `42` |
| `14_sync_match_partial_integer_dynamic_guard.ql` | match partial integer dynamic guard, with the catch-all arm that exhaustiveness checking requires | `42` |
| `15_sync_match_guard_binding_projection_roots.ql` | match guard binding projection roots | `42` |
| `16_sync_match_binding_catch_all_aggregate_scrutinees.ql` | match binding catch all aggregate scrutinees | `42` |
| `17_sync_match_guard_runtime_index_item_roots.ql` | match guard runtime index item roots | `42` |
| `18_sync_match_guard_direct_calls.ql` | match guard direct calls | `42` |
| `19_sync_match_guard_call_projection_roots.ql` | match guard call projection roots | `42` |
| `20_sync_match_guard_aggregate_call_args.ql` | match guard aggregate call args | `42` |
| `21_sync_match_guard_inline_aggregate_call_args.ql` | match guard inline aggregate call args | `42` |
| `22_sync_match_guard_inline_projection_roots.ql` | match guard inline projection roots | `42` |
| `23_sync_match_guard_item_backed_inline_combos.ql` | match guard item backed inline combos | `42` |
| `24_sync_match_guard_call_backed_combos.ql` | match guard call backed combos | `42` |
| `25_sync_match_guard_call_root_nested_runtime_projection.ql` | match guard call root nested runtime projection | `42` |
| `26_sync_match_guard_nested_call_root_inline_combos.ql` | match guard nested call root inline combos | `42` |
| `27_sync_match_guard_item_backed_nested_call_root_combos.ql` | match guard item backed nested call root combos | `42` |
| `28_sync_match_guard_call_backed_nested_call_root_combos.ql` | match guard call backed nested call root combos | `42` |
| `29_sync_match_guard_alias_backed_nested_call_root_combos.ql` | match guard alias backed nested call root combos | `42` |
| `30_sync_match_guard_binding_backed_nested_call_root_combos.ql` | match guard binding backed nested call root combos | `42` |
| `31_sync_match_guard_projection_backed_nested_call_root_combos.ql` | match guard projection backed nested call root combos | `42` |
| `32_sync_for_call_root_fixed_shapes.ql` | for call root fixed shapes | `42` |
| `33_sync_import_alias_call_root_fixed_shapes.ql` | import alias call root fixed shapes | `42` |
| `34_sync_nested_call_root_fixed_shapes.ql` | nested call root fixed shapes | `42` |
| `35_sync_import_alias_nested_call_root_fixed_shapes.ql` | import alias nested call root fixed shapes | `42` |
| `36_sync_inline_projected_fixed_shapes.ql` | inline projected fixed shapes | `42` |
| `37_sync_import_alias_inline_projected_fixed_shapes.ql` | import alias inline projected fixed shapes | `42` |
| `38_sync_inline_projected_fixed_shapes_without_parens.ql` | inline projected fixed shapes without parens | `42` |
| `39_sync_unparenthesized_inline_projected_control_flow_heads.ql` | unparenthesized inline projected control flow heads | `42` |
| `40_sync_unsafe_function_bodies.ql` | unsafe function bodies | `5` |
| `41_sync_assignment_expressions.ql` | assignment expressions | `38` |
| `42_sync_dynamic_array_assignments.ql` | dynamic array assignments | `18` |
| `43_sync_tuple_assignment_expressions.ql` | tuple assignment expressions | `19` |
| `44_sync_projected_root_dynamic_array_assignments.ql` | projected root dynamic array assignments | `8` |
| `45_sync_projected_root_tuple_assignment_expressions.ql` | projected root tuple assignment expressions | `19` |
| `46_sync_projected_root_assignment_expressions.ql` | projected root assignment expressions | `13` |
| `47_sync_dynamic_assignment_expressions.ql` | dynamic assignment expressions | `38` |
| `48_sync_nested_projected_dynamic_assignment_expressions.ql` | nested projected dynamic assignment expressions | `16` |
| `49_sync_nested_projected_tuple_assignment_expressions.ql` | nested projected tuple assignment expressions | `20` |
| `50_sync_nested_projected_assignment_expressions.ql` | nested projected assignment expressions | `14` |
| `51_sync_call_root_nested_projected_assignment_expressions.ql` | call root nested projected assignment expressions | `14` |
| `52_sync_import_alias_call_root_nested_projected_assignment_expressions.ql` | import alias call root nested projected assignment expressions | `14` |
| `53_sync_inline_nested_projected_assignment_expressions.ql` | inline nested projected assignment expressions | `14` |
| `54_sync_call_root_nested_projected_dynamic_assignment_expressions.ql` | call root nested projected dynamic assignment expressions | `12` |
| `55_sync_import_alias_call_root_nested_projected_dynamic_assignment_expressions.ql` | import alias call root nested projected dynamic assignment expressions | `12` |
| `56_sync_inline_nested_projected_dynamic_assignment_expressions.ql` | inline nested projected dynamic assignment expressions | `12` |
| `57_sync_call_root_nested_projected_tuple_assignment_expressions.ql` | call root nested projected tuple assignment expressions | `20` |
| `58_sync_import_alias_call_root_nested_projected_tuple_assignment_expressions.ql` | import alias call root nested projected tuple assignment expressions | `20` |
| `59_sync_inline_nested_projected_tuple_assignment_expressions.ql` | inline nested projected tuple assignment expressions | `20` |
| `60_sync_const_backed_tuple_assignment_expressions.ql` | const backed tuple assignment expressions | `20` |
| `61_sync_integer_literal_radix_normalization.ql` | integer literal radix normalization in match patterns | `42` |
| `62_sync_bitwise_and_shift_expressions.ql` | bitwise and shift operators on Int | `24` |
| `63_sync_integer_cast_and_narrow_literals.ql` | `as` integer casts and narrow integer literals | `7` |
| `64_sync_raw_pointer_address_and_deref.ql` | `&x` / `*p` raw pointer round trip through `*mut` and `*const` parameters | `66` |
| `65_sync_raw_pointer_none_null_values.ql` | `none` null raw pointer values and raw pointer `==` / `!=` `none` | `42` |
| `66_sync_raw_pointer_write_through_and_arithmetic.ql` | `*p = v` write through raw pointers, `*mut` address identity, element-scaled `p + n` / `p - n` offsets, pointer difference, and ordered pointer comparisons | `42` |
| `67_sync_raw_pointer_binding_address_identity.ql` | `&binding` names the binding slot itself, so later writes to the binding are visible through the pointer and writes through the pointer are visible on the binding | `42` |
| `68_sync_function_overload_dispatch.ql` | function overloading by parameter type and count, concrete before generic | `0` |
| `69_sync_growable_vec_with_heap_allocation.ql` | a growable `Vec[T]` over `realloc` and `free`, with element scaled pointer offsets, growth on push, and a heap release | `142` |
| `70_sync_raw_pointer_retype_and_address_casts.ql` | `p as *mut T` retypes the pointee, `p as Int` exposes the address, and `p + 1` steps by the element size | `42` |

Async program-surface examples live in `ramdon_tests/async_program_surface_examples/`.

Build one example:

```powershell
cargo run -p ql-cli -- build ramdon_tests/executable_examples/01_sync_minimal.ql --emit exe
```

Build all examples in the directory (requires `fd`):

```powershell
fd -e ql . ramdon_tests/executable_examples | sort | % { cargo run -p ql-cli -- build $_ --emit exe }
```

Run the targeted executable regressions:

```powershell
cargo test -p ql-cli executable_examples_build_and_run
cargo test -p ql-cli async_program_surface_examples_build_and_run
```
