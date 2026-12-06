//! S4.0：单线程 M:1 有栈 fiber 运行时地基 + ABI v1.3 的通道/原子/受控 worker。
//!
//! 分层：
//! - [`abi`]：稳定的 `qlrt_task_*` / `qlrt_scope_*` C-ABI；codegen 只依赖这一层。
//! - [`sched`]：每线程一个协作式调度器，负责就绪队列、阻塞/唤醒与作用域。
//! - [`task`]：任务与作用域的堆上表示，以及新任务启动栈的伪造。
//! - [`owner`]：owner 线程登记与跨线程唤醒队列（S4.0）。
//! - [`chan`]：有界通道的 `qlrt_chan_*` ABI（S4.0）。
//! - [`atomic`]：堆原子单元的 `qlrt_atomic_*` ABI（S4.0）。
//! - [`thread`]：受控阻塞 worker 的 `qlrt_thread_*` ABI（S4.0，S-10）。
//! - [`stack`]：固定大小 fiber 栈的分配、守卫 canary 与释放。
//! - [`switch`]：x86_64 Windows ABI 的上下文切换汇编。
//! - [`trap`]：可读的运行时陷阱（栈耗尽、死锁、双重 join 等）。
//!
//! 方言文档与完整 ABI 语义见 `crates/ql-runtime/task.md`，设计冻结在
//! `docs/design/concurrency.md`（v1.3）。

pub(crate) mod abi;
pub(crate) mod atomic;
pub(crate) mod chan;
pub(crate) mod owner;
pub(crate) mod sched;
pub(crate) mod stack;
pub(crate) mod switch;
pub(crate) mod task;
pub(crate) mod thread;
pub(crate) mod trap;

pub use abi::*;
pub use atomic::*;
pub use chan::*;
pub use sched::{RuntimeStats, live_task_count, stats};
pub use task::{QlScope, QlTask};
pub use thread::*;
