//! 裸机调度后端（S5.1 状态机 + S5.2 Cortex-M3 真上下文切换）。
//!
//! # 不变量
//!
//! 1. **单实例**：整个裸机程序只有一个调度器 [`BARE`]；所有任务记录、就绪队列、
//!    作用域栈、栈池都在这一个 `static mut` 里（不分配堆，也不允许第二个调度器）。
//! 2. **可重入临界区**：所有对 [`BARE`] 的读写都在 [`with_bare`] 里完成。S5.2 起
//!    临界区可嵌套（[`CriticalDepth`] 计数、只有最外层真正 `cpsid`/恢复
//!    `PRIMASK`），因为切换路径会在同一操作里先后经过"延迟回收""装切换槽位"
//!    等多个临界区层级，中断入口也要在自己的临界区里改就绪环。
//! 3. **切换点是显式的**：[`perform_switch`] 是唯一真正换栈的地方。它在临界区里
//!    完成"采样水位 → 延迟回收 → 装目标槽位"，然后**保持关中断**执行 `svc`：
//!    安装与触发之间不能有中断插入（否则中断可能改写 `SWITCH_SLOTS`，让稍后的
//!    `svc` 切到错误目标）。目标上下文在异常返回时按自己保存的 `PRIMASK` 恢复。
//! 4. **ISR 只允许 wake**：其余 ABI 入口在异常上下文里直接 trap
//!    （[`IsrContextError`] 文案），因为 ISR 的栈是异常栈，跑 fiber 或切栈会破坏
//!    上下文。`qlrt_task_wake` 在 ISR 里不直接切栈：它把被打断的 fiber 放回就绪
//!    环，然后挂 PendSV，由异常返回时的 PendSV 完成换栈（B-03 的延迟切换）。
//! 5. **栈所有权**：栈槽在 spawn 时从静态池申请；任务结束（finish）后进入
//!    延迟回收环，由下一次 [`perform_switch`] 在"当前上下文仍可安全释放自己
//!    栈槽"的时机归还（金丝雀检查失败即 trap）；`free` / detach 完成后立即归还。
//!
//! # 与宿主的语义对齐
//!
//! ABI 层只做"参数宽度 → 内部索引"的翻译，语义（join 唯一等待者、scope 顺序、
//! detach 所有权、cancel 协作位、死锁诊断）全部复用
//! [`crate::foundation::sched::SchedCore`]，与宿主 S0 实现逐条对应，错误文案也
//! 来自同一份 `Display`。

use core::ptr;

use crate::foundation::critical::{CriticalDepth, IsrContextError, is_interrupt_context};
use crate::foundation::sched::{
    JoinOutcome, ReapItem, SchedCore, SchedError, ScopeExit, ScopeHandle, SwitchPlan,
};
use crate::foundation::stack_pool::{StackHandle, StackPool};
use crate::foundation::switch_frame::{self, SOFTWARE_SAVE_AREA_BYTES};
use crate::foundation::task_table::{NO_SCOPE, NO_STACK, NO_TASK, QlTask, Thunk};

use super::switch;
use super::trap;
use super::{ENV_BYTES, OUT_BYTES, SCOPE_DEPTH, STACK_BYTES, STACK_SLOTS, TASK_SLOTS};

/// 裸机任务记录（`env`/`out` 缓冲大小构建期固定）。
pub(crate) type BareTask = QlTask<ENV_BYTES, OUT_BYTES>;

/// 采样 SP 时额外预留的余量：从采样点到 `svc` 之间还有几层调用帧（`raise`），
/// 以及切换体在 SP 之下再放 40 字节保存区。宁可把水位估算得比实际深一点，
/// 也不放过已经越过金丝雀边界的 fiber。
const STACK_SWITCH_MARGIN: usize = SOFTWARE_SAVE_AREA_BYTES + 16;

/// 裸机调度器：状态机 + 静态栈池（S5.3b 起每槽带一段 MPU 守卫带）。
pub(crate) struct BareState {
    sched: SchedCore<TASK_SLOTS, ENV_BYTES, OUT_BYTES, SCOPE_DEPTH>,
    pool: StackPool<STACK_BYTES, STACK_SLOTS, { super::ql_stacks::GUARD_BYTES }>,
}

impl BareState {
    /// 全部字段都是 `const fn` 构造，因此可以放在 `static` 初始化里。
    const fn new() -> Self {
        Self {
            sched: SchedCore::new(),
            // 栈内存是 `.ql_stacks` 段里的静态 arena（见 `ql_stacks`），池只保存
            // 指针与占用位图。
            pool: StackPool::new(super::ql_stacks::arena_base()),
        }
    }
}

/// 唯一的裸机调度器实例。
///
/// SAFETY：单核裸机；所有访问都经过 [`with_bare`]（`PRIMASK` 临界区）。
static mut BARE: BareState = BareState::new();

/// 可重入临界区的嵌套状态。
///
/// SAFETY：只在 `PRIMASK=1` 时推进/回退；单核上不存在并发写。
static mut CRITICAL: CriticalDepth = CriticalDepth::new();

/// 读当前 `PRIMASK`（bit0 = 是否屏蔽可配置优先级中断）。
#[inline]
fn read_primask() -> u32 {
    #[cfg(target_arch = "arm")]
    {
        let primask: u32;
        // SAFETY: 只读特殊寄存器。
        unsafe { core::arch::asm!("mrs {0}, PRIMASK", out(reg) primask, options(nomem, nostack)) };
        primask
    }
    #[cfg(not(target_arch = "arm"))]
    {
        0
    }
}

/// 直接写 `PRIMASK`（调用方负责只写 bit0 语义）。
#[inline]
fn write_primask(value: u32) {
    #[cfg(target_arch = "arm")]
    {
        // SAFETY: `PRIMASK` 只有 bit0 有效；写 0 开中断、写 1 关中断。
        unsafe { core::arch::asm!("msr PRIMASK, {0}", in(reg) value & 1, options(nomem, nostack)) };
    }
    #[cfg(not(target_arch = "arm"))]
    {
        let _ = value;
    }
}

/// 当前是否在异常/中断处理里（读 IPSR 低 9 位）。
#[inline]
fn in_isr() -> bool {
    #[cfg(target_arch = "arm")]
    {
        let ipsr: u32;
        // SAFETY: 只读特殊寄存器。
        unsafe { core::arch::asm!("mrs {0}, IPSR", out(reg) ipsr, options(nomem, nostack)) };
        is_interrupt_context(ipsr)
    }
    #[cfg(not(target_arch = "arm"))]
    {
        false
    }
}

/// B-04：只允许任务上下文调用；ISR 里调用直接给可读诊断并停住。
fn require_task_context(operation: &'static str) {
    if in_isr() {
        trap::trap_error(&IsrContextError::new(operation));
    }
}

/// 在可重入的 `PRIMASK` 临界区里访问调度器状态。
///
/// 只有最外层进入时真正关中断并记录进入前的 `PRIMASK`；嵌套层只加计数，退出时
/// 也只有最外层恢复中断状态（否则会把外层临界区撕开）。
pub(crate) fn with_bare<R>(f: impl FnOnce(&mut BareState) -> R) -> R {
    let primask = read_primask();
    // SAFETY: 单核；depth 只在关中断状态下推进/回退，中断与另一个上下文看不到
    // 中间态。`addr_of_mut!` 避免为 `static mut` 建立 `&mut` 别名。
    let outermost = unsafe { (*ptr::addr_of_mut!(CRITICAL)).enter(primask) };
    if outermost {
        write_primask(1);
    }
    // SAFETY: 见模块不变量 2；闭包内不得再次切换上下文（切换只在
    // [`perform_switch`] 里发生，而它不在闭包内调用）。
    let state = unsafe { &mut *ptr::addr_of_mut!(BARE) };
    let result = f(state);
    // SAFETY: 与 enter 配对；计数不为 0 时才有恢复信号。
    let restore = unsafe { (*ptr::addr_of_mut!(CRITICAL)).exit() };
    if let Some(saved) = restore {
        write_primask(saved);
    }
    result
}

/// 当前线程/异常的栈指针采样。
///
/// 显式 `mov r0, sp` 而不是取局部变量地址：编译器可能把局部变量放在寄存器里，
/// 那样采样值就不是真正的栈顶了。
#[inline]
fn sample_sp() -> usize {
    #[cfg(target_arch = "arm")]
    {
        let sp: usize;
        // SAFETY: 只读栈指针寄存器。
        unsafe { core::arch::asm!("mov {0}, sp", out(reg) sp, options(nomem, nostack)) };
        sp
    }
    #[cfg(not(target_arch = "arm"))]
    {
        0
    }
}

/// 读当前进程栈指针（`PSP`）。
///
/// 只有 handler 模式（ISR）里采样被打断 fiber 的栈水位时才用它：任务上下文里
/// fiber 自己就跑在 `PSP` 上，而 `mrs sp` 读到的本来就是它（见 [`sample_sp`]）。
#[inline]
fn sample_psp() -> usize {
    #[cfg(target_arch = "arm")]
    {
        let sp: usize;
        // SAFETY: 只读栈指针寄存器。
        unsafe { core::arch::asm!("mrs {0}, psp", out(reg) sp, options(nomem, nostack)) };
        sp
    }
    #[cfg(not(target_arch = "arm"))]
    {
        0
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

// ---- 切换路径 ----

/// 把已完成任务占用的栈槽真正归还池子（延迟回收的"执行端"）。
///
/// 释放时机必须在切换路径上：任务结束那一刻它自己的栈还是活动栈，不能当场
/// 归还（切换体还要在它上面写保存区）。下一次 [`perform_switch`] 里当前上下文
/// 已经确定要离开，才安全回收。
fn drain_reaping(state: &mut BareState) {
    loop {
        let Some(item) = state.sched.reap_finished() else {
            break;
        };
        let slot = match item {
            ReapItem::Stack(slot) | ReapItem::RecordAndStack(slot) => slot,
            ReapItem::Record | ReapItem::Nothing => continue,
        };
        // 金丝雀被写坏 = fiber 跑穿了自己的栈槽；归还一个已损坏的栈只会把下一次
        // 任务也污染，所以直接 trap 并保留现场。
        if let Err(error) = state.pool.release_index(slot) {
            trap::trap_error(&error);
        }
    }
}

/// 采样即将离开的 fiber 的栈水位，并返回它的保存区地址槽（根上下文返回 null）。
///
/// 水位是"快溢出"的早期信号：SP 已经落进金丝雀区或越过槽顶时直接按栈溢出 trap，
/// 而不是等释放时的金丝雀检查（那时栈已经被踩坏了）。
fn prepare_outgoing(state: &mut BareState, previous: u16) -> *mut *mut u8 {
    if previous == NO_TASK {
        return ptr::null_mut();
    }
    let stack_slot = state.sched.record(previous).stack_slot;
    if stack_slot != NO_STACK {
        // R1（S5.3b1）：本函数也会被 `install_deferred_preemption` 在 ISR 里调用，
        // 此时 handler 模式的 `sp` 是异常栈（MSP），不是被打断 fiber 的栈；拿它
        // 当 fiber 水位会落到栈槽之外并误报 `bare-metal stack overflow`（实测
        // 0x20003c7c），而 ISR 唤醒场景恰好必经这里。ISR 上下文的正确采样源是
        // 被打断线程的 `PSP`（异常入口的硬件帧压在其下，由 `switch_frame` 还原）。
        let sampled = switch_frame::outgoing_sp_sample(sample_sp(), sample_psp(), in_isr());
        let touched = sampled.saturating_sub(STACK_SWITCH_MARGIN);
        let handle = StackHandle::from_index(stack_slot);
        if let Err(error) = state.pool.observe_sp(handle, touched) {
            trap::trap_error(&error);
        }
    }
    state.sched.sp_slot(previous)
}

/// 真正执行一次上下文切换。
///
/// 流程（全部在关中断状态下完成到"触发"为止）：
/// 1. 采样当前 fiber 的栈水位（只对 fiber；根上下文没有栈槽）；
/// 2. 回收已完成任务的栈槽；
/// 3. 把目标保存区地址装进 [`switch::SWITCH_SLOTS`]（fiber 取其记录里的保存区；
///    根取静态保存区）；
/// 4. 保持 `PRIMASK=1` 执行 `svc`——安装与触发之间不允许中断插入；
/// 5. 本上下文被切回来后恢复进入前的 `PRIMASK`，再记录一次 `resume_context`。
fn perform_switch(plan: SwitchPlan) {
    if matches!(plan, SwitchPlan::Stay) {
        return;
    }
    let caller_primask = read_primask();
    write_primask(1);
    // SAFETY: 单核；`PRIMASK=1` 期间不会再有别的上下文访问 BARE。这个块里只做
    // 状态读取/更新与槽位安装，不调用任何可能切换的函数。
    unsafe {
        let state = &mut *ptr::addr_of_mut!(BARE);
        let previous = state.sched.previous();
        let outgoing = prepare_outgoing(state, previous);
        drain_reaping(state);
        let (incoming, target_is_root) = match plan {
            SwitchPlan::ToTask(target) => (*state.sched.sp_slot(target) as usize, false),
            SwitchPlan::ToRoot => (switch::root_save_address(), true),
            SwitchPlan::Stay => unreachable!("Stay 已在函数入口返回"),
        };
        switch::install(outgoing, incoming, target_is_root);
    }
    // 触发前必须把 PRIMASK 恢复成调用前的值：Cortex-M 上有 `PRIMASK=1` 时执行
    // `svc` 会把 SVC 升级成 HardFault（HFSR.FORCED，CFSR=0），切换永远不生效。
    // 代价是"安装目标"与"svc"之间有一个可被中断抢占的窗口；本运行时不自己
    // 启用中断源，平台启用中断后须保证 ISR 侧延迟切换不覆盖服务切换（见
    // `install_deferred_preemption`）。
    write_primask(caller_primask);
    // SAFETY: `svc` 是同步异常；异常返回后本上下文可能已经被别的 fiber 跑过
    // 一轮，但寄存器/栈由切换体完整保存与恢复。
    switch::raise(switch::Trigger::Service);
    // 只有本上下文被重新调度回来才会执行到这里。
    write_primask(caller_primask);
    with_bare(|state| state.sched.resume_context());
}

/// ISR 里 `wake` 之后的延迟抢占：把目标装进槽位并挂 PendSV。
///
/// 不在这里换栈（ISR 的栈是异常栈），只请求 PendSV；异常返回时 PendSV 以被打断
/// 线程的 `EXC_RETURN` 进入，切换体据此保存/恢复 fiber 上下文。
fn install_deferred_preemption(state: &mut BareState) {
    let plan = match state.sched.preempt_from_isr() {
        Ok(plan) => plan,
        Err(error) => trap::trap_error(&error),
    };
    match plan {
        // 被打断的是根上下文，或没有别的可运行任务：只留在就绪环里等根让出。
        SwitchPlan::Stay => {}
        SwitchPlan::ToTask(target) => {
            let previous = state.sched.previous();
            let outgoing = prepare_outgoing(state, previous);
            drain_reaping(state);
            // SAFETY: 目标 fiber 的记录在本调度器表里；保存区地址在 spawn 或上次
            // 切换时写进记录，仍然有效。
            let incoming = unsafe { *state.sched.sp_slot(target) as usize };
            // SAFETY: 与本模块 `perform_switch` 相同的槽位协议；区别只是由 PendSV
            // 而不是 SVC 消费。
            unsafe { switch::install(outgoing, incoming, false) };
            switch::raise(switch::Trigger::Pended);
        }
        // `preempt_from_isr` 不会返回根目标（根上下文不参与 ISR 抢占）。
        SwitchPlan::ToRoot => trap::trap_text(
            "bare-metal runtime: deferred preemption selected the root context (internal error)",
        ),
    }
}

// ---- 任务生命周期 ----

/// 创建任务：从静态栈池拿一个栈槽、写好初始栈帧、登记进任务表（不切换）。
///
/// `stack_size` 是宿主的 ABI 参数；裸机栈容量是构建期常量，只接受 `0`（默认）
/// 或不超过 `QL_BARE_STACK_BYTES` 的值，超限直接 trap 而不是静默钳制。
pub(crate) unsafe fn spawn(
    thunk: Thunk,
    env: *const u8,
    env_size: u64,
    out_size: u64,
    stack_size: u64,
    attach_to_scope: bool,
) -> *mut BareTask {
    require_task_context(if attach_to_scope {
        "qlrt_scope_spawn"
    } else {
        "qlrt_task_spawn"
    });
    if stack_size != 0 && stack_size > STACK_BYTES as u64 {
        trap::trap_text(
            "qlrt_task_spawn: stack_size exceeds QL_BARE_STACK_BYTES of the bare static stack pool",
        );
    }
    let env_size = usize_from_u64(env_size, "qlrt_task_spawn: env_size does not fit usize");
    let out_size = usize_from_u64(out_size, "qlrt_task_spawn: out_size does not fit usize");
    with_bare(|state| {
        // S5.3b：首次 spawn 前把每个栈槽的守卫带编程成 no-access MPU region。
        // 放在临界区里做，保证初始化原子（PendSV 不能在初始化到一半时切走），
        // 且此时还没有任何 fiber 能在栈上跑。
        super::mpu::ensure_ready();
        // SAFETY: 栈池只在临界区内访问；`slot` 是本调度器独占的。
        let slot = match state.pool.acquire() {
            Some(slot) => slot,
            None => trap::trap_error(&SchedError::StackPoolExhausted {
                capacity: STACK_SLOTS,
            }),
        };
        let top = state.pool.end(slot);
        // SAFETY: `top` 是刚申请的静态栈槽顶部（16 字节对齐、至少 STACK_BYTES 字节）。
        let initial_sp = unsafe { switch_frame::init_task_stack(top, qlrt_task_body as usize) };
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

/// 按任务下标阻塞 join，直到目标任务结束并取回结果缓冲。
///
/// 阻塞时由 [`perform_switch`] 真正切走；被唤醒（`finish_current` 把等待者放回
/// 就绪环）后切回来，再 `complete_join` 消费句柄。
fn join_index(task: u16) -> *mut u8 {
    loop {
        let step = with_bare(|state| {
            // SAFETY: `task` 来自句柄解析或作用域环，仍在本调度器的任务表内；
            // 调用发生在临界区内。
            state.sched.join(task)
        });
        match step {
            Ok(JoinOutcome::Ready(out)) => return out,
            // 根上下文在 suspend 里消费了唤醒许可：不阻塞，重试一次。
            Ok(JoinOutcome::Blocked(SwitchPlan::Stay)) => continue,
            Ok(JoinOutcome::Blocked(plan)) => {
                perform_switch(plan);
                // 切回来了：目标任务已完成，收尾并返回结果缓冲。
                return with_bare(|state| match state.sched.complete_join(task) {
                    Ok(out) => out,
                    Err(error) => trap::trap_error(&error),
                });
            }
            Err(error) => trap::trap_error(&error),
        }
    }
}

/// 阻塞 join：已完成立即返回结果缓冲；否则切走等待。
pub(crate) unsafe fn join(task: *mut BareTask) -> *mut u8 {
    require_task_context("qlrt_task_join");
    let index = with_bare(|state| require_index(state, task));
    join_index(index)
}

/// 非阻塞查询；null / 失效句柄按"无效句柄"trap（与宿主 `try_join` 一致）。
pub(crate) unsafe fn try_join(task: *mut BareTask) -> bool {
    with_bare(|state| {
        let index = require_index(state, task);
        state.sched.try_join(index)
    })
}

/// 结果缓冲指针；任务未完成返回 null（state 层已保证）。
pub(crate) unsafe fn result(task: *mut BareTask) -> *mut u8 {
    with_bare(|state| {
        let index = require_index(state, task);
        state.sched.result(index)
    })
}

/// 释放已完成任务的句柄与静态缓冲，并把栈槽归还静态池。
pub(crate) unsafe fn free(task: *mut BareTask) {
    require_task_context("qlrt_task_free");
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`；返回的栈槽已经不再被任何 fiber 使用。
        match state.sched.free(index) {
            Ok(Some(slot)) => {
                if let Err(error) = state.pool.release_index(slot) {
                    trap::trap_error(&error);
                }
            }
            Ok(None) => {}
            Err(error) => trap::trap_error(&error),
        }
    })
}

/// 转后台：已完成立即回收；未完成标记 detached（完成后由延迟回收处理）。
pub(crate) unsafe fn detach(task: *mut BareTask) {
    require_task_context("qlrt_task_detach");
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`。
        match state.sched.detach(index) {
            Ok(Some(slot)) => {
                if let Err(error) = state.pool.release_index(slot) {
                    trap::trap_error(&error);
                }
            }
            Ok(None) => {}
            Err(error) => trap::trap_error(&error),
        }
    })
}

/// 置协作式取消位（不中断正在运行的 fiber）。
pub(crate) unsafe fn cancel(task: *mut BareTask) {
    require_task_context("qlrt_task_cancel");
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

// ---- 调度决策 ----

/// 当前 fiber 让出：把就绪环跑到排空再回来（根上下文同语义）。
pub(crate) unsafe fn yield_now() {
    require_task_context("qlrt_task_yield");
    let step = with_bare(|state| {
        // SAFETY: 在临界区内调用；`yield_now` 只读/更新本调度器状态。
        state.sched.yield_now()
    });
    match step {
        Ok(SwitchPlan::Stay) => {}
        Ok(plan) => perform_switch(plan),
        Err(error) => trap::trap_error(&error),
    }
}

/// 挂起当前 fiber：直到被 `wake` 才继续（根上下文是 `ParkRoot` 语义错误）。
pub(crate) unsafe fn park() {
    require_task_context("qlrt_task_park");
    let step = with_bare(|state| {
        // SAFETY: 同 `yield_now`。
        state.sched.park()
    });
    match step {
        Ok(SwitchPlan::Stay) => {}
        Ok(plan) => perform_switch(plan),
        Err(error) => trap::trap_error(&error),
    }
}

/// 唤醒被 park/join 的任务：只改状态、入就绪队列。
///
/// ISR 里调用时（唯一允许的 ISR 运行时入口）额外请求延迟抢占：挂 PendSV，由
/// 异常返回时完成换栈（B-03）。任务上下文里的唤醒不抢占——协作式调度器里
/// 唤醒只把目标放回就绪环，等当前上下文自己让出。
pub(crate) unsafe fn wake(task: *mut BareTask) {
    let promote_in_isr = in_isr();
    with_bare(|state| {
        let index = require_index(state, task);
        // SAFETY: 同 `join`。
        if let Err(error) = state.sched.wake(index) {
            trap::trap_error(&error);
        }
        if promote_in_isr {
            install_deferred_preemption(state);
        }
    });
}

// ---- nursery 作用域 ----

/// 打开一层作用域，返回编码了嵌套深度的伪句柄。
pub(crate) unsafe fn scope_enter() -> *mut super::QlScope {
    require_task_context("qlrt_scope_enter");
    with_bare(|state| {
        // SAFETY: 同 `yield_now`。
        match state.sched.scope_enter() {
            Ok(handle) => handle.depth() as usize as *mut super::QlScope,
            Err(error) => trap::trap_error(&error),
        }
    })
}

/// 关闭最内层作用域：已完成的任务在 `scope_exit` 里直接回收；未完成的任务
/// **按 spawn 顺序逐个阻塞 join**（S5.2 语义），然后释放其记录与栈槽。
pub(crate) unsafe fn scope_exit(scope: *mut super::QlScope) {
    require_task_context("qlrt_scope_exit");
    let depth = scope as usize;
    if depth == 0 || depth > u16::MAX as usize {
        trap::trap_error(&SchedError::NullScopeHandle);
    }
    let handle = ScopeHandle::from_depth(depth as u16);
    let mut exit: ScopeExit<TASK_SLOTS> = with_bare(|state| {
        // SAFETY: 句柄编码的是本调度器作用域栈里的深度。
        match state.sched.scope_exit(handle) {
            Ok(exit) => exit,
            Err(error) => trap::trap_error(&error),
        }
    });
    // scope_exit 已经摘掉作用域并释放了"已完成"的任务；这些栈槽立即归还。
    while let Some(slot) = exit.released.pop_front() {
        with_bare(|state| {
            if let Err(error) = state.pool.release_index(slot) {
                trap::trap_error(&error);
            }
        });
    }
    // 未完成的任务：按 spawn 顺序 join（可能真的切走），再回收记录与栈槽。
    while let Some(task) = exit.pending.pop_front() {
        let still_attached = with_bare(|state| {
            !state.sched.is_detached(task) && state.sched.record(task).scope != NO_SCOPE
        });
        if !still_attached {
            // 等待期间被别的上下文 detach 了：所有权已转后台，回收交给延迟回收。
            continue;
        }
        join_index(task);
        with_bare(|state| match state.sched.release_scope_task(task) {
            Ok(Some(slot)) => {
                if let Err(error) = state.pool.release_index(slot) {
                    trap::trap_error(&error);
                }
            }
            Ok(None) => {}
            Err(error) => trap::trap_error(&error),
        });
    }
}

// ---- 新 fiber 入口（PendSV 恢复初始帧后进入这里） ----

/// 新 fiber 的第一条 Rust 指令。
///
/// 进入时切换体已经恢复本 fiber 的 PSP 与 `PRIMASK`，但调度状态机还停在
/// "被 resolve_next 选中为 Running"的入口状态：先 `resume_context` 完成状态
/// 收尾，再在**临界区之外**跑用户代码（与宿主一致），结束时 `finish_current`
/// 把任务标成 Done、唤醒等待者并真正切走。
pub(crate) unsafe extern "C" fn qlrt_task_body() -> ! {
    let (thunk, env, out) = with_bare(|state| {
        state.sched.resume_context();
        let current = state.sched.current();
        if current == NO_TASK {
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
    // 任务体结束：Done + 唤醒 joiner，然后切到下一个上下文；切走后再也不会回来。
    let plan = with_bare(|state| {
        // SAFETY: 当前 fiber 正在退出，状态机仍持有它的记录。
        match state.sched.finish_current() {
            Ok(SwitchPlan::Stay) => {
                trap::trap_text("qlrt_task_body: finish with a Stay switch plan (internal error)")
            }
            Ok(plan) => plan,
            Err(error) => trap::trap_error(&error),
        }
    });
    perform_switch(plan);
    // 完成任务的栈在切换路径上已被回收；如果还能回到这里说明切换协议出错。
    trap::trap_text("qlrt_task_body: a finished fiber was resumed")
}
