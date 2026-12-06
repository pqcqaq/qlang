//! 裸机 fiber 后端（`--platform thumbv7m`，Cortex-M3）。
//!
//! # S5.1 范围
//!
//! 这里冻结的是**执行环境**，不是上下文切换本身：
//!
//! - 静态任务表（[`crate::foundation::task_table`]）与静态栈池
//!   （[`crate::foundation::stack_pool`]）：零堆、容量构建期固定；
//! - 与宿主同源的调度状态机（[`crate::foundation::sched::SchedCore`]），
//!   保证 join / detach / scope 语义与 S0 完全一致；
//! - 稳定的 15 个 `qlrt_task_*` / `qlrt_scope_*` C-ABI 符号（见 [`abi`]），
//!   签名与 codegen 在 `thumbv7m` 上生成的声明逐字节对齐（宽度参数用 `u64`）；
//! - 初始栈帧布局（[`switch`]）：S5.2 的 PendSV 直接消费，不需要再改 ABI。
//!
//! S5.1 **不实现** PendSV 上下文切换：任何需要真正切走当前上下文的 ABI 调用
//! 都会打印一行可读诊断并停住（见 [`switch::trap_switch`]），而不是返回错误
//! 结果或静默降级。`qlrt_task_spawn`、`qlrt_scope_enter`、`qlrt_task_cancel`、
//! `qlrt_task_wake` 等"不切换"的入口已经完整可用。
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
//! 调度器状态只在 `PRIMASK` 临界区内读写（[`sched::with_bare`]）。S5.1 没有
//! 可重入的中断入口，因此临界区不可嵌套；S5.2 引入 PendSV/SysTick 后必须把
//! [`sched::with_bare`] 改成可重入实现（保存/恢复 PRIMASK 位即可，已是当前做法）。

#![allow(dead_code)]

pub(crate) mod abi;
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
