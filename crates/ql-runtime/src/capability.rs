/// 运行时能力集合：只描述"编译产物需要链接哪一族 fiber ABI"。
///
/// 旧 `async fn` 面向的能力（frame/task/await/executor/for-await）已经随语言面
/// 一起移除：parser 直接拒绝 `async fn`，codegen 也不再声明或定义
/// `qlrt_async_*` 符号。这里只留下 ABI v1.1 的 fiber 能力、ABI v1.6 的文件 I/O
/// 能力（S4.3）与 ABI v1.5 的 MMIO 能力（S5.3-MMIO）。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum RuntimeCapability {
    /// 句柄式 `go f(args)`：需要 ABI v1.1 的 `qlrt_task_*` 家族。
    FiberTaskSpawn,
    /// 语句式 `go f();` 与 `scope { ... }`：需要 `qlrt_scope_*` nursery 家族。
    FiberTaskScope,
    /// `std.chan` 的 `chan[T]`：需要 ABI v1.3 的 `qlrt_chan_*` 家族。
    FiberChan,
    /// `std.atomic` 的 AtomicInt/AtomicBool/AtomicPtr：需要 `qlrt_atomic_*` 家族。
    FiberAtomic,
    /// `std.thread` 的受控阻塞 worker：需要 `qlrt_thread_*` 家族（S-10）。
    FiberThread,
    /// `std.io` 的 `AsyncFile`：需要 `qlrt_io_*` 家族（S4.3，IOCP reactor）。
    FiberIo,
    /// `std.mmio` 的 `read*`/`write*`：需要 `qlrt_mmio_*` 家族（S5.3-MMIO，ABI v1.5）。
    ///
    /// 与其它 fiber 能力不同，这一族不依赖调度器，hosted 与 bare 共用同一份
    /// volatile 实现（见 `mmio` 模块）。
    Mmio,
}

impl RuntimeCapability {
    pub const fn stable_name(self) -> &'static str {
        match self {
            Self::FiberTaskSpawn => "fiber-task-spawn",
            Self::FiberTaskScope => "fiber-task-scope",
            Self::FiberChan => "fiber-chan",
            Self::FiberAtomic => "fiber-atomic",
            Self::FiberThread => "fiber-thread",
            Self::FiberIo => "fiber-io",
            Self::Mmio => "mmio",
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
            Self::FiberChan => {
                "bounded channels through the `qlrt_chan_*` ABI (ABI v1.3); blocking sends and receives park the calling context"
            }
            Self::FiberAtomic => {
                "heap-allocated atomic cells through the `qlrt_atomic_*` ABI (ABI v1.3) with five memory orders (default seq_cst)"
            }
            Self::FiberThread => {
                "controlled blocking workers through the `qlrt_thread_*` ABI (ABI v1.3); the calling context parks until the worker posts a completion wake (S-10)"
            }
            Self::FiberIo => {
                "asynchronous file I/O through the `qlrt_io_*` ABI (ABI v1.6, 12 symbols); on Windows the owner thread parks on an IOCP completion port and large reads are executed by the bounded blocking pool so the owner never performs the kernel copy, other platforms fall back to synchronous operations (S4.3)"
            }
            Self::Mmio => {
                "volatile memory-mapped I/O through the six `qlrt_mmio_read*`/`write*` symbols (ABI v1.5); every access happens exactly once and needs no scheduler (S5.3-MMIO)"
            }
        }
    }
}

/// 执行环境能力：同一个 `RuntimeCapability` 集合可以跑在两种完全不同的调度器上。
///
/// 与 [`RuntimeCapability`] 正交：后者描述"编译产物要链接哪一族 qlrt_* ABI"，
/// 这里描述"这一族 ABI 由谁实现"。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum PlatformCapability {
    /// 宿主进程内的单线程 M:1 调度器（S0/S4.0）：依赖 std 的堆、线程局部与 OS 保护页。
    HostedFiber,
    /// 裸机（thumbv7m）上的静态池调度器（S5.1/S5.2）：`no_std`、零堆、固定容量。
    BareMetalFiber,
}

impl PlatformCapability {
    /// 稳定名称，供驱动/诊断/文档引用。
    pub const fn stable_name(self) -> &'static str {
        match self {
            Self::HostedFiber => "hosted-fiber",
            Self::BareMetalFiber => "bare-metal-fiber",
        }
    }

    /// 人类可读描述。
    pub const fn description(self) -> &'static str {
        match self {
            Self::HostedFiber => {
                "the default in-process M:1 scheduler with std allocations, thread-locals and OS guard pages (S0/S4.0)"
            }
            Self::BareMetalFiber => {
                "the no_std static-pool scheduler for thumbv7m Cortex-M, with fixed stacks/tasks and no heap (S5.1, context switching lands in S5.2)"
            }
        }
    }

    /// 是否裸机执行环境。
    pub const fn is_bare_metal(self) -> bool {
        matches!(self, Self::BareMetalFiber)
    }
}

/// 当前编译产物链接的是哪一种执行环境。
///
/// `hosted` 是默认 feature；`bare` 必须显式 `--no-default-features --features bare`。
#[cfg(feature = "hosted")]
pub const fn platform_capability() -> PlatformCapability {
    PlatformCapability::HostedFiber
}

/// 当前编译产物链接的是哪一种执行环境（裸机构建）。
#[cfg(feature = "bare")]
pub const fn platform_capability() -> PlatformCapability {
    PlatformCapability::BareMetalFiber
}
