//! 稳定 C-ABI：codegen 之后只依赖这里的符号与签名，内部实现可以自由演进。
//!
//! 所有入口都要求调用方是当前线程上的执行上下文；跨线程使用句柄属于未定义行为
//! （S0 是单线程 M:1，文档中明确禁止）。签名与语义见 `crates/ql-runtime/task.md`。
//!
//! 15 个 `qlrt_task_*` / `qlrt_scope_*` 入口的文档与签名由共享宏
//! `fiber/abi_macro.rs` 生成（与裸机 `fiber/bare/abi.rs` 逐字同源），本文件只写
//! 宿主特有的函数体，外加文件 I/O ABI（`qlrt_io_*`，v1.6 起 12 个符号）。

use super::io;
use super::sched;
use super::stack::DEFAULT_STACK_SIZE;
use super::task::{QlScope, QlTask, Thunk};

include!("abi_macro.rs");

// ---- 任务 ABI：15 个符号（文档与签名见 fiber/abi_macro.rs） ----

qlrt_task_abi!(usize; task_spawn = (thunk, env, env_size, out_size, stack_size) {
    let stack_size = if stack_size == 0 {
        DEFAULT_STACK_SIZE
    } else {
        stack_size
    };
    // SAFETY: 由调用方保证 env/thunk 有效；栈大小在 Stack::allocate 内钳制。
    unsafe { sched::spawn(thunk, env, env_size, out_size, stack_size, false) }
});

qlrt_task_abi!(usize; scope_spawn = (thunk, env, env_size, out_size, stack_size) {
    let stack_size = if stack_size == 0 {
        DEFAULT_STACK_SIZE
    } else {
        stack_size
    };
    // SAFETY: 同 qlrt_task_spawn；attach_to_scope 由 spawn 内部校验作用域存在。
    unsafe { sched::spawn(thunk, env, env_size, out_size, stack_size, true) }
});

qlrt_task_abi!(usize; task_join = (task) { unsafe { sched::join(task) } });
qlrt_task_abi!(usize; task_try_join = (task) { unsafe { sched::try_join(task) } });
qlrt_task_abi!(usize; task_result = (task) { unsafe { sched::result(task) } });
qlrt_task_abi!(usize; task_free = (task) { unsafe { sched::free(task) } });
qlrt_task_abi!(usize; task_cancel = (task) { unsafe { sched::cancel(task) } });
qlrt_task_abi!(usize; task_cancelled = (task) { unsafe { sched::cancelled(task) } });
qlrt_task_abi!(usize; task_detach = (task) { unsafe { sched::detach(task) } });
qlrt_task_abi!(usize; task_yield = { unsafe { sched::yield_now() } });
qlrt_task_abi!(usize; task_self = { sched::current() });
qlrt_task_abi!(usize; task_park = { unsafe { sched::park() } });
qlrt_task_abi!(usize; task_wake = (task) { unsafe { sched::wake(task) } });
qlrt_task_abi!(usize; scope_enter = { sched::scope_enter() });
qlrt_task_abi!(usize; scope_exit = (scope) {
    // SAFETY: 空句柄走统一的可读陷阱，不会解引用。
    unsafe { sched::scope_exit(scope) }
});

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

/// 大缓冲读的 worker 路由阈值（字节，ABI v1.6）：`qlrt_io_read` 的 capacity
/// 达到该值时读由受控阻塞 worker 执行、调用上下文 park 到完成；小缓冲仍走
/// IOCP inline 提交。`0` 表示禁用 worker 路径（全部 inline）。
///
/// 默认 1 MiB，可由 `QL_RT_IO_WORKER_THRESHOLD` 覆盖；同步兜底后端不使用该
/// 阈值（读本来就是同步的），但仍返回配置值，符号语义在两种构建下一致。
#[unsafe(no_mangle)]
pub extern "C" fn qlrt_io_worker_threshold() -> i64 {
    io::worker_read_threshold()
}

/// 已交给受控 worker 执行的大缓冲读次数（ABI v1.6，诊断/探针用）。
///
/// 同步兜底后端恒为 `0`（没有 worker 大读路径）。计数只在读**成功投递**到
/// worker 时递增，可用于测试与探针确认大缓冲确实走了 worker 路径。
#[unsafe(no_mangle)]
pub extern "C" fn qlrt_io_worker_reads() -> u64 {
    io::worker_reads()
}
