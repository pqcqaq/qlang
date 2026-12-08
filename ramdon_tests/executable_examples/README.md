# Executable Examples

The regression test `executable_examples_build_and_run` builds each listed file with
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
| `71_sync_raw_pointer_loop_address_of.ql` | `&binding` taken inside the loop names the binding slot itself, so the million writes through the pointer are all visible on the binding | `42` |
| `72_sync_var_self_receiver_write_back.ql` | `var self` receivers write back to the caller's binding through a nested member and an array element, one call each | `42` |
| `73_sync_stdlib_string_operations.ql` | the `std.string` byte helpers (`len`, `is_empty`, `byte_at`, `order`, `index_of`, `concat`, `slice`, `starts_with`) against the `{ ptr, i64 }` `String` ABI | `42` |
| `74_sync_deferred_method_calls.ql` | `defer` of a method call runs at scope exit, defers of methods and free functions interleave in reverse registration order, and a `var self` deferred method writes back to the caller's binding | `42` |
| `75_sync_associated_function_calls.ql` | associated-function calls through the type name (`User.from_id(1)`, `Bag.empty()`), including one taken as a value and called indirectly | `42` |
| `76_sync_recursive_struct_via_pointer.ql` | a recursive `struct Node { next: *mut Node }` chain allocated with `malloc` and released with `free`, walked and summed | `42` |
| `77_sync_destructors_run_at_scope_exit.ql` | language level destructors run at scope exit in reverse declaration order, after the frame's deferred writes | `42` |
| `78_sync_generic_impl_method_instantiations.ql` | generic `impl` methods monomorphized once per instantiation: `Pair[Int]` and `Pair[Bool]` get distinct bodies and receiver layouts | `42` |
| `79_sync_match_struct_destructuring.ql` | `match` on a struct with literal field patterns and shorthand field bindings, including a `_` catch-all arm | `42` |
| `80_sync_moves_and_field_drops_run_once.ql` | a value that changes owner is destroyed exactly once, and an aggregate's own destructor runs before its droppable fields | `42` |
| `81_sync_array_elements_drop_in_index_order.ql` | an array whose element type has a destructor is destroyed once per element, in index order | `42` |
| `82_sync_question_mark_early_return_cleanup.ql` | `?` returns early with its error and runs the same scope exit `return` does, so defers and destructors fire on the error path | `42` |
| `83_sync_result_question_mark_across_packages.ql` | `?` on a `Result` the module does not declare itself: the dependency bridge copies the dependency's `pub extern enum Result[T, E]`, and the propagation is planned from that injected declaration | `42` |
| `84_sync_generic_enum_question_mark_unit_error.ql` | `?` on a generic enum whose error variant carries no payload, so the failure edge has nothing to read out of the operand before rebuilding the variant | `42` |
| `85_sync_never_returning_function.ql` | a function declared `Never` ends its block instead of producing a value, so one branch of `pick` returns and the other diverges without a return slot | `42` |
| `86_sync_console_out_and_in.ql` | the two C functions `std.out` and `std.input` are built on (write and read over the console), exercised without printing | `0` |
| `90_sync_address_of_field_and_element.ql` | `&place.field` and `&place[index]` borrow the storage behind the projection instead of copying, so a write through the pointer is visible through the base | `42` |
| `91_sync_type_alias_transparent.ql` | a transparent `type` alias names its target exactly: field projection, `match` on an aliased enum, struct destructuring through the alias and an aliased generic struct literal all lower | `42` |
| `87_sync_static_drop_counter.ql` | a `static` with a scalar type and a constant initializer owns a module global, so a destructor can count its drops into it (`DROPS = DROPS + self.stamp`) and `main` reads the total | `42` |
| `88_sync_unsigned_and_narrow_bitwise.ql` | `& \| ^ << >> ~` on `UInt`, `U64` and `U8`: the result keeps the operand's type, and `>>` is logical on unsigned values while staying arithmetic on `Int` | `42` |
| `89_sync_narrow_constant_keeps_its_width.ql` | a `const` declared `U8`/`I8` whose initializer casts a wider literal stores at the declared width, so an `Int` local next to it keeps its value | `42` |
| `92_sync_match_flow_diverging_arms.ql` | an `if` branch or `match` arm that always leaves the expression (`return`, a `Never`-returning call) types as the bottom type, so `let value: Int = if flag { return 1 } else { return 2 }` and a `match` with one diverging arm type check, and the destructor of a live value still runs on the diverging path | `42` |
| `93_sync_semicolonless_call_statements.ql` | a `;`-less statement may start with a call or an index, not only with a block-shaped expression; only a bare name still needs its `;` | `42` |
| `94_sync_diverging_if_without_annotation.ql` | an `if` none of whose branches hands control back types as the bottom type `Never` even without a `let` annotation, in both value and statement position | `42` |
| `95_sync_sizeof_builtin.ql` | `sizeof`/`alignof` as compile-time constants: `sizeof(Int)`, `sizeof(U8)`, `sizeof(Pair)`, `sizeof(*mut Int)`, `alignof(U16)`, `alignof(Pair)`, and `sizeof(T)` inside a generic body folding per instantiation | `42` |
| `97_sync_match_nested_enum_payload.ql` | a `match` arm whose payload is itself a variant pattern: `Outer.Wrap(Inner.Empty)` and `Outer.Wrap(Inner.Full)` are separate arms with no `_` arm (exhaustiveness descends into the payload, and the backend compares the outer and the payload tag), while `Outer.Wrap(inner)` still binds the whole payload | `42` |
| `99_sync_string_index_and_iterator.ql` | `String` is indexable: `s[i]` reads one byte as an `Int` in `0..=255` (the index must be an `Int`, a negative literal is a compile-time error, and the upper bound is a runtime length), and `for byte in s` iterates the same bytes; the iterable may be a `String` place, a literal, or a `const`/`static` | `42` |
| `100_sync_string_iteration_in_main.ql` | `for byte in text` over a `let`-bound local of `main`'s body: the loop's length is projected in the loop header, so it is read after the binding is stored (an entry-block read loaded an uninitialized slot and crashed) | `42` |
| `101_sync_string_iteration_over_local_binding.ql` | the same shape inside a called function, where the stale entry-block read did not crash but yielded a length of 0, so the loop never ran and the function silently returned a wrong answer | `42` |
| `105_sync_free_of_non_owned_string_is_refused.ql` | the `free_string` ownership gate: a literal is refused with a non-zero status while the process survives and the literal stays readable, a `malloc`-owned `String` still frees with `0`, and freeing it a second time is refused instead of trapping | `42` |
| `110_length_generics_value_folding.ql` | W2 length generics as values: `return N`, `[value; N]` and `values[N - 1]` fold to concrete integers once a length parameter is instantiated | `345` |
| `111_extend_array_length_methods.ql` | W2 implicit-generic `extend` blocks on arrays: `extend [Int; N]` and `extend [T, N] [T; N]` methods instantiate per receiver length | `79` |
| `114_const_array_length_field.ql` | module-level `const CAP: Int = 4` used as an array length in a struct field/parameter position: HIR folds it to `[Int; 4]`, so the backend no longer rejects the return type | `41` |
| `115_const_array_repeat_length.ql` | module-level `const CAP: Int = 5` used as the length of a repeat array literal (`[1; CAP]`) and of the matching `[Int; CAP]` annotation: both fold to 5 instead of failing the "must be an array length generic" check | `41` |
| `116_loop_body_tail_if_statement.ql` | loop bodies are statement positions: a tail `if/else` with mismatched branch values (`Int` vs `Bool`) no longer poisons the loop with "if branches must produce a consistent type" | `31` |
| `119_sync_method_autodiscovery/` (project) | methods of an imported type: the consumer writes only `use dep.Bag`, then `bag.push(...)`/`bag.len()` resolve to the dependency interface's public methods; built and run through `ql run` because a project layout is required | `16` |
| `121_sync_default_params.ql` | M3 parameter defaults: a free function, a method, an associated function and a struct field default are all filled in at the call site; named arguments may skip a middle defaulted parameter and appear out of order (`tag(4)`, `digits(a: 1, c: 3)`) | `121` |
| `122_sync_trait_bound_static_dispatch.ql` | M2-S1 trait bound dispatch: a method called through an inline bound, a `where` bound, a multi-bound or a forwarded generic bound lowers to the concrete impl method of the instantiated type | `42` |
| `123_sync_trait_bound_default_dispatch.ql` | M2-S1 default methods through a bound: `value.label()` resolves by method name + instantiated receiver type to the CLI forwarder's per-type `extend Type` copy, including the copy's own `self.name()` call | `42` |
| `130_sync_string_concat.ql` | M4.1 `String + String`: literal/variable/parameter/chained/empty concatenation agrees with `String.concat` on bytes and length, the result owns a fresh `malloc` block (address differs from both inputs) and can be `free`d, and both operands stay readable afterwards | `42` |
| `131_sync_string_concat_unicode.ql` | M4.1 `String + String` over UTF-8: concatenation copies bytes (中 = 3, 文 = 3, 🙂 = 4), empty sides are length arithmetic, a two-empty-sides result still owns a non-null one-byte block, and every fresh block can be `free`d | `42` |
| `133_sync_operators_struct.ql` | M4.2a arithmetic operator protocols: `Pair + Pair`/`-`/`*`/`/`/`%` on a same-package struct resolve to `op_add`/`op_sub`/`op_mul`/`op_div`/`op_rem` declared in `extend Pair`; `self`, `&self` and `var self` receivers all dispatch, `var self` writes back, and the mapped result type is whatever the method returns | `42` |
| `134_sync_operators_generic.ql` | M4.2a generic receivers: `extend [T] Pair[T]` provides `op_add` (swaps halves) and `op_sub`; `Pair[Int]`, `Pair[Bool]` and `Pair[String]` each instantiate their own method copy and the operator results are asserted field by field | `42` |
| `151_sync_for_loop_consumes_owning_iterable.ql` | a `for` loop over a fixed array or tuple whose elements own a destructor consumes them: each element handed to the loop item is destroyed once with it, and a `break` destroys the elements the loop never reached through the loop's remainder cleanup, so every element runs its destructor exactly once (array 1,2 consumed then 3 dropped = `10203`; tuple 7,8 consumed = `102030708`) | `42` |
| `161_sync_partial_move_drop_completeness.ql` | partial moves out of a struct field, a tuple element, a fixed array element and a nested field, overwriting a field after moving it out, and taking a field out of a by-value parameter: aggregate literals and by-value parameters: each owning leaf has its own drop flag, so a move clears only the moved leaf, an overwrite restores it, and every remaining leaf is destroyed exactly once (`102`, `10502`, `102`, `102`, `102`, `102`, `201`, `102`, `201`) | `42` |
| `162_sync_for_loop_consumes_projected_iterable.ql` | M6c2b projected consuming iterable: `for item in holder.items`, a deep projection `outer.inner.items`, a tuple slot `holder.pair` and a by-value parameter's field all move the projected value into a loop temporary first, so each element is destroyed once with the loop item and a `break`'s unreached elements are destroyed once by the loop's remainder cleanup (logs `102`, `102`, `102`, `102`, `102`, `304`); the same loop shape on an `&self` receiver is rejected by the M6b2 field-move rule instead of falling back to the copy path and destroying elements twice | `42` |
| `176_memory_box_ownership/` (project) | `std.memory.Box[T]` ownership contract across packages: `box_get` only borrows (`*mut T`), `box_set` destroys the old payload before overwriting, `box_take` moves the payload out exactly once, `box_take_default` swaps in a new value and hands back the old one, and `box_free` / `box_release` destroy once then free behind the `block_is_owned` (`HeapValidate`) gate that refuses a second free; a `Drop`-carrying `Leaf` encodes every destructor run into a log and `block_is_owned` asserts the process survived the whole get/set/take/free sequence | `42` |
| `181_sync_enum_drop_glue_match_consumes.ql` | enum drop glue after a by-value match: matching an owning enum may only use whole-variant patterns (`Slot.First(_)`), so the enum keeps the payload and the scope-exit glue destroys exactly the active variant once per field; checked for a local binding and for a by-value parameter (two variants each carrying a `Drop` payload; base-100 log `102`) | `42` |
| `182_sync_match_arm_tail_temp_drop.ql` | statement-position `match` arm-tail temporary: `match flag { true => make(sink), false => make(sink) };` produces an unbound owning value on either arm and the shared temporary is destroyed once at the join (each arm taken once; log `1` then `2`, a leak or a double drop deviates) | `42` |
| `183_sync_reassign_drops_old_value_once.ql` | assignment over an owning binding: the overwritten value is destroyed at the assignment point exactly once and in order, so the base-100 log is `1` after the first overwrite and `102` after the second; the final value is destroyed at scope exit after the return value is decided | `42` |
| `184_sync_question_mark_early_exit_guard_drop.ql` | `?` early exit destroys the owning locals it skips: a `Guard` alive when `?` propagates `Try.Err` runs its destructor once on the way out (log `1`), while the success path destroys its guard once at the normal function scope exit (log `102`) | `42` |
| `185_sync_nested_scope_inner_first_drop.ql` | nested scopes run their destructors inside out: an inner block's owning local is destroyed before the function scope's local, so the base-100 log is `201` (reversed order would be `12`) | `42` |
| `188_file_scope_drop_flush/` (project) | `std.io.File` closes itself at scope exit: 10000 bytes are written (deliberately not a multiple of the CRT 4096-byte buffer, so ~1808 bytes are still buffered) and the function returns without `close`; reopening the same path with `read_file` must see all 10000 bytes, twice, which only `fclose` in the `Drop` path can produce; the examples' remaining explicit `close` calls stay because they need an early flush/close or the close status | `42` |
| `189_file_drop_releases_handle/` (project) | `File`'s destructor really releases the OS handle, not just the buffer: after the writing function returns without `close`, `remove_file` of the same path must succeed (on Windows `_wremove` reports a sharing violation while the CRT handle is open, so a leaked handle turns this into `Err(IoError.Remove)`), then the path is written again without `close`, read back, and removed a second time | `42` |

Examples marked `(project)` are directories with a `qlang.toml`; they are covered by
`project_executable_examples_build_and_run`, which builds and runs them with `ql run`.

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
