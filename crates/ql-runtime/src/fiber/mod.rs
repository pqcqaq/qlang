//! 有栈 fiber 运行时：稳定的 `qlrt_*` C-ABI + 两种执行环境实现（S5.1）。
//!
//! # 宿主实现（`hosted`，S0/S4.0，默认）
//!
//! - [`abi`]：稳定的 `qlrt_task_*` / `qlrt_scope_*` C-ABI；codegen 只依赖这一层。
//! - [`sched`]：每线程一个协作式调度器，负责就绪队列、阻塞/唤醒与作用域。
//! - [`task`]：任务与作用域的堆上表示，以及新任务启动栈的伪造。
//! - [`owner`]：owner 线程登记与跨线程唤醒队列（S4.0）。
//! - [`chan`]：有界通道的 `qlrt_chan_*` ABI（S4.0）。
//! - [`atomic`]：堆原子单元的 `qlrt_atomic_*` ABI（S4.0）。
//! - [`thread`]：受控阻塞 worker 的 `qlrt_thread_*` ABI（S4.0，S-10）。
//! - [`io`]：文件 I/O 的 `qlrt_io_*` ABI；Windows 上是 IOCP reactor，其它平台
//!   退化为同步实现（S4.3）。
//! - [`stack`]：固定大小 fiber 栈的分配、守卫 canary 与释放。
//! - [`switch`]：x86_64 Windows ABI 的上下文切换汇编。
//! - [`trap`]：可读的运行时陷阱（栈耗尽、死锁、双重 join 等）。
//!
//! # 裸机实现（`bare`，S5.1/S5.2）
//!
//! 同一组 `qlrt_task_*` / `qlrt_scope_*` 符号，由 [`bare`] 用静态池实现：
//! 无堆、无 OS、`PRIMASK` 临界区；S5.1 冻结 ABI 表面与状态机，`PendSV` 上下文
//! 切换在 S5.2 落地（S5.1 里任何需要真正切换的调用都会给出可读陷阱）。
//!
//! 方言文档与完整 ABI 语义见 `crates/ql-runtime/task.md`，设计冻结在
//! `docs/design/concurrency.md`（v1.3）。

#[cfg(feature = "hosted")]
pub(crate) mod abi;
#[cfg(feature = "hosted")]
pub(crate) mod atomic;
#[cfg(feature = "hosted")]
pub(crate) mod chan;
#[cfg(feature = "hosted")]
pub(crate) mod io;
#[cfg(feature = "hosted")]
pub(crate) mod owner;
#[cfg(feature = "hosted")]
pub(crate) mod sched;
#[cfg(feature = "hosted")]
pub(crate) mod stack;
#[cfg(feature = "hosted")]
pub(crate) mod switch;
#[cfg(feature = "hosted")]
pub(crate) mod task;
#[cfg(feature = "hosted")]
pub(crate) mod thread;
#[cfg(feature = "hosted")]
pub(crate) mod trap;

/// S4.2 受控阻塞 worker 的单元测试（`cargo test -p ql-runtime` 跑）。
#[cfg(all(test, feature = "hosted"))]
mod tests;

/// 裸机静态池调度器后端（S5.1 局面，S5.2 切换）。
#[cfg(feature = "bare")]
pub mod bare;

#[cfg(feature = "hosted")]
pub use abi::*;
#[cfg(feature = "hosted")]
pub use atomic::*;
#[cfg(feature = "hosted")]
pub use chan::*;
#[cfg(feature = "hosted")]
pub use sched::{RuntimeStats, live_task_count, stats};
#[cfg(feature = "hosted")]
pub use task::{QlScope, QlTask};
#[cfg(feature = "hosted")]
pub use thread::*;

#[cfg(feature = "bare")]
pub use bare::{QlScope, QlTask};
