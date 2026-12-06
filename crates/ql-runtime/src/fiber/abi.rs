//! 稳定 C-ABI：codegen 之后只依赖这里的符号与签名，内部实现可以自由演进。
//!
//! 所有入口都要求调用方是当前线程上的执行上下文；跨线程使用句柄属于未定义行为
//! （S0 是单线程 M:1，文档中明确禁止）。签名与语义见 `crates/ql-runtime/task.md`。

use super::io;
use super::sched;
use super::stack::DEFAULT_STACK_SIZE;
use super::task::{QlScope, QlTask};

/// 创建任务并立即入就绪队列（不切换），句柄归调用方所有（detached）。
///
/// `thunk(env, out)` 在 fiber 上运行；`env` 会按 `env_size` 拷贝一份，`out` 是
/// 零初始化的 `out_size` 字节结果缓冲。`stack_size == 0` 使用默认 16 KiB。
/// 语句形式 `go` 请用 [`qlrt_scope_spawn`]（任务挂到 nursery，由 scope 负责 join）。
///
/// # Safety
///
/// `env` 在 `env_size > 0` 时必须可读；`thunk` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_spawn(
    thunk: extern "C" fn(*mut u8, *mut u8),
    env: *const u8,
    env_size: usize,
    out_size: usize,
    stack_size: usize,
) -> *mut QlTask {
    let stack_size = if stack_size == 0 {
        DEFAULT_STACK_SIZE
    } else {
        stack_size
    };
    // SAFETY: 由调用方保证 env/thunk 有效；栈大小在 Stack::allocate 内钳制。
    unsafe { sched::spawn(thunk, env, env_size, out_size, stack_size, false) }
}

/// 创建任务并挂到最内层 nursery 作用域：`qlrt_scope_exit` 时统一 join + free。
///
/// 这是语句形式 `go`（fire-and-forget，但受作用域约束）的入口。它不在最初约定的
/// 17 个 ABI 符号里，是为了让 `qlrt_task_spawn` 保持"句柄归调用方"的干净语义；
/// 句柄形式 `let t = go` 使用 `qlrt_task_spawn`。没有活动作用域时本调用直接 trap。
///
/// # Safety
///
/// 同 [`qlrt_task_spawn`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_scope_spawn(
    thunk: extern "C" fn(*mut u8, *mut u8),
    env: *const u8,
    env_size: usize,
    out_size: usize,
    stack_size: usize,
) -> *mut QlTask {
    let stack_size = if stack_size == 0 {
        DEFAULT_STACK_SIZE
    } else {
        stack_size
    };
    // SAFETY: 同 qlrt_task_spawn；attach_to_scope 由 spawn 内部校验作用域存在。
    unsafe { sched::spawn(thunk, env, env_size, out_size, stack_size, true) }
}

/// 等待任务结束并返回结果缓冲；重复 join 会 trap。
///
/// # Safety
///
/// `task` 必须来自 `qlrt_task_spawn` 且尚未释放。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_join(task: *mut QlTask) -> *mut u8 {
    unsafe { sched::join(task) }
}

/// 非阻塞查询任务是否已结束。
///
/// # Safety
///
/// 同 `qlrt_task_join`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_try_join(task: *mut QlTask) -> bool {
    unsafe { sched::try_join(task) }
}

/// 结果缓冲指针；任务未结束时返回 null。
///
/// # Safety
///
/// 同 `qlrt_task_join`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_result(task: *mut QlTask) -> *mut u8 {
    unsafe { sched::result(task) }
}

/// 释放已完成任务；scope 挂靠的任务由 scope 负责释放。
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
/// 同 `qlrt_task_join`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_cancel(task: *mut QlTask) {
    unsafe { sched::cancel(task) }
}

/// 读取协作式取消标志。
///
/// # Safety
///
/// 同 `qlrt_task_join`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_cancelled(task: *mut QlTask) -> bool {
    unsafe { sched::cancelled(task) }
}
/// 转后台：把任务所有权交给运行时，结果丢弃，结束后由运行时释放。
///
/// 这是 A-03 里 `try_join` 未完成分支、`cancel` 与 `std.task.detach` 共用的
/// 落点。已结束的任务在这里立即释放；未结束的任务从 nursery 摘除并标记
/// detached，之后**不得**再 join / free / cancel。
///
/// # Safety
///
/// `task` 必须是存活句柄；调用后句柄即失效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_task_detach(task: *mut QlTask) {
    unsafe { sched::detach(task) }
}

/// 协作式让出 CPU：当前 fiber 排到就绪队列尾部。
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
    sched::current()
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

/// 打开一个 nursery 作用域，其内 spawn 的任务在 `qlrt_scope_exit` 时统一 join。
///
/// # Safety
///
/// 无额外约束；返回的句柄必须交给配对的 `qlrt_scope_exit`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_scope_enter() -> *mut QlScope {
    sched::scope_enter()
}

/// 关闭最内层作用域：按 spawn 顺序 join 并释放其内任务。
///
/// # Safety
///
/// `scope` 必须来自 `qlrt_scope_enter`、且是当前上下文最内层未关闭的作用域。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_scope_exit(scope: *mut QlScope) {
    // SAFETY: 空句柄走统一的可读陷阱，不会解引用。
    unsafe { sched::scope_exit(scope) }
}

// ============================================================================
// 文件 I/O ABI（S4.3）
//
// 平台可用性（与 docs/design/concurrency.md 的 ABI 表一致）：
// - `hosted` + `windows` + `feature = "reactor"`：IOCP 真异步；
// - 其它 `hosted` 构建（Linux/macOS、或未启用 reactor）：同步实现，签名与
//   返回值语义不变，只是没有并发收益；
// - `bare`：没有这些符号（裸机 Plan P4 再议）。
//
// 错误编码：`-1` 失败，`-2` 操作被取消；成功是字节数（读 0 = EOF）或新位置。
// ============================================================================

/// 打开文件；`path` 是 NUL 结尾 UTF-16，`mode` 见 io::MODE_*。
///
/// # Safety
///
/// `path` 必须是有效的 NUL 结尾 UTF-16 串；返回的句柄必须交给 `qlrt_io_close`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_open(path: *const u16, mode: i32) -> *mut u8 {
    // SAFETY: 契约转交给 io::open（内部校验路径与模式）。
    unsafe { io::open(path, mode) }
}

/// 异步读：返回字节数（0 = EOF）、`-1` 失败或 `-2` 取消。
///
/// # Safety
///
/// `file` 来自 `qlrt_io_open`；`buffer` 可写 `capacity` 字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_read(file: *mut u8, buffer: *mut u8, capacity: i64) -> i64 {
    // SAFETY: 契约转交给 io::read（内部校验句柄）。
    unsafe { io::read(file, buffer, capacity) }
}

/// 异步写：返回写入字节数、`-1` 失败或 `-2` 取消。
///
/// # Safety
///
/// `file` 来自 `qlrt_io_open`；`buffer` 可读 `length` 字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_write(file: *mut u8, buffer: *const u8, length: i64) -> i64 {
    // SAFETY: 契约转交给 io::write。
    unsafe { io::write(file, buffer, length) }
}

/// seek：`whence` 0/1/2 = 起点/当前/末尾；返回新位置，`-1` 失败。
///
/// # Safety
///
/// `file` 来自 `qlrt_io_open`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_seek(file: *mut u8, offset: i64, whence: i32) -> i64 {
    // SAFETY: 契约转交给 io::seek。
    unsafe { io::seek(file, offset, whence) }
}

/// 文件大小；`-1` 失败。
///
/// # Safety
///
/// `file` 来自 `qlrt_io_open`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_size(file: *mut u8) -> i64 {
    // SAFETY: 契约转交给 io::size。
    unsafe { io::size(file) }
}

/// 把缓冲刷到磁盘；0 成功，`-1` 失败。
///
/// # Safety
///
/// `file` 来自 `qlrt_io_open`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_flush(file: *mut u8) -> i64 {
    // SAFETY: 契约转交给 io::flush。
    unsafe { io::flush(file) }
}

/// 该文件对象上在途的 I/O 数量（诊断/测试用；同步兜底恒为 0）。
///
/// # Safety
///
/// `file` 来自 `qlrt_io_open`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_pending(file: *mut u8) -> i64 {
    // SAFETY: 契约转交给 io::pending。
    unsafe { io::pending(file) }
}

/// 取消该句柄上全部在途 I/O；被取消的操作以 `-2` 完成。0 成功，`-1` 失败。
///
/// # Safety
///
/// `file` 来自 `qlrt_io_open`。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_cancel(file: *mut u8) -> i64 {
    // SAFETY: 契约转交给 io::cancel。
    unsafe { io::cancel(file) }
}

/// 关闭并释放文件对象；仍有在途 I/O 时是程序错误（可读陷阱）。
///
/// # Safety
///
/// `file` 来自 `qlrt_io_open` 且尚未关闭；之后不得再使用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_io_close(file: *mut u8) -> i64 {
    // SAFETY: 契约转交给 io::close。
    unsafe { io::close(file) }
}

/// 后端种类：1 = IOCP reactor，0 = 同步兜底。
#[unsafe(no_mangle)]
pub extern "C" fn qlrt_io_backend() -> i32 {
    io::backend_kind()
}
