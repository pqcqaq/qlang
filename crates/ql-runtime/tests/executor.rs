use ql_runtime::{
    InlineExecutor, RuntimeAbiType, RuntimeCapability, RuntimeHook,
    collect_runtime_hook_signatures, collect_runtime_hooks, runtime_hook_signature,
    runtime_hooks_for_capability,
};

// ---------------------------------------------------------------------------
// Hook lifecycle contract tests (P7.2 Task 1)
//
// ---------------------------------------------------------------------------

/// The full async task creation lifecycle uses hooks in this order:
///   AsyncFrameAlloc → AsyncTaskCreate → ExecutorSpawn → TaskAwait → TaskResultRelease
///
/// This test locks the return types that the backend depends on at each step.

/// Null return signals end-of-iteration; non-null is caller-owned.
#[test]
fn async_iter_next_abi_contract_is_stable() {
    let iter_next = runtime_hook_signature(RuntimeHook::AsyncIterNext);

    assert_eq!(
        iter_next.return_type,
        RuntimeAbiType::Ptr,
        "AsyncIterNext returns ptr (null = end-of-iteration, non-null = caller-owned item)"
    );
    assert_eq!(
        iter_next.params.len(),
        1,
        "AsyncIterNext takes exactly one argument (iterator: ptr)"
    );
    assert_eq!(iter_next.params[0].name, "iterator");
    assert_eq!(
        iter_next.params[0].ty,
        RuntimeAbiType::Ptr,
        "AsyncIterNext borrows the iterator ptr for the duration of the call"
    );
    assert_eq!(
        iter_next.render_llvm_declaration(),
        "declare ptr @qlrt_async_iter_next(ptr)"
    );
}

#[test]
fn runtime_hook_signatures_expose_stable_contract_strings() {
    let signature = runtime_hook_signature(RuntimeHook::AsyncFrameAlloc);

    assert_eq!(signature.calling_convention(), "ccc");
    assert_eq!(signature.return_type, RuntimeAbiType::Ptr);
    assert_eq!(
        signature.render_contract(),
        "ccc qlrt_async_frame_alloc(size: i64, align: i64) -> ptr"
    );
    assert_eq!(
        signature.render_llvm_declaration(),
        "declare ptr @qlrt_async_frame_alloc(i64, i64)"
    );
}

#[test]
fn async_task_create_signature_keeps_entry_and_frame_contract() {
    let signature = runtime_hook_signature(RuntimeHook::AsyncTaskCreate);

    assert_eq!(signature.calling_convention(), "ccc");
    assert_eq!(signature.return_type, RuntimeAbiType::Ptr);
    assert_eq!(
        signature.render_contract(),
        "ccc qlrt_async_task_create(entry_fn: ptr, frame: ptr) -> ptr"
    );
    assert_eq!(
        signature.render_llvm_declaration(),
        "declare ptr @qlrt_async_task_create(ptr, ptr)"
    );
}

#[test]
fn task_result_release_signature_keeps_payload_release_contract() {
    let signature = runtime_hook_signature(RuntimeHook::TaskResultRelease);

    assert_eq!(signature.calling_convention(), "ccc");
    assert_eq!(signature.return_type, RuntimeAbiType::Void);
    assert_eq!(
        signature.render_contract(),
        "ccc qlrt_task_result_release(result: ptr) -> void"
    );
    assert_eq!(
        signature.render_llvm_declaration(),
        "declare void @qlrt_task_result_release(ptr)"
    );
}

#[test]
fn collect_runtime_hook_signatures_preserves_sorted_hook_plan() {
    let signatures = collect_runtime_hook_signatures([
        RuntimeCapability::TaskAwait,
        RuntimeCapability::AsyncFunctionBodies,
        RuntimeCapability::TaskSpawn,
        RuntimeCapability::AsyncIteration,
    ]);

    assert_eq!(
        signatures
            .into_iter()
            .map(|signature| signature.render_contract())
            .collect::<Vec<_>>(),
        vec![
            "ccc qlrt_async_frame_alloc(size: i64, align: i64) -> ptr",
            "ccc qlrt_async_task_create(entry_fn: ptr, frame: ptr) -> ptr",
            "ccc qlrt_executor_spawn(executor: ptr, task: ptr) -> ptr",
            "ccc qlrt_task_await(handle: ptr) -> ptr",
            "ccc qlrt_task_result_release(result: ptr) -> void",
            "ccc qlrt_async_iter_next(iterator: ptr) -> ptr",
        ]
    );
}

#[test]
fn runtime_capabilities_map_to_shared_hook_contracts() {
    assert_eq!(
        runtime_hooks_for_capability(RuntimeCapability::AsyncFunctionBodies),
        &[RuntimeHook::AsyncFrameAlloc, RuntimeHook::AsyncTaskCreate]
    );
    assert_eq!(
        runtime_hooks_for_capability(RuntimeCapability::TaskSpawn),
        &[RuntimeHook::ExecutorSpawn]
    );
    assert_eq!(
        runtime_hooks_for_capability(RuntimeCapability::TaskAwait),
        &[RuntimeHook::TaskAwait, RuntimeHook::TaskResultRelease]
    );
    assert_eq!(
        runtime_hooks_for_capability(RuntimeCapability::AsyncIteration),
        &[RuntimeHook::AsyncIterNext]
    );
}

#[test]
fn collect_runtime_hooks_dedupes_and_orders_the_contract_surface() {
    let hooks = collect_runtime_hooks([
        RuntimeCapability::TaskAwait,
        RuntimeCapability::AsyncFunctionBodies,
        RuntimeCapability::TaskSpawn,
        RuntimeCapability::TaskSpawn,
        RuntimeCapability::AsyncIteration,
    ]);

    assert_eq!(
        hooks,
        vec![
            RuntimeHook::AsyncFrameAlloc,
            RuntimeHook::AsyncTaskCreate,
            RuntimeHook::ExecutorSpawn,
            RuntimeHook::TaskAwait,
            RuntimeHook::TaskResultRelease,
            RuntimeHook::AsyncIterNext,
        ]
    );
}

#[test]
fn inline_executor_block_on_reuses_the_same_run_to_completion_contract() {
    let executor = InlineExecutor;

    let result = executor.block_on(|| String::from("qlang"));

    assert_eq!(result, "qlang");
}
