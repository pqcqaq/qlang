use crate::capability::RuntimeCapability;
use crate::hook::{RuntimeAbiType, RuntimeHook, RuntimeHookParam, RuntimeHookSignature};

const ASYNC_TASK_CREATE_PARAMS: &[RuntimeHookParam] = &[
    RuntimeHookParam {
        name: "entry_fn",
        ty: RuntimeAbiType::Ptr,
    },
    RuntimeHookParam {
        name: "frame",
        ty: RuntimeAbiType::Ptr,
    },
];

const ASYNC_FRAME_ALLOC_PARAMS: &[RuntimeHookParam] = &[
    RuntimeHookParam {
        name: "size",
        ty: RuntimeAbiType::I64,
    },
    RuntimeHookParam {
        name: "align",
        ty: RuntimeAbiType::I64,
    },
];

const EXECUTOR_SPAWN_PARAMS: &[RuntimeHookParam] = &[
    RuntimeHookParam {
        name: "executor",
        ty: RuntimeAbiType::Ptr,
    },
    RuntimeHookParam {
        name: "task",
        ty: RuntimeAbiType::Ptr,
    },
];

const TASK_AWAIT_PARAMS: &[RuntimeHookParam] = &[RuntimeHookParam {
    name: "handle",
    ty: RuntimeAbiType::Ptr,
}];

const TASK_RESULT_RELEASE_PARAMS: &[RuntimeHookParam] = &[RuntimeHookParam {
    name: "result",
    ty: RuntimeAbiType::Ptr,
}];

const ASYNC_ITER_NEXT_PARAMS: &[RuntimeHookParam] = &[RuntimeHookParam {
    name: "iterator",
    ty: RuntimeAbiType::Ptr,
}];

const ASYNC_FUNCTION_BODY_HOOKS: &[RuntimeHook] =
    &[RuntimeHook::AsyncFrameAlloc, RuntimeHook::AsyncTaskCreate];

const TASK_SPAWN_HOOKS: &[RuntimeHook] = &[RuntimeHook::ExecutorSpawn];

const TASK_AWAIT_HOOKS: &[RuntimeHook] = &[RuntimeHook::TaskAwait, RuntimeHook::TaskResultRelease];

const ASYNC_ITERATION_HOOKS: &[RuntimeHook] = &[RuntimeHook::AsyncIterNext];

pub const fn runtime_hooks_for_capability(capability: RuntimeCapability) -> &'static [RuntimeHook] {
    match capability {
        RuntimeCapability::AsyncFunctionBodies => ASYNC_FUNCTION_BODY_HOOKS,
        RuntimeCapability::TaskSpawn => TASK_SPAWN_HOOKS,
        RuntimeCapability::TaskAwait => TASK_AWAIT_HOOKS,
        RuntimeCapability::AsyncIteration => ASYNC_ITERATION_HOOKS,
        // fiber task ABI 由链接进来的 ql-runtime 静态库直接提供（ABI v1.1 的
        // qlrt_task_* / qlrt_scope_* 符号），不经过内联 LLVM hook，因此这里
        // 没有需要内联的 hook；能力本身仍会出现在分析结果里供链接步骤使用。
        RuntimeCapability::FiberTaskSpawn | RuntimeCapability::FiberTaskScope => &[],
    }
}

pub fn collect_runtime_hooks<I>(capabilities: I) -> Vec<RuntimeHook>
where
    I: IntoIterator<Item = RuntimeCapability>,
{
    let mut hooks = Vec::new();
    for capability in capabilities {
        for &hook in runtime_hooks_for_capability(capability) {
            if !hooks.contains(&hook) {
                hooks.push(hook);
            }
        }
    }
    hooks.sort();
    hooks
}

pub const fn runtime_hook_signature(hook: RuntimeHook) -> RuntimeHookSignature {
    match hook {
        RuntimeHook::AsyncFrameAlloc => RuntimeHookSignature {
            hook,
            return_type: RuntimeAbiType::Ptr,
            params: ASYNC_FRAME_ALLOC_PARAMS,
        },
        RuntimeHook::AsyncTaskCreate => RuntimeHookSignature {
            hook,
            return_type: RuntimeAbiType::Ptr,
            params: ASYNC_TASK_CREATE_PARAMS,
        },
        RuntimeHook::ExecutorSpawn => RuntimeHookSignature {
            hook,
            return_type: RuntimeAbiType::Ptr,
            params: EXECUTOR_SPAWN_PARAMS,
        },
        RuntimeHook::TaskAwait => RuntimeHookSignature {
            hook,
            return_type: RuntimeAbiType::Ptr,
            params: TASK_AWAIT_PARAMS,
        },
        RuntimeHook::TaskResultRelease => RuntimeHookSignature {
            hook,
            return_type: RuntimeAbiType::Void,
            params: TASK_RESULT_RELEASE_PARAMS,
        },
        RuntimeHook::AsyncIterNext => RuntimeHookSignature {
            hook,
            return_type: RuntimeAbiType::Ptr,
            params: ASYNC_ITER_NEXT_PARAMS,
        },
    }
}

pub fn collect_runtime_hook_signatures<I>(capabilities: I) -> Vec<RuntimeHookSignature>
where
    I: IntoIterator<Item = RuntimeCapability>,
{
    collect_runtime_hooks(capabilities)
        .into_iter()
        .map(runtime_hook_signature)
        .collect()
}
