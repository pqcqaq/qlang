# Concurrency Program-Surface Examples (go / Task[T])

This directory holds 222 `.ql` files, numbered `04` through `225` with no gaps.
The regression test `concurrency_program_surface_examples_build_and_run` builds each file with
`ql build --emit exe`, runs the binary, and asserts the exit code recorded below.

S2 migration (实测于 2026-12-06): the old stackless surface was mechanically rewritten to
`go` / `Task[T]` / `task.join()`; every recorded exit code is unchanged. Files keep their
historical names so the regression matrix stays stable. The directory name keeps the same
historical `async_program_surface` prefix on purpose; the live concurrency surface it exercises
is `go` / `Task[T]` / `task.join()`.

## Program basics, aggregates, and task-handle payloads (`04`-`19`)

| File | Locks | Exit |
| --- | --- | --- |
| `04_async_main_basics.ql` | basics | `28` |
| `05_async_main_aggregates_and_for_await.ql` | aggregates and task iteration joins | `71` |
| `06_async_main_task_handle_payloads.ql` | task handle payloads | `39` |
| `07_async_main_projection_reinit.ql` | projection reinit | `45` |
| `08_async_main_dynamic_task_arrays.ql` | dynamic task arrays | `70` |
| `09_async_main_zero_sized.ql` | zero sized | `10` |
| `10_async_main_guard_refined_projected_root.ql` | guard refined projected root | `49` |
| `11_async_main_const_backed_projected_root.ql` | const backed projected root | `24` |
| `12_async_main_aliased_projected_root.ql` | aliased projected root | `17` |
| `13_async_main_aliased_const_backed_projected_root.ql` | aliased const backed projected root | `17` |
| `14_async_main_aliased_guard_refined_projected_root.ql` | aliased guard refined projected root | `21` |
| `15_async_main_aliased_guard_refined_const_backed_projected_root.ql` | aliased guard refined const backed projected root | `25` |
| `16_async_main_aliased_projected_root_tuple_repackage_reinit.ql` | aliased projected root tuple repackage reinit | `31` |
| `17_async_main_aliased_projected_root_struct_repackage_reinit.ql` | aliased projected root struct repackage reinit | `32` |
| `18_async_main_aliased_projected_root_nested_repackage_reinit.ql` | aliased projected root nested repackage reinit | `33` |
| `19_async_main_aliased_guard_refined_const_backed_nested_repackage_reinit.ql` | aliased guard refined const backed nested repackage reinit | `36` |

## Aliased and composed repackage, then the go family (`20`-`72`)

| File | Locks | Exit |
| --- | --- | --- |
| `20_async_main_aliased_projected_root_nested_repackage_go.ql` | aliased projected nested repackage go | `34` |
| `21_async_main_aliased_guard_refined_const_backed_nested_repackage_go.ql` | aliased guard refined nested repackage go | `38` |
| `22_async_main_aliased_projected_root_array_repackage_go.ql` | aliased projected array repackage go | `37` |
| `23_async_main_aliased_guard_refined_const_backed_array_repackage_go.ql` | aliased guard refined array repackage go | `40` |
| `24_async_main_aliased_projected_root_nested_array_repackage_go.ql` | aliased projected nested array repackage go | `41` |
| `25_async_main_aliased_guard_refined_const_backed_nested_array_repackage_go.ql` | aliased guard refined nested array repackage go | `46` |
| `26_async_main_composed_dynamic_nested_array_repackage_go.ql` | composed dynamic nested array repackage go | `47` |
| `27_async_main_alias_sourced_composed_dynamic_nested_array_repackage_go.ql` | alias sourced composed dynamic nested array repackage go | `48` |
| `28_async_main_guarded_alias_sourced_composed_dynamic_nested_array_repackage_go.ql` | alias sourced composed dynamic nested array repackage go | `50` |
| `29_async_main_aliased_projected_root_forwarded_nested_array_repackage_go.ql` | aliased projected forwarded nested array repackage go | `52` |
| `30_async_main_aliased_guard_refined_const_backed_forwarded_nested_array_repackage_go.ql` | aliased guard refined forwarded nested array repackage go | `54` |
| `31_async_main_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go_with_tail_field.ql` | alias sourced composed dynamic forwarded nested array repackage go with tail field | `59` |
| `32_async_main_guarded_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go_with_tail_field.ql` | alias sourced composed dynamic forwarded nested array repackage go with tail field | `63` |
| `33_async_main_const_backed_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | alias sourced composed dynamic forwarded nested array repackage go | `61` |
| `34_async_main_guarded_const_backed_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | alias sourced composed dynamic forwarded nested array repackage go | `62` |
| `35_async_main_guarded_const_backed_double_root_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double alias sourced composed dynamic forwarded nested array repackage go | `64` |
| `36_async_main_guarded_const_backed_double_root_double_source_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double double source alias sourced composed dynamic forwarded nested array repackage go | `66` |
| `37_async_main_guarded_const_backed_double_root_double_source_row_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double double source row alias sourced composed dynamic forwarded nested array repackage go | `68` |
| `38_async_main_guarded_const_backed_double_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double double source row slot alias sourced composed dynamic forwarded nested array repackage go | `72` |
| `39_async_main_guarded_const_backed_triple_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | triple double source row slot alias sourced composed dynamic forwarded nested array repackage go | `74` |
| `40_async_main_guarded_const_backed_triple_root_triple_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | triple triple source row slot alias sourced composed dynamic forwarded nested array repackage go | `76` |
| `41_async_main_guarded_const_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | triple triple source row slot tail alias sourced composed dynamic forwarded nested array repackage go | `78` |
| `42_async_main_guarded_const_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_alias_nested_array_repackage_go.ql` | triple triple source row slot tail alias sourced composed dynamic forwarded nested array repackage go | `80` |
| `43_async_main_guarded_const_backed_triple_root_triple_source_tail_queued_go.ql` | triple triple source tail queued go | `82` |
| `44_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_go.ql` | triple triple source tail queue go | `84` |
| `45_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_go.ql` | triple triple source tail queue alias go | `86` |
| `46_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_go.ql` | triple triple source tail queue chain go | `88` |
| `47_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_alias_go.ql` | triple triple source tail queue local alias go | `90` |
| `48_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_chain_go.ql` | triple triple source tail queue local chain go | `92` |
| `49_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_forward_go.ql` | triple triple source tail queue local forward go | `94` |
| `50_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_inline_forward_go.ql` | triple triple source tail queue local inline forward go | `96` |
| `51_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_inline_forward_go.ql` | triple triple source tail bundle inline forward go | `98` |
| `52_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_go.ql` | triple triple source tail bundle slot inline forward go | `100` |
| `53_async_main_guarded_const_backed_triple_root_triple_source_tail_direct_inline_forward_go.ql` | triple triple source tail direct inline forward go | `102` |
| `54_async_main_guarded_const_backed_triple_root_triple_source_tail_direct_inline_forward_await.ql` | triple triple source tail direct inline forward await | `104` |
| `55_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_await.ql` | triple triple source tail bundle slot inline forward await | `106` |
| `56_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_inline_forward_await.ql` | triple triple source tail bundle inline forward await | `108` |
| `57_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_inline_forward_await.ql` | triple triple source tail queue local inline forward await | `110` |
| `58_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_forward_await.ql` | triple triple source tail queue local forward await | `112` |
| `59_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_inline_forward_await.ql` | triple triple source tail queue inline forward await | `114` |
| `60_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_forward_await.ql` | triple triple source tail queue forward await | `116` |
| `61_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_forward_await.ql` | triple triple source tail queue alias forward await | `118` |
| `62_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_forward_await.ql` | triple triple source tail queue chain forward await | `120` |
| `63_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_inline_forward_await.ql` | triple triple source tail queue alias inline forward await | `122` |
| `64_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_inline_forward_await.ql` | triple triple source tail queue chain inline forward await | `124` |
| `65_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_forward_await.ql` | triple triple source tail bundle forward await | `126` |
| `66_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_forward_await.ql` | triple triple source tail bundle alias forward await | `128` |
| `67_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_forward_await.ql` | triple triple source tail bundle chain forward await | `130` |
| `68_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_inline_forward_await.ql` | triple triple source tail bundle alias inline forward await | `132` |
| `69_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_inline_forward_await.ql` | triple triple source tail bundle chain inline forward await | `134` |
| `70_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_forward_go.ql` | triple triple source tail bundle forward go | `136` |
| `71_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_forward_go.ql` | triple triple source tail bundle alias forward go | `138` |
| `72_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_forward_go.ql` | triple triple source tail bundle chain forward go | `140` |

## Static-alias-backed variants of the same family (`73`-`106`)

| File | Locks | Exit |
| --- | --- | --- |
| `73_async_main_aliased_guard_refined_static_alias_backed_projected_root.ql` | aliased guard refined projected | `35` |
| `74_async_main_aliased_guard_refined_static_alias_backed_nested_repackage_go.ql` | aliased guard refined nested repackage go | `42` |
| `75_async_main_aliased_guard_refined_static_alias_backed_forwarded_nested_array_repackage_go.ql` | aliased guard refined forwarded nested array repackage go | `58` |
| `76_async_main_guarded_static_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | sourced composed dynamic forwarded nested array repackage go | `65` |
| `77_async_main_guarded_static_alias_backed_double_root_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double sourced composed dynamic forwarded nested array repackage go | `69` |
| `78_async_main_guarded_static_alias_backed_double_root_double_source_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double double sourced composed dynamic forwarded nested array repackage go | `71` |
| `79_async_main_guarded_static_alias_backed_double_root_double_source_row_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double double row sourced composed dynamic forwarded nested array repackage go | `73` |
| `80_async_main_guarded_static_alias_backed_double_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double double row slot sourced composed dynamic forwarded nested array repackage go | `77` |
| `81_async_main_guarded_static_alias_backed_triple_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | double row slot sourced composed dynamic forwarded nested array repackage go | `79` |
| `82_async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | row slot sourced composed dynamic forwarded nested array repackage go | `81` |
| `83_async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_go.ql` | row slot tail sourced composed dynamic forwarded nested array repackage go | `84` |
| `84_async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_alias_nested_array_repackage_go.ql` | row slot tail sourced composed dynamic forwarded nested array repackage go | `86` |
| `85_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queued_go.ql` | tail queued go | `88` |
| `86_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_go.ql` | tail queue go | `90` |
| `87_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_go.ql` | tail queue go | `92` |
| `88_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_go.ql` | tail queue chain go | `94` |
| `89_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_alias_go.ql` | tail queue local go | `96` |
| `90_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_chain_go.ql` | tail queue local chain go | `98` |
| `91_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_forward_go.ql` | tail queue local forward go | `100` |
| `92_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_inline_forward_go.ql` | tail queue local inline forward go | `102` |
| `93_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_inline_forward_go.ql` | tail bundle inline forward go | `104` |
| `94_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_go.ql` | tail bundle slot inline forward go | `106` |
| `95_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_direct_inline_forward_go.ql` | tail direct inline forward go | `108` |
| `96_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_direct_inline_forward_await.ql` | tail direct inline forward await | `110` |
| `97_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_await.ql` | tail bundle slot inline forward await | `112` |
| `98_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_inline_forward_await.ql` | tail bundle inline forward await | `114` |
| `99_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_inline_forward_await.ql` | tail queue local inline forward await | `116` |
| `100_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_forward_await.ql` | tail queue local forward await | `118` |
| `101_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_inline_forward_await.ql` | tail queue inline forward await | `120` |
| `102_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_forward_await.ql` | tail queue forward await | `122` |
| `103_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_forward_await.ql` | tail queue forward await | `124` |
| `104_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_forward_await.ql` | tail queue chain forward await | `126` |
| `105_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_inline_forward_await.ql` | tail queue inline forward await | `128` |
| `106_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_inline_forward_await.ql` | tail queue chain inline forward await | `130` |

## Import-alias named calls and submit (`107`-`114`)

| File | Locks | Exit |
| --- | --- | --- |
| `107_async_main_import_alias_named_calls.ql` | named calls | `42` |
| `108_async_main_import_alias_direct_submit.ql` | direct | `42` |
| `109_async_main_import_alias_aggregate_submit.ql` | aggregate | `42` |
| `110_async_main_import_alias_array_submit.ql` | array | `42` |
| `111_async_main_import_alias_tuple_submit.ql` | tuple | `42` |
| `112_async_main_import_alias_forward_submit.ql` | forward | `42` |
| `113_async_main_import_alias_helper_task_submit.ql` | helper task | `42` |
| `114_async_main_import_alias_helper_forward_submit.ql` | helper forward | `42` |

## `task iteration` over task arrays, task tuples, const/static roots, and import aliases (`115`-`142`)

| File | Locks | Exit |
| --- | --- | --- |
| `115_async_main_import_alias_task_array_for_await.ql` | import alias task array | `42` |
| `116_async_main_import_alias_helper_task_array_for_await.ql` | import alias helper task array | `42` |
| `117_async_main_projected_task_array_for_await.ql` | projected task array | `42` |
| `118_async_main_void_task_array_for_await.ql` | void task array | `2` |
| `119_async_main_awaited_aggregate_task_array_for_await.ql` | awaited aggregate task array | `42` |
| `120_async_main_awaited_nested_aggregate_task_array_for_await.ql` | awaited nested aggregate task array | `42` |
| `121_async_main_import_alias_awaited_aggregate_task_array_for_await.ql` | import alias awaited aggregate task array | `42` |
| `122_async_main_inline_awaited_task_array_for_await.ql` | inline awaited task array | `42` |
| `123_async_main_awaited_tuple_projected_task_array_for_await.ql` | awaited tuple projected task array | `42` |
| `124_async_main_awaited_array_projected_task_array_for_await.ql` | awaited array projected task array | `42` |
| `125_async_main_tuple_for_await.ql` | tuple | `42` |
| `126_async_main_task_tuple_for_await.ql` | task tuple | `42` |
| `127_async_main_import_alias_helper_task_tuple_for_await.ql` | import alias helper task tuple | `42` |
| `128_async_main_projected_task_tuple_for_await.ql` | projected task tuple | `42` |
| `129_async_main_awaited_aggregate_task_tuple_for_await.ql` | awaited aggregate task tuple | `42` |
| `130_async_main_awaited_tuple_projected_task_tuple_for_await.ql` | awaited tuple projected task tuple | `42` |
| `131_async_main_import_alias_awaited_aggregate_task_tuple_for_await.ql` | import alias awaited aggregate task tuple | `42` |
| `132_async_main_inline_awaited_task_tuple_for_await.ql` | inline awaited task tuple | `42` |
| `133_async_main_awaited_nested_aggregate_task_tuple_for_await.ql` | awaited nested aggregate task tuple | `42` |
| `134_async_main_awaited_array_projected_task_tuple_for_await.ql` | awaited array projected task tuple | `42` |
| `135_async_main_import_alias_task_tuple_for_await.ql` | import alias task tuple | `42` |
| `136_async_main_void_task_tuple_for_await.ql` | void task tuple | `2` |
| `137_async_main_const_tuple_for_await.ql` | const tuple | `42` |
| `138_async_main_static_array_for_await.ql` | static array | `42` |
| `139_async_main_import_alias_projected_const_tuple_for_await.ql` | import alias projected const tuple | `42` |
| `140_async_main_import_alias_projected_static_array_for_await.ql` | import alias projected static array | `42` |
| `141_async_main_import_alias_const_tuple_for_await.ql` | import alias const tuple | `42` |
| `142_async_main_import_alias_static_array_for_await.ql` | import alias static array | `42` |

## Call-root, awaited aggregate projected task-handle consumes, and fixed-shape `task iteration` (`143`-`159`)

| File | Locks | Exit |
| --- | --- | --- |
| `143_async_main_call_root_projected_task_handle_consumes.ql` | call root task handle consumes | `42` |
| `144_async_main_call_root_fixed_shape_for_await.ql` | call root fixed shape task iteration | `42` |
| `145_async_main_import_alias_call_root_fixed_shape_for_await.ql` | import alias call root fixed shape task iteration | `42` |
| `146_async_main_nested_call_root_fixed_shape_for_await.ql` | nested call root fixed shape task iteration | `42` |
| `147_async_main_import_alias_nested_call_root_fixed_shape_for_await.ql` | import alias nested call root fixed shape task iteration | `42` |
| `148_async_main_import_alias_call_root_projected_task_handle_consumes.ql` | import alias call root task handle consumes | `42` |
| `149_async_main_import_alias_nested_call_root_projected_task_handle_consumes.ql` | import alias nested call root task handle consumes | `42` |
| `150_async_main_import_alias_awaited_aggregate_projected_task_handle_consumes.ql` | import alias awaited aggregate task handle consumes | `42` |
| `151_async_main_awaited_aggregate_projected_task_handle_consumes.ql` | awaited aggregate task handle consumes | `42` |
| `152_async_main_inline_projected_fixed_shape_for_await.ql` | inline fixed shape task iteration | `42` |
| `153_async_main_inline_projected_task_handle_consumes.ql` | inline task handle consumes | `42` |
| `154_async_main_import_alias_inline_projected_task_handle_consumes.ql` | import alias inline task handle consumes | `42` |
| `155_async_main_import_alias_inline_projected_fixed_shape_for_await.ql` | import alias inline fixed shape task iteration | `42` |
| `156_async_main_awaited_aggregate_projected_fixed_shape_for_await.ql` | awaited aggregate fixed shape task iteration | `42` |
| `157_async_main_import_alias_awaited_aggregate_projected_fixed_shape_for_await.ql` | import alias awaited aggregate fixed shape task iteration | `42` |
| `158_async_main_nested_call_root_projected_task_handle_consumes.ql` | nested call root task handle consumes | `42` |
| `159_async_main_inline_projected_fixed_shape_for_await_without_parens.ql` | inline fixed shape task iteration without parens | `42` |

## Awaited match guards (`160`-`173`)

| File | Locks | Exit |
| --- | --- | --- |
| `160_async_main_awaited_match_guards.ql` | guards | `42` |
| `161_async_main_awaited_match_aggregate_guard_calls.ql` | aggregate guard calls | `42` |
| `162_async_main_import_alias_awaited_match_guards.ql` | import alias guards | `62` |
| `163_async_main_awaited_match_nested_call_root_guards.ql` | nested call root guards | `42` |
| `164_async_main_awaited_match_call_backed_nested_call_root_guards.ql` | call backed nested call root guards | `42` |
| `165_async_main_awaited_match_alias_backed_nested_call_root_guards.ql` | alias backed nested call root guards | `42` |
| `166_async_main_awaited_match_binding_backed_nested_call_root_guards.ql` | binding backed nested call root guards | `42` |
| `167_async_main_awaited_match_projection_backed_nested_call_root_guards.ql` | projection backed nested call root guards | `42` |
| `168_async_main_awaited_match_item_backed_nested_call_root_guards.ql` | item backed nested call root guards | `42` |
| `169_async_main_awaited_match_item_backed_inline_combos.ql` | item backed inline combos | `42` |
| `170_async_main_awaited_match_call_backed_combos.ql` | call backed combos | `42` |
| `171_async_main_awaited_match_inline_aggregate_call_args.ql` | inline aggregate call args | `42` |
| `172_async_main_awaited_match_inline_projection_roots.ql` | inline projection roots | `42` |
| `173_async_main_awaited_match_nested_call_root_inline_combos.ql` | nested call root inline combos | `42` |

## Spawned, zero-sized, and recursive aggregates, task-handle flows, and unsafe bodies (`174`-`201`)

| File | Locks | Exit |
| --- | --- | --- |
| `174_async_main_goed_aggregate_results.ql` | goed aggregate results | `21` |
| `175_async_main_zero_sized_and_recursive_aggregate_results.ql` | zero sized and recursive aggregate results | `22` |
| `176_async_main_zero_sized_helper_task_handle_flows.ql` | zero sized helper task handle flows | `5` |
| `177_async_main_zero_sized_projected_task_handle_consumes.ql` | zero sized projected task handle consumes | `6` |
| `178_async_main_zero_sized_projected_task_handle_reinits.ql` | zero sized projected task handle reinits | `7` |
| `179_async_main_zero_sized_conditional_task_handle_flows.ql` | zero sized conditional task handle flows | `6` |
| `180_async_main_zero_sized_returned_task_handle_shapes.ql` | zero sized returned task handle shapes | `5` |
| `181_async_main_zero_sized_aggregate_params.ql` | zero sized aggregate params | `14` |
| `182_async_main_zero_sized_call_root_projected_task_handle_consumes.ql` | zero sized call root projected task handle consumes | `6` |
| `183_async_main_import_alias_zero_sized_projected_task_handle_consumes.ql` | import alias zero sized projected task handle consumes | `6` |
| `184_async_main_zero_sized_inline_projected_task_handle_consumes.ql` | zero sized inline projected task handle consumes | `4` |
| `185_async_main_zero_sized_nested_call_root_projected_task_handle_consumes.ql` | zero sized nested call root projected task handle consumes | `4` |
| `186_async_main_recursive_aggregate_params.ql` | recursive aggregate params | `6` |
| `187_async_main_goed_recursive_aggregate_params.ql` | goed recursive aggregate params | `6` |
| `188_async_main_conditional_task_handle_flows.ql` | conditional task handle flows | `6` |
| `189_async_main_go_bound_task_handles.ql` | go bound task handles | `3` |
| `190_async_main_returned_task_handle_shapes.ql` | returned task handle shapes | `21` |
| `191_async_main_projected_task_handle_reinit_families.ql` | projected task handle reinit families | `50` |
| `192_async_main_guard_refined_dynamic_path_families.ql` | guard refined dynamic path families | `144` |
| `193_async_main_static_alias_projected_root_dynamic_reinit_families.ql` | static alias projected root dynamic reinit families | `42` |
| `194_async_main_helper_task_handle_flows.ql` | helper task handle flows | `28` |
| `195_async_main_task_handle_payload_families.ql` | task handle payload families | `61` |
| `196_async_main_aggregate_param_families.ql` | aggregate param families | `136` |
| `197_async_main_aggregate_result_families.ql` | aggregate result families | `62` |
| `198_async_main_dynamic_task_handle_path_families.ql` | dynamic task handle path families | `207` |
| `199_async_main_aliased_projected_root_repackage_families.ql` | aliased projected root repackage families | `690` |
| `200_async_main_aliased_projected_root_go_families.ql` | aliased projected root go families | `772` |
| `201_async_unsafe_function_bodies.ql` | unsafe function bodies | `7` |

## Assignment expressions, including dynamic, tuple, nested projected, call-root, and the closing const-backed and guarded-arithmetic forwarded-task-handle cases (`202`-`225`)

| File | Locks | Exit |
| --- | --- | --- |
| `202_async_assignment_expressions.ql` | assignment expressions | `27` |
| `203_async_dynamic_task_array_assignments.ql` | dynamic task array assignments | `11` |
| `204_async_tuple_assignment_expressions.ql` | tuple assignment expressions | `19` |
| `205_async_projected_root_dynamic_task_array_assignments.ql` | projected root dynamic task array assignments | `12` |
| `206_async_local_assignment_expressions.ql` | local assignment expressions | `31` |
| `207_async_projected_root_tuple_assignment_expressions.ql` | projected root tuple assignment expressions | `19` |
| `208_async_scalar_dynamic_array_assignments.ql` | scalar dynamic array assignments | `23` |
| `209_async_projected_root_assignment_expressions.ql` | projected root assignment expressions | `13` |
| `210_async_dynamic_assignment_expressions.ql` | dynamic assignment expressions | `46` |
| `211_async_nested_projected_dynamic_assignment_expressions.ql` | nested projected dynamic assignment expressions | `20` |
| `212_async_nested_projected_tuple_assignment_expressions.ql` | nested projected tuple assignment expressions | `22` |
| `213_async_nested_projected_assignment_expressions.ql` | nested projected assignment expressions | `16` |
| `214_async_call_root_nested_projected_assignment_expressions.ql` | call root nested projected assignment expressions | `14` |
| `215_async_import_alias_call_root_nested_projected_assignment_expressions.ql` | import alias call root nested projected assignment expressions | `14` |
| `216_async_inline_nested_projected_assignment_expressions.ql` | inline nested projected assignment expressions | `14` |
| `217_async_call_root_nested_projected_dynamic_assignment_expressions.ql` | call root nested projected dynamic assignment expressions | `14` |
| `218_async_import_alias_call_root_nested_projected_dynamic_assignment_expressions.ql` | import alias call root nested projected dynamic assignment expressions | `14` |
| `219_async_inline_nested_projected_dynamic_assignment_expressions.ql` | inline nested projected dynamic assignment expressions | `14` |
| `220_async_call_root_nested_projected_tuple_assignment_expressions.ql` | call root nested projected tuple assignment expressions | `22` |
| `221_async_import_alias_call_root_nested_projected_tuple_assignment_expressions.ql` | import alias call root nested projected tuple assignment expressions | `22` |
| `222_async_inline_nested_projected_tuple_assignment_expressions.ql` | inline nested projected tuple assignment expressions | `22` |
| `223_async_const_backed_tuple_assignment_expressions.ql` | const backed tuple assignment expressions | `22` |
| `224_async_main_projected_const_item_values.ql` | projected const item values | `5` |
| `225_async_main_guarded_arithmetic_forwarded_task_handle_flows.ql` | guarded arithmetic forwarded task handle flows | `36` |

## Exit codes

The `Exit` column gives the expected exit code per file.
`42` dominates: 66 of 222 files exit `42`.
The rest cluster at `6` (7 files), `14` (7), `22` (6), `21` (3), `62` (3), and `5` (3).

Build one example:

```powershell
cargo run -p ql-cli -- build ramdon_tests/async_program_surface_examples/04_async_main_basics.ql --emit exe
```

Run the targeted regression:

```powershell
cargo test -p ql-cli concurrency_program_surface_examples_build_and_run
```

Sync executable examples live in `ramdon_tests/executable_examples/`.
