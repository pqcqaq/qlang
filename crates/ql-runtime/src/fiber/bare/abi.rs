//! 稳定的 `qlrt_task_*` / `qlrt_scope_*` C-ABI（裸机 `thumbv7m` 版本，15 个符号）。
//!
//! 符号名、参数顺序与宿主 `fiber/abi.rs` 完全一致（文档与签名由共享宏
//! `fiber/abi_macro.rs` 生成），codegen 不需要平台分支；唯一的差异是**宽度参数
//! 类型**：`thumbv7m` 的 IR 里这些参数声明为 `i64`（见
//! `tests/codegen/bare/pass/thumbv7m_platform.ll`），因此这里用 `u64` 而不是
//! 32 位目标上的 `usize`，避免 ABI 不匹配。
//!
//! 每个入口只做两件事：把指针/宽度参数翻译成任务表下标，然后把语义交给
//! [`super::sched`]；任何契约违例都由调度器给出与宿主一致的 `Display` 文案，
//! 再由陷阱层打印。所有函数都要求单核、同栈；跨核/跨线程调用是未定义行为。

use super::QlScope;
use super::sched;

use crate::foundation::task_table::Thunk;

/// 裸机任务句柄（指向静态任务表记录，宿主里是堆上的 `QlTask`）。
pub use super::QlTask;

include!("../abi_macro.rs");

// ---- 任务 ABI：15 个符号（文档与签名见 fiber/abi_macro.rs） ----

qlrt_task_abi!(u64; task_spawn = (thunk, env, env_size, out_size, stack_size) {
    unsafe { sched::spawn(thunk, env, env_size, out_size, stack_size, false) }
});
qlrt_task_abi!(u64; scope_spawn = (thunk, env, env_size, out_size, stack_size) {
    unsafe { sched::spawn(thunk, env, env_size, out_size, stack_size, true) }
});
qlrt_task_abi!(u64; task_join = (task) { unsafe { sched::join(task) } });
qlrt_task_abi!(u64; task_try_join = (task) { unsafe { sched::try_join(task) } });
qlrt_task_abi!(u64; task_result = (task) { unsafe { sched::result(task) } });
qlrt_task_abi!(u64; task_free = (task) { unsafe { sched::free(task) } });
qlrt_task_abi!(u64; task_cancel = (task) { unsafe { sched::cancel(task) } });
qlrt_task_abi!(u64; task_cancelled = (task) { unsafe { sched::cancelled(task) } });
qlrt_task_abi!(u64; task_detach = (task) { unsafe { sched::detach(task) } });
qlrt_task_abi!(u64; task_yield = { unsafe { sched::yield_now() } });
qlrt_task_abi!(u64; task_self = { unsafe { sched::current() } });
qlrt_task_abi!(u64; task_park = { unsafe { sched::park() } });
qlrt_task_abi!(u64; task_wake = (task) { unsafe { sched::wake(task) } });
qlrt_task_abi!(u64; scope_enter = { unsafe { sched::scope_enter() } });
qlrt_task_abi!(u64; scope_exit = (scope) { unsafe { sched::scope_exit(scope) } });
