//! 裸机 fiber 后端（`--platform thumbv7m`，Cortex-M3）。
//!
//! # 范围（S5.1 执行环境 + S5.2 上下文切换）
//!
//! - 静态任务表（[`crate::foundation::task_table`]）与静态栈池
//!   （[`crate::foundation::stack_pool`]）：零堆、容量构建期固定；栈内存来自
//!   [`ql_stacks`] 里 `#[link_section = ".ql_stacks"]` 的静态 arena；
//! - 与宿主同源的调度状态机（[`crate::foundation::sched::SchedCore`]），
//!   保证 join / detach / scope 语义与 S0 完全一致；
//! - 稳定的 15 个 `qlrt_task_*` / `qlrt_scope_*` C-ABI 符号（见 [`abi`]），
//!   签名与 codegen 在 `thumbv7m` 上生成的声明逐字节对齐（宽度参数用 `u64`）；
//! - 初始栈帧布局与保存区（[`crate::foundation::switch_frame`]）与 Cortex-M3
//!   切换体（[`switch`]）：SVC 显式切换、PendSV 延迟切换、`bx lr` 异常返回换栈；
//! - 可重入 `PRIMASK` 临界区与 ISR 上下文诊断（[`crate::foundation::critical`]）。
//!
//! 退出码语义不变：任务体结束由切换体切走，根上下文 join 到结果后正常返回；
//! 契约违例（栈溢出、死锁、ISR 里跑 fiber、失效句柄）一律打印一行可读诊断后
//! 停住，不返回伪造结果、也不静默降级。
//!
//! # 静态分配
//!
//! 裸机没有堆：任务记录、就绪队列、作用域栈、栈池全部是 `static`。容量由
//! `build.rs` 从 `QL_BARE_STACK_SLOTS` / `QL_BARE_STACK_BYTES` /
//! `QL_BARE_TASK_SLOTS` / `QL_BARE_SCOPE_DEPTH` / `QL_BARE_ENV_BYTES` /
//! `QL_BARE_OUT_BYTES` 读入并生成本模块的常量（见构建脚本与 `plan.md` §3.3）。
//! 超出容量一律 fail-closed（trap），绝不回退到动态分配。
//!
//! # 中断与重入
//!
//! 调度器状态只在可重入的 `PRIMASK` 临界区里读写（[`sched::with_bare`]）；
//! 中断入口只允许 `qlrt_task_wake`，且唤醒不直接切栈——挂 PendSV，由异常返回
//! 时切换（B-03）。其余 ABI 入口在 ISR 里会给出 "must run in task context"
//! 诊断（B-04）。
//!
//! # 平台集成缺口
//!
//! [`switch::SVC_Handler`] / [`switch::PendSV_Handler`] 是强符号，但向量表由
//! 平台切片 `platform/bare/vectors.c` 提供（目前槽 11/14 仍指向
//! `Default_Handler`）。S5.2 的运行时侧已就位，端到端接线需要在平台切片把这两个
//! 槽改成 `SVC_Handler` / `PendSV_Handler`（本次改动范围只允许 `crates/ql-runtime`）。

#![allow(dead_code)]

pub(crate) mod abi;
mod ql_stacks;
mod sched;
mod switch;
mod trap;

// 构建期生成的池容量常量（`pub(crate) const`）。放在最前面，所有子模块共用。
include!(concat!(env!("OUT_DIR"), "/bare_config.rs"));

use crate::foundation::task_table::QlTask as TaskRecord;

/// ABI 句柄类型：指向静态任务表里的记录（与宿主同名，codegen 不感知实现）。
///
/// 句柄只在任务存活期间有效；记录被回收后指针不再指向有效槽位，
/// 运行时通过魔数与占用位拒绝失效句柄（见 `TaskTable::index_of`）。
pub type QlTask = TaskRecord<ENV_BYTES, OUT_BYTES>;

/// nursery 作用域句柄（不透明）。
///
/// 作用域的真实状态在调度器的作用域栈里；句柄只把 1-based 嵌套深度编码成
/// 伪指针（`depth as *mut QlScope`），**从不解引用**。这样裸机 ABI 与宿主
/// 的 `*mut QlScope` 类型表面一致，而 codegen 不需要知道句柄内部结构。
#[repr(C)]
pub struct QlScope {
    _private: [u8; 0],
}

pub use abi::*;

/// 裸机目标的 panic 处理器。
///
/// 放在运行时里，是为了让 `staticlib` 在完全 `no_std` 的 `thumbv7m-none-eabi`
/// 程序中也能独立链接（最终二进制不必再自带处理器）；宿主构建不启用 `bare`，
/// 因此不会与 std 的处理器冲突。仅对 `target_os = "none"` 生效，宿主上的
/// `--features bare` 类型检查不会命中它。
#[cfg(all(feature = "bare", target_os = "none"))]
#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    trap::panic_line(info)
}
