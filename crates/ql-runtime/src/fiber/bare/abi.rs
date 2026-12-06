//! 稳定的 `qlrt_task_*` / `qlrt_scope_*` C-ABI（裸机 `thumbv7m` 版本，15 个符号）。
//!
//! 符号名、参数顺序与宿主 `fiber/abi.rs` 完全一致，codegen 不需要平台分支；
//! 唯一的差异是**宽度参数类型**：`thumbv7m` 的 IR 里这些参数声明为 `i64`
//! （见 `tests/codegen/bare/pass/thumbv7m_platform.ll`），因此这里用 `u64`
//! 而不是 32 位目标上的 `usize`，避免 ABI 不匹配。
//!
//! 每个入口只做两件事：把指针/宽度参数翻译成任务表下标，然后把语义交给
//! [`super::sched`]；任何契约违例都由调度器给出与宿主一致的 `Display` 文案，
//! 再由陷阱层打印。所有函数都要求单核、同栈；跨核/跨线程调用是未定义行为。

use super::sched;
use super::QlScope;

/// 裸机任务句柄（指向静态任务表记录，宿主里是堆上的 `QlTask`）。
pub use super::QlTask;

/// 创建 detached 任务并入就绪队列（不切换）；句柄归调用方，需 join + free。
///
/// `stack_size == 0` 使用构建期固定的静态栈槽（`QL_BARE_STACK_BYTES`）；
/// 非 0 且超过该容量的值直接 trap（裸机没有按任务动态栈）。
///
/// # Safety
///
/// `env_size > 0` 时 `env` 必须可读 `env_size` 字节；`thunk` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_spawn(
    thunk: extern "C" fn(*mut u8, *mut u8),
    env: *const u8,
    env_size: u64,
    out_size: u64,
    stack_size: u64,
) -> *mut QlTask {
    unsafe { sched::spawn(thunk, env, env_size, out_size, stack_size, false) }
}

/// 创建任务并挂到最内层 nursery 作用域；没有活动作用域时 trap。
///
/// # Safety
///
/// 同 [`qlrt_task_spawn`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_scope_spawn(
    thunk: extern "C" fn(*mut u8, *mut u8),
    env: *const u8,
    env_size: u64,
    out_size: u64,
    stack_size: u64,
) -> *mut QlTask {
    unsafe { sched::spawn(thunk, env, env_size, out_size, stack_size, true) }
}

/// 等待任务结束并返回结果缓冲；重复 join / 互相等待会 trap。
///
/// # Safety
///
/// `task` 必须来自 `qlrt_task_spawn` 且尚未释放。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_join(task: *mut QlTask) -> *mut u8 {
    unsafe { sched::join(task) }
}

/// 非阻塞查询任务是否已结束（不消费 join 状态）。
///
/// # Safety
///
/// 同 [`qlrt_task_join`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_try_join(task: *mut QlTask) -> bool {
    unsafe { sched::try_join(task) }
}

/// 结果缓冲指针；任务未结束时返回 null。
///
/// # Safety
///
/// 同 [`qlrt_task_join`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_result(task: *mut QlTask) -> *mut u8 {
    unsafe { sched::result(task) }
}

/// 释放已完成任务；挂靠 scope 的任务由 `qlrt_scope_exit` 负责。
///
/// # Safety
///
/// 释放后句柄不得再被使用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_free(task: *mut QlTask) {
    unsafe { sched::free(task) }
}

/// 设置协作式取消标志（不会中断正在运行的 fiber）。
///
/// # Safety
///
/// 同 [`qlrt_task_join`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_cancel(task: *mut QlTask) {
    unsafe { sched::cancel(task) }
}

/// 读取协作式取消标志；null 句柄返回 false。
///
/// # Safety
///
/// 同 [`qlrt_task_join`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_cancelled(task: *mut QlTask) -> bool {
    unsafe { sched::cancelled(task) }
}

/// 转后台：把任务所有权交给运行时，结果丢弃，结束后由运行时释放。
///
/// # Safety
///
/// `task` 必须是存活句柄；调用后句柄即失效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_detach(task: *mut QlTask) {
    unsafe { sched::detach(task) }
}

/// 协作式让出 CPU。裸机 S5.1：队列为空时是 no-op，否则 trap（S5.2 切换）。
///
/// # Safety
///
/// 必须在运行时上下文（根上下文或 fiber）中调用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_yield() {
    unsafe { sched::yield_now() }
}

/// 当前 fiber 句柄；根上下文（非 fiber 代码）返回 null。
///
/// # Safety
///
/// 无额外约束；返回的句柄只在本次执行期间有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_self() -> *mut QlTask {
    unsafe { sched::current() }
}

/// 挂起当前 fiber，直到被 `qlrt_task_wake` 唤醒；对根上下文是错误。
///
/// # Safety
///
/// 必须在 fiber 上调用；根上下文调用会 trap。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_park() {
    unsafe { sched::park() }
}

/// 唤醒被 park 的 fiber；对已完成任务是无操作。
///
/// # Safety
///
/// `task` 必须是存活句柄。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_wake(task: *mut QlTask) {
    unsafe { sched::wake(task) }
}

/// 打开一个 nursery 作用域（句柄编码嵌套深度，从不解引用）。
///
/// # Safety
///
/// 无额外约束；返回的句柄必须交给配对的 `qlrt_scope_exit`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_scope_enter() -> *mut QlScope {
    unsafe { sched::scope_enter() }
}

/// 关闭最内层作用域：按 spawn 顺序 join 并释放其内任务。
///
/// # Safety
///
/// `scope` 必须来自 `qlrt_scope_enter`、且是当前上下文最内层未关闭的作用域。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_scope_exit(scope: *mut QlScope) {
    unsafe { sched::scope_exit(scope) }
}
