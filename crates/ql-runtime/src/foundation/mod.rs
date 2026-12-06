#![allow(dead_code)]

//! 平台无关的裸机执行环境地基（S5.1）。
//!
//! 这一层刻意不依赖任何平台原语：没有 `static mut`、没有内联汇编、没有临界区、
//! 不做切换。它只做**纯逻辑**：
//!
//! - [`message`]：固定缓冲区陷阱文案；
//! - [`ring`]：固定容量 FIFO 就绪队列；
//! - [`stack_pool`]：静态 fiber 栈池（含金丝雀溢出检查）；
//! - [`task_table`]：静态任务记录表；
//! - [`sched`]：与宿主 `fiber::sched` 语义对齐的调度状态机。
//!
//! 因此它能在宿主 `cargo test` 下被完整单测（不需要交叉编译），而裸机后端
//! `fiber::bare` 只负责把静态池、临界区与 `PendSV` 接到这一层上。

pub(crate) mod message;
pub(crate) mod ring;
pub(crate) mod sched;
pub(crate) mod stack_pool;
pub(crate) mod task_table;
