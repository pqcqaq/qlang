//! 裸机调度后端（S5.1）：一个静态调度器实例 + `qlrt_*` ABI 的语义适配。
//!
//! # 不变量
//!
//! 1. **单实例**：整个裸机程序只有一个调度器 [`BARE`]；所有任务记录、就绪队列、
//!    作用域栈、栈池都在这一个 `static mut` 里（不分配堆，也不允许第二个调度器）。
//! 2. **临界区**：所有对 [`BARE`] 的读写都在 [`with_bare`] 的 `PRIMASK` 临界区
//!    内完成；S5.1 没有中断入口，因此临界区不可嵌套（`with_bare` 内部不再调用
//!    `with_bare`，需要复用状态时直接传 `&mut BareState`）。
//! 3. **切换即陷阱**：任何需要真正切换上下文的分支在 S5.1 都进入
//!    [`switch::trap_switch`]；不静默丢弃就绪任务，也不返回伪造的结果。
//! 4. **栈所有权**：栈槽在 spawn 时从静态池申请、在 free / detach 完成后归还；
//!    `reap_finished` 的延迟回收由 S5.2 的切换路径调用（不能释放正在使用的栈）。
//!
//! # 与宿主的语义对齐
//!
//! ABI 层只做"参数宽度 → 内部索引"的翻译，语义（join 唯一等待者、scope 顺序、
//! detach 所有权、cancel 协作位、死锁诊断）全部复用
//! [`crate::foundation::sched::SchedCore`]，与宿主 S0 实现逐条对应，错误文案也
//! 来自同一份 `Display`。

use core::ptr;

use crate::foundation::sched::{JoinOutcome, SchedCore, SchedError, ScopeHandle, SwitchPlan};
use crate::foundation::stack_pool::StackPool;
use crate::foundation::task_table::QlTask;

use super::switch;
use super::trap;
use super::{ENV_BYTES, OUT_BYTES, SCOPE_DEPTH, STACK_BYTES, STACK_SLOTS, TASK_SLOTS};

/// 裸机任务记录（`env`/`out` 缓冲大小构建期固定）。
pub(crate) type BareTask = QlTask<ENV_BYTES, OUT_BYTES>;

/// 裸机调度器：状态机 + 静态栈池。
pub(crate) struct BareState {
    sched: SchedCore<TASK_SLOTS, ENV_BYTES, OUT_BYTES, SCOPE_DEPTH>,
    pool: StackPool<STACK_BYTES, STACK_SLOTS>,
}

impl BareState {
    /// 全部字段都是 `const fn` 构造，因此可以放在 `static` 初始化里。
    const fn new() -> Self {
        Self {
            sched: SchedCore::new(),
            pool: StackPool::new(),
        }
    }
}

/// 唯一的裸机调度器实例。
///
/// SAFETY：单核裸机；所有访问都经过 [`with_bare`]（`PRIMASK` 临界区）。
/// S5.2 接入 PendSV/SysTick 后，中断入口必须同样先关中断再取 `&mut`。
static mut BARE: BareState = BareState::new();

/// 在 `PRIMASK` 临界区里访问调度器状态。
///
/// 返回值是闭包的返回值；闭包内不得再次调用 [`with_bare`]（会提前开中断，
/// S5.1 的契约是"临界区不可嵌套"，S5.2 会把它改成可重入计数器）。
pub(crate) fn with_bare<R>(f: impl FnOnce(&mut BareState) -> R) -> R {
    let primask = interrupt_disable();
    // SAFETY: 见模块不变量 2；`addr_of_mut!` 避免创建 `static mut` 的引用别名。
    let state = unsafe { &mut *ptr::addr_of_mut!(BARE) };
    let result = f(state);
    interrupt_restore(primask);
    result
}

/// 关中断并返回进入前的 PRIMASK 值（bit0 = 原来是否已关中断）。
#[inline]
fn interrupt_disable() -> u32 {
    #[cfg(target_arch = "arm")]
    {
        let primask: u32;
        unsafe {
            core::arch::asm!("mrs {0}, PRIMASK", out(reg) primask, options(nomem, nostack));
            core::arch::asm!("cpsid i", options(nomem, nostack));
        }
        primask
    }
    #[cfg(not(target_arch = "arm"))]
    {
        0
    }
}

/// 恢复到 [`interrupt_disable`] 之前的 PRIMASK 状态。
#[inline]
fn interrupt_restore(primask: u32) {
    #[cfg(target_arch = "arm")]
    {
        if primask & 1 == 0 {
            unsafe {
                core::arch::asm!("cpsie i", options(nomem, nostack));
            }
        }
    }
    #[cfg(not(target_arch = "arm"))]
    {
        let _ = primask;
    }
}

/// `u64` 宽度参数 → `usize`；超出目标指针宽度直接 trap（不截断）。
fn usize_from_u64(value: u64, what: &'static str) -> usize {
    match usize::try_from(value) {
        Ok(value) => value,
        Err(_) => trap::trap(what),
    }
}

/// 句柄 → 任务表下标（null / 失效句柄的不同文案由状态机给出）。
fn require_index(state: &BareState, task: *mut BareTask) -> u16 {
    match state.sched.require(task) {
        Ok(index) => index,
        Err(error) => trap::trap_error(&error),
    }
}

// ---- 任务生命周期 ----

/// 创建任务：从静态栈池拿一个栈槽、写好初始栈帧、登记进任务表（不切换）。
///
/// `stack_size` 是宿主的 ABI 参数；裸机栈容量是构建期常量，只接受 `0`（默认）
/// 或不超过 `QL_BARE_STACK_BYTES` 的值，超限直接 trap 而不是静默钳制。
pub(crate) unsafe fn spawn(
    thunk: extern "C" fn(*mut u8, *mut u8),
    env: *const u8,
    env_size: u64,
    out_size: u64,
    stack_size: u64,
    attach_to_scope: bool,
) -> *mut BareTask {
    if stack_size != 0 && stack_size > STACK_BYTES as u64 {
        trap::trap_text(
            "qlrt_task_spawn: stack_size exceeds QL_BARE_STACK_BYTES of the bare static stack pool",
        );
    }
    let env_size = usize_from_u64(env_size, "qlrt_task_spawn: env_size does not fit usize");
    let out_size = usize_from_u64(out_size, "qlrt_task_spawn: out_size does not fit usize");
    with_bare(|state| {
        // SAFETY: 栈池只在临界区内访问，S5.1 无中断入口；`slot` 是本调度器独占的。
        let slot = match state.pool.acquire() {
            Some(slot) => slot,
            None => trap::trap_error(&SchedError::StackPoolExhausted {
                capacity: STACK_SLOTS,
            }),
        };
        let top = state.pool.end(slot);
        // SAFETY: `top` 是刚申请的静态栈槽顶部（16 字节对齐、至少 STACK_BYTES 字节）。
        let initial_sp = unsafe { switch::init_task_stack(top, qlrt_task_body as usize) };
        // SAFETY: `initial_sp` 指向刚初始化、尚不可达的栈帧；`slot` 已从池中独占。
        // SAFETY: `initial_sp` 指向刚初始化、尚不可达的栈帧；`slot` 已从池中独占。
        match unsafe {
            state.sched.spawn(
                thunk,
                env,
                env_size,
                out_size,
                slot.index(),
                initial_sp,
                attach_to_scope,
            )
        } {
            // 失败时栈槽不归还：trap 是不可恢复的，状态机保持可诊断的一致快照。
            Ok(index) => state.sched.task_ptr(index),
            Err(error) => trap::trap_error(&error),
        }
    })
}

/// 阻塞 join：已完成立即返回结果缓冲；需要阻塞时 S5.1 无法切换 → trap。
pub(crate) unsafe fn join(task: *mut BareTask) -> *mut u8 {
    loop {
        let step = with_bare(|state| {
            let index = require_index(state, task);
            // SAFETY: `index` 由 `require` 从本调度器任务表解析得到，仍在本临界区内。
            state.sched.join(index)
        });
        match step {
            Ok(JoinOutcome::Ready(out)) => return out,
            // 根上下文在 suspend 里消费了唤醒许可：不阻塞，重试一次。
            Ok(JoinOutcome::Blocked(SwitchPlan::Stay)) => continue,
            Ok(JoinOutcome::Blocked(plan)) => switch::trap_switch(plan),
            Err(error) => trap::trap_error(&error),
        }
    }
}

/// 非阻塞查询；null / 失效句柄按"无效句柄"trap（与宿主 `try_join` 一致）。
pub(crate) unsafe fn try_join(task: *mut BareTask) -> bool {
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`。
        state.sched.try_join(index)
    })
}

/// 结果缓冲指针；任务未完成返回 null（state 层已保证）。
pub(crate) unsafe fn result(task: *mut BareTask) -> *mut u8 {
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`。
        state.sched.result(index)
    })
}

/// 释放已完成任务的句柄与静态缓冲，并把栈槽归还静态池。
pub(crate) unsafe fn free(task: *mut BareTask) {
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`；返回的栈槽已经不再被任何 fiber 使用。
        match state.sched.free(index) {
            Ok(Some(slot)) => {
                let _ = state.pool.release_index(slot);
            }
            Ok(None) => {}
            Err(error) => trap::trap_error(&error),
        }
    })
}

/// 转后台：已完成立即回收；未完成标记 detached（完成后由延迟回收处理）。
pub(crate) unsafe fn detach(task: *mut BareTask) {
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`。
        match state.sched.detach(index) {
            Ok(Some(slot)) => {
                let _ = state.pool.release_index(slot);
            }
            Ok(None) => {}
            Err(error) => trap::trap_error(&error),
        }
    })
}

/// 置协作式取消位（不中断正在运行的 fiber）。
pub(crate) unsafe fn cancel(task: *mut BareTask) {
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`。
        if let Err(error) = state.sched.cancel(index) {
            trap::trap_error(&error);
        }
    })
}

/// 读取取消位；null 句柄返回 false（`std.task.cancelled` 在根上下文即如此）。
pub(crate) unsafe fn cancelled(task: *mut BareTask) -> bool {
    if task.is_null() {
        return false;
    }
    with_bare(|state| {
        let index = require_index(state, task);
        state.sched.is_cancelled(index)
    })
}

/// 当前 fiber 句柄；根上下文返回 null。
pub(crate) unsafe fn current() -> *mut BareTask {
    with_bare(|state| state.sched.current_ptr())
}

// ---- 调度决策（S5.1 只接受 Stay） ----

/// 当前 fiber 让出：S5.1 根上下文空队列时是 no-op，其余情况 trap。
pub(crate) unsafe fn yield_now() {
    let step = with_bare(|state| {
        // SAFETY: 在临界区内调用；`yield_now` 只读/更新本调度器状态。
        state.sched.yield_now()
    });
    match step {
        Ok(SwitchPlan::Stay) => {}
        Ok(plan) => switch::trap_switch(plan),
        Err(error) => trap::trap_error(&error),
    }
}

/// 挂起当前 fiber：S5.1 无法真正切换 → trap（根上下文是 `ParkRoot` 语义错误）。
pub(crate) unsafe fn park() {
    let step = with_bare(|state| {
        // SAFETY: 同 `yield_now`。
        state.sched.park()
    });
    match step {
        Ok(SwitchPlan::Stay) => {}
        Ok(plan) => switch::trap_switch(plan),
        Err(error) => trap::trap_error(&error),
    }
}

/// 唤醒被 park/join 的任务：只改状态、入就绪队列，不需要切换。
pub(crate) unsafe fn wake(task: *mut BareTask) {
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`。
        if let Err(error) = state.sched.wake(index) {
            trap::trap_error(&error);
        }
    })
}

// ---- nursery 作用域 ----

/// 打开一层作用域，返回编码了嵌套深度的伪句柄。
pub(crate) unsafe fn scope_enter() -> *mut super::QlScope {
    with_bare(|state| {
        // SAFETY: 同 `yield_now`。
        match state.sched.scope_enter() {
            Ok(handle) => handle.depth() as usize as *mut super::QlScope,
            Err(error) => trap::trap_error(&error),
        }
    })
}

/// 关闭最内层作用域：已完成的任务直接回收栈槽；未完成的任务在 S5.1 无法
/// 阻塞 join，给出明确 trap（S5.2 在同一位置逐个 join）。
pub(crate) unsafe fn scope_exit(scope: *mut super::QlScope) {
    let depth = scope as usize;
    if depth == 0 || depth > u16::MAX as usize {
        trap::trap_error(&SchedError::NullScopeHandle);
    }
    let handle = ScopeHandle::from_depth(depth as u16);
    with_bare(|state| {
        // SAFETY: 句柄编码的是本调度器作用域栈里的深度。
        match state.sched.scope_exit(handle) {
            Ok(mut exit) => {
                while let Some(slot) = exit.released.pop_front() {
                    let _ = state.pool.release_index(slot);
                }
                if !exit.pending.is_empty() {
                    switch::trap_pending_scope(exit.pending.len());
                }
            }
            Err(error) => trap::trap_error(&error),
        }
    })
}

// ---- 新 fiber 入口（S5.2 PendSV 恢复初始帧后进入这里） ----

/// 新 fiber 的第一条 Rust 指令。
///
/// 进入时必须满足：`current` 是本 fiber、PSP 指向它的静态栈、PRIMASK 已由
/// 切换路径恢复。函数体调用 `thunk(env, out)`，结束时把任务标成 Done 并唤醒
/// joiner —— 随后的切换在 S5.1 是 trap，S5.2 由 PendSV 完成。
pub(crate) unsafe extern "C" fn qlrt_task_body() -> ! {
    let (thunk, env, out) = with_bare(|state| {
        let current = state.sched.current();
        if current == crate::foundation::task_table::NO_TASK {
            trap::trap_text("qlrt_task_body: entered without a current fiber");
        }
        // SAFETY: `current` 是当前 fiber 在任务表里的下标。
        let record = state.sched.record(current);
        let thunk = match record.thunk {
            Some(thunk) => thunk,
            None => trap::trap_text("qlrt_task_body: fiber has no entry thunk"),
        };
        // `as_ptr() as *mut u8`：out 缓冲在任务结束前不会被别人访问；这里只是把
        // 临时借用的 `&record` 转回 raw pointer，真正写入发生在用户 thunk 里。
        (
            thunk,
            record.env.as_ptr() as *mut u8,
            record.out.as_ptr() as *mut u8,
        )
    });
    // 用户代码在临界区之外运行（thunk 自己可以调用 qlrt_* ABI）。
    thunk(env, out);
    // 任务体结束：Done + 唤醒 joiner（S5.2 在这里真正切走；S5.1 明确 trap）。
    with_bare(|state| {
        // SAFETY: 当前 fiber 正在退出，状态机仍持有它的记录。
        let plan = state.sched.finish_current();
        match plan {
            Ok(SwitchPlan::Stay) => {
                trap::trap_text("qlrt_task_body: finish with a Stay switch plan (internal error)")
            }
            Ok(plan) => switch::trap_switch(plan),
            Err(error) => trap::trap_error(&error),
        }
    })
}
