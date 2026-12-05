/// Minimal task contract for the Phase 7 runtime foundation.
///
/// This intentionally models run-to-completion work instead of committing the
/// compiler to a concrete Rust `Future` representation before the Qlang async
/// runtime/effect surface is frozen.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum RuntimeCapability {
    AsyncFunctionBodies,
    TaskSpawn,
    TaskAwait,
    AsyncIteration,
    /// 句柄式 `go f(args)`：需要 ABI v1.1 的 `qlrt_task_*` 家族。
    FiberTaskSpawn,
    /// 语句式 `go f();` 与 `scope { ... }`：需要 `qlrt_scope_*` nursery 家族。
    FiberTaskScope,
}

impl RuntimeCapability {
    pub const fn stable_name(self) -> &'static str {
        match self {
            Self::AsyncFunctionBodies => "async-function-bodies",
            Self::TaskSpawn => "task-spawn",
            Self::TaskAwait => "task-await",
            Self::AsyncIteration => "async-iteration",
            Self::FiberTaskSpawn => "fiber-task-spawn",
            Self::FiberTaskScope => "fiber-task-scope",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::AsyncFunctionBodies => {
                "lowering and executing body-bearing `async fn` definitions"
            }
            Self::TaskSpawn => "spawning asynchronous tasks",
            Self::TaskAwait => "awaiting asynchronous task results",
            Self::AsyncIteration => "driving `for await` iteration",
            Self::FiberTaskSpawn => {
                "spawning stackful fiber tasks through the `qlrt_task_*` ABI (ABI v1.1)"
            }
            Self::FiberTaskScope => {
                "attaching tasks to a nursery and joining it on scope exit through the `qlrt_scope_*` ABI (ABI v1.1)"
            }
        }
    }
}
