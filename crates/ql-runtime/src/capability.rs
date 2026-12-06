/// 运行时能力集合：只描述"编译产物需要链接哪一族 fiber ABI"。
///
/// 旧 `async fn` 面向的能力（frame/task/await/executor/for-await）已经随语言面
/// 一起移除：parser 直接拒绝 `async fn`，codegen 也不再声明或定义
/// `qlrt_async_*` 符号。这里只留下 ABI v1.1 的 fiber 能力。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum RuntimeCapability {
    /// 句柄式 `go f(args)`：需要 ABI v1.1 的 `qlrt_task_*` 家族。
    FiberTaskSpawn,
    /// 语句式 `go f();` 与 `scope { ... }`：需要 `qlrt_scope_*` nursery 家族。
    FiberTaskScope,
}

impl RuntimeCapability {
    pub const fn stable_name(self) -> &'static str {
        match self {
            Self::FiberTaskSpawn => "fiber-task-spawn",
            Self::FiberTaskScope => "fiber-task-scope",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::FiberTaskSpawn => {
                "spawning stackful fiber tasks through the `qlrt_task_*` ABI (ABI v1.1)"
            }
            Self::FiberTaskScope => {
                "attaching tasks to a nursery and joining it on scope exit through the `qlrt_scope_*` ABI (ABI v1.1)"
            }
        }
    }
}
