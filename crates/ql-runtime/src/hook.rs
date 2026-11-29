/// Shared runtime hook surface reserved for future backend/runtime ABI work.
///
/// These names intentionally stay at the contract level instead of committing
/// the compiler to concrete Rust `Future` shapes, scheduler APIs, or stream
/// protocols before Phase 7 lowering is designed end to end.
///
/// # Hook lifecycle overview
///
/// The six hooks form two distinct lifecycle groups:
///
/// **Frame / task creation group** (`AsyncFunctionBodies` capability):
/// ```text
/// [caller]  frame_ptr = qlrt_async_frame_alloc(size, align)
///           -- writes parameters into *frame_ptr --
///           task = qlrt_async_task_create(entry_fn_ptr, frame_ptr)
///           -- frame_ptr ownership transferred to runtime --
/// ```
///
/// **Spawn / await / release group** (`TaskSpawn` + `TaskAwait` capabilities):
/// ```text
/// [caller]  await_handle = qlrt_executor_spawn(executor_ptr, task)
///           -- task ownership transferred to runtime; callee may return the same opaque handle --
///           result_ptr   = qlrt_task_await(await_handle)
///           -- await_handle consumed; result_ptr is caller-owned until released --
///           loaded_val  = load <T>, ptr result_ptr          ← backend assumes this
///           qlrt_task_result_release(result_ptr)
///           -- result_ptr no longer valid after this call --
/// ```
///
/// The current backend also passes fresh task handles returned by
/// `qlrt_async_task_create` directly to `qlrt_task_await`, so the awaited
/// handle is intentionally documented as one unified opaque handle shape rather
/// than as a spawn-only join handle.
///
/// **Async iteration group** (`AsyncIteration` capability):
/// ```text
/// [caller]  next_ptr = qlrt_async_iter_next(iterator_ptr)
///           -- iterator_ptr is borrowed for the duration of the call --
///           -- next_ptr: null signals end-of-iteration; non-null is caller-owned --
/// ```
///
/// The backend currently assumes that the `ptr` returned by `qlrt_task_await`
/// points to a contiguous, naturally aligned payload of the async result type,
/// and that a single `load` of that type is safe before `qlrt_task_result_release`
/// is called.  This assumption is documented in [`RuntimeHook::TaskAwait`] and
/// in the codegen `render_await` function, so any future runtime implementation
/// that deviates from it must update both.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum RuntimeHook {
    /// Allocates a heap-backed frame for carrying `async fn` parameters across
    /// the async boundary.
    ///
    /// # Contract
    /// - **Caller** provides `size` (bytes) and `align` (bytes, power of two).
    /// - **Callee** returns a non-null `ptr` to at least `size` bytes with
    ///   at least `align`-byte alignment.
    /// - Ownership of the returned pointer is held by the caller until it is
    ///   passed to [`RuntimeHook::AsyncTaskCreate`], after which the runtime
    ///   takes ownership and the caller must not access the frame.
    /// - The runtime is responsible for releasing the frame memory after task
    ///   completion or cancellation.
    AsyncFrameAlloc,
    /// Materialises an executable task from an `async fn` body pointer and an
    /// optional parameter frame.
    ///
    /// # Contract
    /// - `entry_fn` is a function pointer with the signature `fn(ptr) -> ptr`
    ///   where the `ptr` argument receives the frame on invocation and the
    ///   return value is a caller-owned opaque result-payload buffer.
    /// - The backend currently synthesizes a dedicated `__async_entry` thunk so
    ///   the runtime always receives this erased `fn(ptr) -> ptr` entry shape,
    ///   even when the typed async body itself returns `void`, a scalar, or a
    ///   loadable aggregate.
    /// - `frame` may be null for parameter-free `async fn`; otherwise it must
    ///   have been returned by [`RuntimeHook::AsyncFrameAlloc`] and not yet
    ///   released.
    /// - **Callee** returns an opaque `ptr` representing the task handle.
    ///   Ownership transfers to the caller, who may pass it to
    ///   [`RuntimeHook::ExecutorSpawn`] or directly to [`RuntimeHook::TaskAwait`]
    ///   under the current unified opaque handle model.
    /// - After this call, the caller must not access `frame` directly; the
    ///   runtime will pass it to `entry_fn` when the task is executed.
    AsyncTaskCreate,
    /// Submits a task to the configured executor and returns an awaitable handle.
    ///
    /// # Contract
    /// - `executor` is an opaque `ptr` to the ambient executor context.
    ///   The current backend passes `null` as a placeholder for the default
    ///   implicit executor; a concrete runtime may use this to select a specific
    ///   scheduler or thread pool.
    /// - `task` must be a handle returned by [`RuntimeHook::AsyncTaskCreate`]
    ///   that has not yet been spawned or awaited.  Ownership transfers to the
    ///   runtime.
    /// - **Callee** returns an opaque `ptr` awaitable handle.  Ownership
    ///   transfers to the caller, who must eventually pass it to
    ///   [`RuntimeHook::TaskAwait`].
    /// - The current minimal program-mode runtime eagerly runs the task and
    ///   returns the same opaque handle shape after start, but future runtimes
    ///   may substitute a different representation as long as
    ///   [`RuntimeHook::TaskAwait`] accepts the returned handle.
    ExecutorSpawn,
    /// Blocks until the task associated with `handle` produces a result.
    ///
    /// # Contract
    /// - `handle` must be an opaque awaitable handle in the runtime's task
    ///   lifecycle.  The current backend uses the same opaque handle shape for
    ///   both fresh handles returned by [`RuntimeHook::AsyncTaskCreate`] and the
    ///   values returned by [`RuntimeHook::ExecutorSpawn`].
    /// - Ownership of `handle` is consumed by this call.
    /// - **Callee** returns an opaque `ptr` (`result_ptr`) to the task's result
    ///   payload.  The payload is laid out as a contiguous, naturally aligned
    ///   value of the async function's declared return type.
    /// - **The backend assumes** the caller may immediately `load <RetTy>, ptr
    ///   result_ptr` after this call returns.  Any runtime implementation must
    ///   uphold this invariant.
    /// - Ownership of `result_ptr` transfers to the caller.  The caller must
    ///   call [`RuntimeHook::TaskResultRelease`] exactly once after extracting
    ///   the value, and must not access `result_ptr` afterwards.
    TaskAwait,
    /// Releases the result payload buffer returned by [`RuntimeHook::TaskAwait`].
    ///
    /// # Contract
    /// - `result` must be the exact `ptr` returned by a prior call to
    ///   [`RuntimeHook::TaskAwait`] that has already had its value extracted.
    /// - **Callee** frees the backing memory.  After this call the pointer is
    ///   invalid; the caller must not read or write through it.
    /// - This function returns `void` and has no observable output.
    TaskResultRelease,
    /// Advances a `for await` iterator by one step.
    ///
    /// # Contract
    /// - `iterator` is an opaque `ptr` to the iterator state, borrowed for the
    ///   duration of the call.  The caller retains ownership.
    /// - **Callee** returns a `ptr` to the next item payload, or `null` to
    ///   signal end-of-iteration.
    /// - When a non-null pointer is returned, ownership transfers to the caller,
    ///   who must release it (protocol TBD; `qlrt_task_result_release` is a
    ///   candidate but the exact hook is not yet frozen).
    /// - The iterator protocol (`qlrt_async_iter_next` ABI) is not yet frozen;
    ///   this hook is reserved as a capability/ABI placeholder.
    AsyncIterNext,
}

impl RuntimeHook {
    pub const fn stable_name(self) -> &'static str {
        match self {
            Self::AsyncFrameAlloc => "async-frame-alloc",
            Self::AsyncTaskCreate => "async-task-create",
            Self::ExecutorSpawn => "executor-spawn",
            Self::TaskAwait => "task-await",
            Self::TaskResultRelease => "task-result-release",
            Self::AsyncIterNext => "async-iter-next",
        }
    }

    pub const fn symbol_name(self) -> &'static str {
        match self {
            Self::AsyncFrameAlloc => "qlrt_async_frame_alloc",
            Self::AsyncTaskCreate => "qlrt_async_task_create",
            Self::ExecutorSpawn => "qlrt_executor_spawn",
            Self::TaskAwait => "qlrt_task_await",
            Self::TaskResultRelease => "qlrt_task_result_release",
            Self::AsyncIterNext => "qlrt_async_iter_next",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::AsyncFrameAlloc => {
                "allocating heap-backed async frames for `async fn` entry wrappers"
            }
            Self::AsyncTaskCreate => "materializing an executable task from an `async fn` body",
            Self::ExecutorSpawn => "submitting a task to the configured runtime executor",
            Self::TaskAwait => "waiting for an asynchronous task result",
            Self::TaskResultRelease => {
                "releasing an opaque task result payload after value extraction"
            }
            Self::AsyncIterNext => "advancing the next item in a `for await` iteration",
        }
    }
}

/// Minimal ABI-level type vocabulary for future runtime hook lowering.
///
/// This intentionally stays tiny and opaque at first so the compiler can
/// freeze symbol names plus a first LLVM-facing signature shape without
/// committing to concrete task/join/result/frame layouts yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum RuntimeAbiType {
    Void,
    Bool,
    I64,
    Ptr,
}

impl RuntimeAbiType {
    pub const fn stable_name(self) -> &'static str {
        match self {
            Self::Void => "void",
            Self::Bool => "bool",
            Self::I64 => "i64",
            Self::Ptr => "ptr",
        }
    }

    pub const fn llvm_ir(self) -> &'static str {
        match self {
            Self::Void => "void",
            Self::Bool => "i1",
            Self::I64 => "i64",
            Self::Ptr => "ptr",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct RuntimeHookParam {
    pub name: &'static str,
    pub ty: RuntimeAbiType,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuntimeHookSignature {
    pub hook: RuntimeHook,
    pub return_type: RuntimeAbiType,
    pub params: &'static [RuntimeHookParam],
}

impl RuntimeHookSignature {
    pub const fn calling_convention(self) -> &'static str {
        "ccc"
    }

    pub fn render_contract(self) -> String {
        let params = self
            .params
            .iter()
            .map(|param| format!("{}: {}", param.name, param.ty.stable_name()))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "{} {}({params}) -> {}",
            self.calling_convention(),
            self.hook.symbol_name(),
            self.return_type.stable_name(),
        )
    }

    pub fn render_llvm_declaration(self) -> String {
        let params = self
            .params
            .iter()
            .map(|param| param.ty.llvm_ir())
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "declare {} @{}({params})",
            self.return_type.llvm_ir(),
            self.hook.symbol_name(),
        )
    }
}
