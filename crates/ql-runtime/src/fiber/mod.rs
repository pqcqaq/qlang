//! S0：单线程 M:1 有栈 fiber 运行时地基。
//!
//! 分层：
//! - [`abi`]：稳定的 `qlrt_task_*` / `qlrt_scope_*` C-ABI；codegen 只依赖这一层。
//! - [`sched`]：每线程一个协作式调度器，负责就绪队列、阻塞/唤醒与作用域。
//! - [`task`]：任务与作用域的堆上表示，以及新任务启动栈的伪造。
//! - [`stack`]：固定大小 fiber 栈的分配、守卫 canary 与释放。
//! - [`switch`]：x86_64 Windows ABI 的上下文切换汇编。
//! - [`trap`]：可读的运行时陷阱（栈耗尽、死锁、双重 join 等）。
//!
//! 方言文档与完整 ABI 语义见 `crates/ql-runtime/task.md`。

pub(crate) mod abi;
pub(crate) mod sched;
pub(crate) mod stack;
pub(crate) mod switch;
pub(crate) mod task;
pub(crate) mod trap;

pub use abi::*;
pub use sched::{RuntimeStats, live_task_count, stats};
pub use task::{QlScope, QlTask};
