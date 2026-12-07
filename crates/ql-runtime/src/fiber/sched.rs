//! 单线程 M:1 协作调度器。
//!
//! 每个 OS 线程惰性拥有独立调度状态（`cargo test` 的并行测试线程因此互不干扰）。
//! 根上下文指发起 spawn 的 OS 线程本身：它只在自己 join / yield / scope_exit 时
//! 被切走，其余时间正常执行。
//!
//! 关键不变量：
//! - fiber 正在运行时，根上下文一定处于挂起状态；
//! - `STATE` 的 `RefCell` 借用绝不跨越上下文切换（切换后另一个上下文会继续借用它）；
//! - 就绪队列 FIFO；spawn 只入队不切换（eager enqueue），调度发生在 yield / 阻塞 /
//!   结束这三个点。

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[cfg(all(windows, feature = "reactor"))]
use std::time::Instant;

#[cfg(all(windows, feature = "reactor"))]
use super::io;
use super::owner;
use super::switch;
use super::task::{QlScope, QlTask, TaskState, Thunk, Waiter};
use super::trap;

/// 所有上下文都阻塞在通道上时，给跨线程投递留的耐心窗口。
///
/// 超时后仍无任何就绪/可唤醒上下文，就按死锁报告（而不是永远挂着）：通道的
/// 另一头只能在别的 OS 线程上，1 秒足够任何正常投递，超过它基本可以断定是
/// 单线程内的自等待。受控 worker 等待不受这个限制（S-10：外部等待不算死锁）。
const CHAN_DEADLOCK_PATIENCE: Duration = Duration::from_secs(1);

thread_local! {
    static STATE: RefCell<Scheduler> = RefCell::new(Scheduler::new());
    static CURRENT: Cell<*mut QlTask> = const { Cell::new(ptr::null_mut()) };
    /// 根上下文被切走时保存的栈指针；只在根挂起期间有值。
    static ROOT_SP: Cell<*mut u8> = const { Cell::new(ptr::null_mut()) };
}

/// 调度器的运行统计；存活任务数 = `tasks_spawned - tasks_freed`。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RuntimeStats {
    pub tasks_spawned: u64,
    pub tasks_freed: u64,
    /// 转后台（`try_join` 未完成 / `cancel` / `detach`）的次数（A-03）。
    pub tasks_detached: u64,
    pub context_switches: u64,
    pub parks: u64,
    pub wakes: u64,
}

/// `take_next` 的返回：下一个要恢复的上下文。
#[derive(Clone, Copy)]
enum Next {
    Fiber(*mut QlTask),
    Root,
}

struct Scheduler {
    ready: VecDeque<*mut QlTask>,
    /// 已完成但栈还没回收的任务（不能在自己的栈上回收自己的栈）。
    graveyard: Vec<*mut QlTask>,
    root_suspended: bool,
    /// 根等待的条件已经满足，可以在就绪队列排空后恢复它。
    root_runnable: bool,
    root_waiting_on: *mut QlTask,
    root_wait_reason: &'static str,
    root_scopes: Vec<*mut QlScope>,
    /// 有多少上下文正阻塞在通道上（S4.0）。全部阻塞时用它区分"通道死锁"
    /// 与普通死锁，并给出带通道提示的诊断。
    chan_waiters: usize,
    /// 有多少上下文在等受控阻塞 worker（S-10：外部等待，不算死锁）。
    pending_external: usize,
    /// 有多少上下文正阻塞在文件 I/O 上（S4.3）：这时 owner 线程亲自收 IOCP
    /// 完成包，而不是把"I/O 等待"当成死锁（S-10）。
    #[cfg(all(windows, feature = "reactor"))]
    io_waiters: usize,
    /// 连续等待 I/O 完成包的起点；收到完成包或 I/O 等待清空时复位，用于
    /// `QL_RT_IO_TIMEOUT_MS` 超时诊断。
    #[cfg(all(windows, feature = "reactor"))]
    io_patience_start: Option<Instant>,
    stats: RuntimeStats,
}

impl Scheduler {
    fn new() -> Self {
        Self {
            ready: VecDeque::new(),
            graveyard: Vec::new(),
            root_suspended: false,
            root_runnable: false,
            root_waiting_on: ptr::null_mut(),
            root_wait_reason: "",
            root_scopes: Vec::new(),
            chan_waiters: 0,
            pending_external: 0,
            #[cfg(all(windows, feature = "reactor"))]
            io_waiters: 0,
            #[cfg(all(windows, feature = "reactor"))]
            io_patience_start: None,
            stats: RuntimeStats::default(),
        }
    }
}

/// 当前正在运行的 fiber；根上下文运行时返回 null。
pub(crate) fn current() -> *mut QlTask {
    CURRENT.with(Cell::get)
}

fn with_state<R>(function: impl FnOnce(&mut Scheduler) -> R) -> R {
    STATE.with(|state| function(&mut state.borrow_mut()))
}

/// 访问当前上下文的 scope 栈（根上下文与 fiber 各有一份）。
fn with_scopes<R>(function: impl FnOnce(&mut Vec<*mut QlScope>) -> R) -> R {
    let current_task = current();
    if current_task.is_null() {
        with_state(|state| function(&mut state.root_scopes))
    } else {
        // SAFETY: 当前 fiber 正在运行，指针有效且调度器独占访问。
        unsafe { function(&mut (*current_task).scopes) }
    }
}

/// spawn 共用实现：分配任务、按需挂到最内层 scope、入就绪队列。
///
/// # Safety
///
/// `env` 在 `env_size > 0` 时必须可读；`thunk` 必须有效。
pub(crate) unsafe fn spawn(
    thunk: Thunk,
    env: *const u8,
    env_size: usize,
    out_size: usize,
    stack_size: usize,
    attach_to_scope: bool,
) -> *mut QlTask {
    unsafe {
        let id = with_state(|state| {
            state.stats.tasks_spawned += 1;
            state.stats.tasks_spawned
        });
        let owner_epoch = owner::current_epoch();
        let task = QlTask::create(thunk, env, env_size, out_size, stack_size, id, owner_epoch);
        if attach_to_scope {
            let scope = with_scopes(|scopes| scopes.last().copied()).unwrap_or(ptr::null_mut());
            if scope.is_null() {
                trap::trap("qlrt_scope_spawn: no active scope; wrap the spawn in qlrt_scope_enter");
            }
            // SAFETY: scope 是当前上下文作用域栈里的有效句柄。
            (*task).scope = scope;
            (*scope).tasks.push(task);
        }
        (*task).state = TaskState::Ready;
        with_state(|state| state.ready.push_back(task));
        task
    }
}

/// 弹出下一个可运行的上下文；没有就给出可读的 deadlock 陷阱。
///
/// S4.0 起这里还承担"外部等待"的挂起：当所有上下文都阻塞、而某个受控 worker
/// 或通道对端可能从别的 OS 线程投递唤醒时，本线程在 owner 队列上休眠，等唤醒
/// 到达再重新调度（S-10：外部等待不算死锁）。
unsafe fn take_next() -> Next {
    loop {
        // 先把跨线程唤醒落地：它们只改任务/根上下文状态，不切换上下文。
        owner::take_pending_wakes();
        let (candidate, chan_waiters, pending_external) = with_state(|state| {
            let candidate =
                state.ready.pop_front().map(Next::Fiber).or_else(|| {
                    (state.root_suspended && state.root_runnable).then_some(Next::Root)
                });
            (candidate, state.chan_waiters, state.pending_external)
        });
        if let Some(next) = candidate {
            return next;
        }
        // S4.3：有 fiber 的 I/O 在途时，owner 线程亲自收完成包。这里没有 reactor
        // 线程，所以"有可运行上下文"时完成包会留在端口里（上面的 early return），
        // 只有全部阻塞才来收——这正是 plan §6.1 的接入点（在死锁陷阱之前）。
        #[cfg(all(windows, feature = "reactor"))]
        {
            let io_waiters = with_state(|state| state.io_waiters);
            if io_waiters > 0 {
                if try_wait_io() {
                    // 收到完成包：等待方已入就绪队列，清掉本轮计时重新调度。
                    with_state(|state| state.io_patience_start = None);
                } else {
                    let waited = with_state(|state| {
                        state
                            .io_patience_start
                            .get_or_insert_with(Instant::now)
                            .elapsed()
                    });
                    if waited >= io::io_patience() {
                        with_state(|state| state.io_patience_start = None);
                        deadlock_trap_with(&format!(
                            "all {io_waiters} blocked context(s) are waiting on file I/O and \
                             no completion packet arrived within {}ms (QL_RT_IO_TIMEOUT_MS); \
                             the device, pipe or file system may never complete",
                            io::io_patience().as_millis()
                        ));
                    }
                }
            }
            if io_waiters > 0 && pending_external == 0 && chan_waiters == 0 {
                // 只有 I/O 等待：回到循环顶部再收一轮（每轮最多 PUMP_SLICE）。
                continue;
            }
        }
        if pending_external > 0 {
            // 有受控 worker 在跑：外部等待，休眠到它投递完成事件（S-10）。
            // 若同时有 I/O 在途，就不能无限期睡：完成包没有别的线程代收，
            // 睡死了再没人唤醒，因此按 PUMP_SLICE 轮询。
            #[cfg(all(windows, feature = "reactor"))]
            let timeout = (with_state(|state| state.io_waiters) > 0).then_some(io::PUMP_SLICE);
            #[cfg(not(all(windows, feature = "reactor")))]
            let timeout = None;
            owner::wait_for_wake(timeout);
            continue;
        }
        if chan_waiters > 0 {
            // 全部阻塞在通道上：给跨线程投递留有限耐心，超时按死锁报告。
            owner::wait_for_wake(Some(CHAN_DEADLOCK_PATIENCE));
            let still_stuck = with_state(|state| {
                state.ready.is_empty()
                    && state.chan_waiters > 0
                    && !(state.root_suspended && state.root_runnable)
            });
            if still_stuck {
                deadlock_trap_with(&format!(
                    "all {chan_waiters} blocked context(s) are waiting on channels and no other \
                     OS thread woke them within {}ms; the channel's peer can never run on this \
                     thread",
                    CHAN_DEADLOCK_PATIENCE.as_millis()
                ));
            }
            continue;
        }
        deadlock_trap();
    }
}

/// 普通死锁（无额外提示）。
fn deadlock_trap() -> ! {
    deadlock_trap_with("")
}

/// 带补充提示的死锁陷阱；保留 `deadlock: no runnable task` 前缀供既有测试匹配。
fn deadlock_trap_with(hint: &str) -> ! {
    let current_task = current();
    let (ready_len, root_suspended, root_runnable, target, reason) = with_state(|state| {
        (
            state.ready.len(),
            state.root_suspended,
            state.root_runnable,
            state.root_waiting_on,
            state.root_wait_reason,
        )
    });
    let (who, why) = if current_task.is_null() {
        (
            "root context".to_string(),
            format!("root is blocked ({reason})"),
        )
    } else {
        // SAFETY: 当前 fiber 正在运行，指针有效。
        unsafe {
            let task = &*current_task;
            (
                format!("fiber #{}", task.id),
                format!(
                    "blocked on {}",
                    if task.wait_reason.is_empty() {
                        "nothing"
                    } else {
                        task.wait_reason
                    }
                ),
            )
        }
    };
    let target_desc = if target.is_null() {
        "none".to_string()
    } else {
        // SAFETY: 等待目标在 join 期间由 joiner 持有，仍然存活。
        unsafe { format!("fiber #{}", (*target).id) }
    };
    let mut message = format!(
        "deadlock: no runnable task; current = {who} ({why}); ready queue = {ready_len}; \
         root suspended = {root_suspended}, root runnable = {root_runnable}, \
         root waiting on = {target_desc}"
    );
    if !hint.is_empty() {
        message.push_str("; ");
        message.push_str(hint);
    }
    trap::trap(&message)
}

/// 解析切换目标：把目标 fiber 标成 Running，并取出它的栈指针与新的 `CURRENT`。
///
/// 返回 `(to_sp, new_current)`；`Next::Root` 的栈指针取自 thread-local `ROOT_SP`，
/// 新 `CURRENT` 为 null。两条切换路径共用同一份目标解析（热路径，逐字等价）。
///
/// # Safety
///
/// `next` 必须是调度器刚选出的目标；目标 fiber（若有）在本线程仍然存活。
unsafe fn resolve_target(next: Next) -> (*mut u8, *mut QlTask) {
    match next {
        Next::Fiber(task) => {
            unsafe { (*task).state = TaskState::Running };
            (unsafe { (*task).sp }, task)
        }
        Next::Root => (ROOT_SP.with(Cell::get), ptr::null_mut()),
    }
}

/// 切到 `next` 并等它切回来；返回时当前上下文已恢复运行。
unsafe fn switch_to(next: Next) {
    let previous = current();
    // SAFETY: next 是刚选出的目标；目标 fiber 在本线程存活。
    let (to_sp, new_current) = unsafe { resolve_target(next) };
    CURRENT.with(|slot| slot.set(new_current));
    with_state(|state| state.stats.context_switches += 1);
    let from_sp: *mut *mut u8 = if previous.is_null() {
        // 根上下文：把栈指针直接存进 thread-local，供其它上下文切回时读取。
        ROOT_SP.with(Cell::as_ptr)
    } else {
        unsafe { ptr::addr_of_mut!((*previous).sp) }
    };
    // SAFETY: 两个栈指针都来自仍然存活的上下文；汇编按固定布局保存/恢复。
    unsafe { switch::switch(from_sp, to_sp) };
    // 回到 `previous` 之后立刻检查它自己的栈边界：绕过保护页的溢出
    // （红区兜底路径）在这里变成确定的 trap，而不是继续静默写坏内存。
    if !previous.is_null() {
        // SAFETY: previous 正运行在当前上下文中，指针有效。
        unsafe { check_stack_guard(previous, "resume") };
    }
    reap_finished_stacks();
}

/// 栈边界检查（S-02 的可移植兜底）。
///
/// 保护页路径下越界写会先被 OS 拦下；这里是红区/金丝雀路径的确定性检查：
/// 已保存的栈指针必须落在可用栈内，且栈底金丝雀未被写坏。
///
/// # Safety
///
/// `task` 必须是当前仍然存活的 fiber。
unsafe fn check_stack_guard(task: *mut QlTask, site: &str) {
    unsafe {
        let task_ref = &*task;
        // 保护页路径下越界写由 OS 直接终止，软件检查是纯开销；只有红区兜底
        // 路径才需要在每次恢复/入口做这两项检查（S-02）。
        if !task_ref.stack.uses_red_zone() {
            return;
        }
        if !task_ref.stack.sp_within_bounds(task_ref.sp) {
            trap::trap(&format!(
                "stack overflow in fiber #{} ({site}): saved stack pointer is outside the \
                 {}-byte stack (guard {} bytes); the fiber recursed past its fixed stack",
                task_ref.id,
                task_ref.stack.size(),
                task_ref.stack.guard_len()
            ));
        }
        if !task_ref.stack.canary_intact() {
            trap::trap(&format!(
                "stack overflow in fiber #{} ({site}): the guard canary at the stack base was \
                 overwritten (stack size {} bytes)",
                task_ref.id,
                task_ref.stack.size()
            ));
        }
    }
}

/// 已结束 fiber 的收尾路径：切走之后永不再回来。
unsafe fn switch_away_from_finished(finished: *mut QlTask, next: Next) -> ! {
    // SAFETY: next 是刚选出的目标；目标 fiber 在本线程存活。
    let (to_sp, new_current) = unsafe { resolve_target(next) };
    CURRENT.with(|slot| slot.set(new_current));
    with_state(|state| state.stats.context_switches += 1);
    // SAFETY: 保存区写到即将废弃的任务结构里，不会再被恢复。
    unsafe { switch::switch(ptr::addr_of_mut!((*finished).sp), to_sp) };
    trap::trap("internal error: a finished fiber was resumed")
}

/// 回收已完成任务的栈内存。必须由"不是该任务自己"的上下文调用。
pub(crate) fn reap_finished_stacks() {
    let finished = with_state(|state| std::mem::take(&mut state.graveyard));
    for task in finished {
        // SAFETY: 这些任务已标记 Done 且不会再被调度；结构本身在 free 前保持存活。
        unsafe {
            (*task).reclaim_stack();
            // A-03：转后台（detach / try_join 未完成 / cancel）的任务归运行时
            // 所有，结束即在此彻底释放记录、栈与结果缓冲，不需要也不允许
            // 调用方再 join/free。
            if (*task).detached {
                (*task).magic = 0;
                drop(Box::from_raw(task));
                with_state(|state| state.stats.tasks_freed += 1);
            }
        }
    }
}

/// 阻塞当前上下文直到被 join 目标 / 通道 / 受控 worker 唤醒。
///
/// 与 join 的等待者协议不同，`target` 为 null 表示"外部事件"（通道对端或 worker
/// 会通过 [`owner::notify`] 投递唤醒），此时不会有 joiner 置位，全靠唤醒路径。
///
/// # Safety
///
/// `target` 若非空，必须是当前等待链上仍然存活的句柄。
pub(crate) unsafe fn block_current(reason: &'static str, target: *mut QlTask) {
    unsafe {
        let current_task = current();
        if current_task.is_null() {
            block_root(reason, target);
            return;
        }
        // 唤醒可能已在运行期间到达（Running 态只能挂起 wake_pending）：先消费它，
        // 不进入阻塞，让调用方的 loop 重新检查条件（避免丢唤醒）。
        if (*current_task).wake_pending {
            (*current_task).wake_pending = false;
            return;
        }
        (*current_task).state = TaskState::Blocked;
        (*current_task).wait_reason = reason;
        (*current_task).wait_target = target;
        let next = take_next();
        match next {
            Next::Fiber(task) if task == current_task => {
                // 外部唤醒在阻塞点前落地，把自己重新放进了就绪队列：等价空切换。
                (*current_task).state = TaskState::Running;
            }
            other => switch_to(other),
        }
        // 被唤醒后继续执行。
        (*current_task).state = TaskState::Running;
        (*current_task).wait_reason = "";
        (*current_task).wait_target = ptr::null_mut();
    }
}

/// 阻塞当前上下文等外部事件（通道对端 / 受控 worker）。
///
/// # Safety
///
/// 必须在运行时上下文中调用；根上下文走 `block_root`，不会触发根 park trap。
pub(crate) unsafe fn block_external(reason: &'static str) {
    unsafe {
        // 跨线程唤醒需要本线程已登记 epoch；这里保证登记发生在任何阻塞之前。
        owner::current_epoch();
        let current_task = current();
        if current_task.is_null() {
            // 先把已经到达的唤醒落地，block_root 会消费"根已可运行"的许可。
            owner::take_pending_wakes();
            block_root(reason, ptr::null_mut());
        } else {
            block_current(reason, ptr::null_mut());
        }
    }
}

/// 在通道上阻塞；计入 `chan_waiters` 供死锁诊断使用。
///
/// # Safety
///
/// 同 [`block_external`]。
pub(crate) unsafe fn block_on_chan(reason: &'static str) {
    unsafe {
        with_state(|state| state.chan_waiters += 1);
        block_external(reason);
        with_state(|state| state.chan_waiters -= 1);
    }
}

/// 在受控 worker 上阻塞；计入 `pending_external`，让调度器无限期等待（S-10）。
///
/// # Safety
///
/// 同 [`block_external`]。
pub(crate) unsafe fn block_on_worker(reason: &'static str) {
    unsafe {
        with_state(|state| state.pending_external += 1);
        block_external(reason);
        with_state(|state| state.pending_external -= 1);
    }
}

/// 非阻塞地收一轮 IOCP 完成包（S4.3）：真收到完成包返回 `true`，否则
/// `false`。只由 `take_next` 在“所有上下文都阻塞在 I/O 上”时调用；接在
/// 可运行队列之后、死锁陷阱之前，保证完成包优先于死锁判定。
#[cfg(all(windows, feature = "reactor"))]
fn try_wait_io() -> bool {
    io::pump(io::PUMP_SLICE)
}

/// 在文件 I/O 上阻塞（S4.3）；计入 `io_waiters`，让 `take_next` 在全部阻塞时
/// 亲自进完成端口收完成包，而不是把 I/O 等待当成死锁（S-10）。
///
/// 同步兜底后端（非 Windows / 未启用 `reactor`）不会走到这里：同步读写在
/// 提交时就已经返回，`io_waiters` 恒为 0。
///
/// # Safety
///
/// 同 [`block_external`]。
#[cfg(all(windows, feature = "reactor"))]
pub(crate) unsafe fn block_on_io(reason: &'static str) {
    unsafe {
        with_state(|state| {
            if state.io_waiters == 0 {
                // 新的一段等待重新计时：patience 量的是"连续多久没收到完成包"。
                state.io_patience_start = None;
            }
            state.io_waiters += 1;
        });
        block_external(reason);
        with_state(|state| {
            state.io_waiters -= 1;
            if state.io_waiters == 0 {
                state.io_patience_start = None;
            }
        });
    }
}

/// 挂起根上下文；只有就绪队列排空、且根等待的条件已满足时才会被恢复。
unsafe fn block_root(reason: &'static str, target: *mut QlTask) {
    unsafe {
        // 根上下文的唤醒许可可能已经到达（跨线程 notify 只置 root_runnable）：
        // 先落地队列再决定是否真的挂起，避免"唤醒早于阻塞"后把自己切给自己。
        owner::take_pending_wakes();
        with_state(|state| {
            state.root_suspended = true;
            state.root_waiting_on = target;
            state.root_wait_reason = reason;
        });
        let already_runnable = with_state(|state| state.root_runnable);
        if already_runnable {
            // 根因：唤醒许可只允许回一轮根上下文，必须在这里消费掉；否则根会永久可运行，
            // 之后任何 block_root 都直接返回（join 提前返回未完成任务 / wait 忙轮询）。
            with_state(|state| {
                state.root_runnable = false;
                state.root_suspended = false;
                state.root_waiting_on = ptr::null_mut();
                state.root_wait_reason = "";
            });
            return;
        }
        with_state(|state| state.root_runnable = false);
        let next = take_next();
        if matches!(next, Next::Root) {
            // take_next 里排空队列后根已可运行：等价空切换，直接恢复。
            with_state(|state| {
                state.root_suspended = false;
                state.root_runnable = false;
                state.root_waiting_on = ptr::null_mut();
                state.root_wait_reason = "";
            });
            return;
        }
        switch_to(next);
        with_state(|state| {
            state.root_suspended = false;
            state.root_runnable = false;
            state.root_waiting_on = ptr::null_mut();
            state.root_wait_reason = "";
        });
    }
}

/// 把一条唤醒交给调度器：null 目标是根上下文，其余复用光标态唤醒。
///
/// 只允许在目标任务的 owner 线程上调用（`owner::take_pending_wakes` 与同线程
/// 直投路径都满足这一点）；外部线程永远只入队。
///
/// # Safety
///
/// `task` 若非空必须是本线程存活的句柄。
pub(crate) unsafe fn deliver_wake(task: *mut QlTask) {
    unsafe {
        if task.is_null() {
            with_state(|state| {
                state.root_runnable = true;
                state.stats.wakes += 1;
            });
            return;
        }
        wake(task);
    }
}

/// 协作式让出：fibers 把自己放到队尾；根上下文把就绪队列跑到排空再回来。
///
/// # Safety
///
/// 必须在运行时上下文中调用（本函数自己区分根与 fiber）。
pub(crate) unsafe fn yield_now() {
    unsafe {
        let current_task = current();
        if current_task.is_null() {
            let has_ready = with_state(|state| !state.ready.is_empty());
            if !has_ready {
                return;
            }
            with_state(|state| {
                state.root_suspended = true;
                state.root_runnable = true;
                state.root_waiting_on = ptr::null_mut();
                state.root_wait_reason = "yield";
            });
            let next = take_next();
            switch_to(next);
            with_state(|state| {
                state.root_suspended = false;
                state.root_runnable = false;
                state.root_wait_reason = "";
            });
            return;
        }
        (*current_task).state = TaskState::Ready;
        with_state(|state| state.ready.push_back(current_task));
        let next = take_next();
        match next {
            Next::Fiber(task) if task == current_task => {
                // 只有自己在队列里：等价于一次空切换。
                (*current_task).state = TaskState::Running;
            }
            other => switch_to(other),
        }
    }
}

/// park 当前 fiber：直到有人 `wake` 它才继续。
///
/// # Safety
///
/// 必须在 fiber 上调用；根上下文调用会 trap。
pub(crate) unsafe fn park() {
    unsafe {
        let current_task = current();
        if current_task.is_null() {
            trap::trap("qlrt_task_park: cannot park the root context; use qlrt_task_yield instead");
        }
        with_state(|state| state.stats.parks += 1);
        if (*current_task).wake_pending {
            (*current_task).wake_pending = false;
            return;
        }
        block_current("park", ptr::null_mut());
    }
}

/// 唤醒一个被 park 或等待中的任务；对运行中任务等价于设置"下一次 park 直接返回"的许可。
///
/// # Safety
///
/// `task` 必须是存活句柄。
pub(crate) unsafe fn wake(task: *mut QlTask) {
    unsafe {
        if task.is_null() {
            trap::trap("qlrt_task_wake: null task handle");
        }
        match (*task).state {
            TaskState::Blocked => {
                (*task).state = TaskState::Ready;
                with_state(|state| {
                    state.ready.push_back(task);
                    state.stats.wakes += 1;
                });
            }
            TaskState::Running => {
                (*task).wake_pending = true;
                with_state(|state| state.stats.wakes += 1);
            }
            TaskState::Ready | TaskState::Done => {}
        }
    }
}

/// 阻塞 join：目标已完成则立即返回，否则把当前上下文登记为唯一等待者并切走。
///
/// # Safety
///
/// `task` 必须来自 `spawn` 且尚未释放。
pub(crate) unsafe fn join(task: *mut QlTask) -> *mut u8 {
    unsafe {
        validate(task);
        let target_id = (*task).id;
        if (*task).joined {
            trap::trap(&format!(
                "double join: fiber #{target_id} has already been joined"
            ));
        }
        if (*task).detached {
            trap::trap(&format!(
                "join of detached fiber #{target_id}: detach transferred ownership to the runtime"
            ));
        }
        if (*task).done {
            (*task).joined = true;
            return (*task).out;
        }
        let current_task = current();
        if current_task == task {
            trap::trap(&format!(
                "join on self (fiber #{target_id}): this would deadlock"
            ));
        }
        if !matches!((*task).joiner, Waiter::None) {
            trap::trap(&format!(
                "fiber #{target_id} already has a joiner; S0 allows a single waiter"
            ));
        }
        (*task).joiner = if current_task.is_null() {
            Waiter::Root
        } else {
            Waiter::Fiber(current_task)
        };
        // 唤醒可能来自与该 join 无关的陈旧许可，被唤醒后必须复检目标状态；
        // 修复前这里只调一次 block_current 就假定目标已完成，会提前返回未写完的 out。
        loop {
            if (*task).done {
                break;
            }
            block_current("join", task);
        }
        // 走到这里说明目标已结束（结束方负责清空 joiner 并唤醒我们）。
        (*task).joined = true;
        (*task).out
    }
}

/// 非阻塞轮询：只报告是否已完成，不消耗句柄。
///
/// # Safety
///
/// 同 [`join`]。
pub(crate) unsafe fn try_join(task: *mut QlTask) -> bool {
    unsafe {
        validate(task);
        (*task).done
    }
}

/// 任务结果指针；未完成时返回 null。
///
/// # Safety
///
/// 同 [`join`]。
pub(crate) unsafe fn result(task: *mut QlTask) -> *mut u8 {
    unsafe {
        validate(task);
        if (*task).done {
            (*task).out
        } else {
            ptr::null_mut()
        }
    }
}

/// 释放已完成任务的句柄与缓冲区。挂靠在 scope 上的任务归 scope 所有。
///
/// # Safety
///
/// 释放后句柄不得再使用。
pub(crate) unsafe fn free(task: *mut QlTask) {
    unsafe {
        validate(task);
        let id = (*task).id;
        if (*task).detached {
            trap::trap(&format!(
                "free of detached fiber #{id}: the runtime owns it and frees it on completion"
            ));
        }
        if !(*task).done {
            trap::trap(&format!(
                "free of unfinished fiber #{id}: join (or cancel then join) it first"
            ));
        }
        if !(*task).scope.is_null() {
            trap::trap(&format!(
                "free of scope-attached fiber #{id}: qlrt_scope_exit owns it"
            ));
        }
        free_record(task);
    }
}

/// 无条件释放一个已结束任务的记录、栈与结果缓冲（不检查所有权）。
///
/// 调用方必须先确认任务已完成且已经从 scope/graveyard 里摘除。
unsafe fn free_record(task: *mut QlTask) {
    unsafe {
        with_state(|state| state.graveyard.retain(|candidate| *candidate != task));
        (*task).reclaim_stack();
        (*task).magic = 0;
        // SAFETY: 句柄由 spawn 的 Box::into_raw 产生，调用方保证不再使用。
        drop(Box::from_raw(task));
        with_state(|state| state.stats.tasks_freed += 1);
    }
}

/// 把任务摘出所在 nursery：脱管后由运行时负责收尾，nursery 不再 join 它。
///
/// # Safety
///
/// `task` 必须是存活句柄。
unsafe fn unlink_from_scope(task: *mut QlTask) {
    unsafe {
        let scope = (*task).scope;
        if scope.is_null() {
            return;
        }
        (*scope).tasks.retain(|candidate| *candidate != task);
        (*task).scope = ptr::null_mut();
    }
}

/// 转后台：把任务的所有权交给运行时，调用方不再 join / free / 读取结果。
///
/// 语义（T-04 / A-03）：
/// - 已完成：结果丢弃，立即释放记录、栈与结果缓冲；
/// - 未完成：从 nursery 摘除并标记 detached，任务在结束后由回收路径释放；
/// - 已 detach 或已 join 的任务再次 detach 是契约违例，trap。
///
/// # Safety
///
/// `task` 必须是存活句柄，且调用后不得再使用它。
pub(crate) unsafe fn detach(task: *mut QlTask) {
    unsafe {
        validate(task);
        let id = (*task).id;
        if (*task).detached {
            trap::trap(&format!("detach of already-detached fiber #{id}"));
        }
        if (*task).joined {
            trap::trap(&format!(
                "detach of already-joined fiber #{id}: the handle was consumed"
            ));
        }
        unlink_from_scope(task);
        if (*task).done {
            free_record(task);
            return;
        }
        (*task).detached = true;
        with_state(|state| state.stats.tasks_detached += 1);
    }
}

/// 设置协作式取消标志。
///
/// 这只是 ABI 原语"置位"的一半；A-03 的完整 `cancel` 语义是
/// `qlrt_task_cancel` + 转后台，剩下的一半由 codegen 在调用后紧接
/// `qlrt_task_detach` 完成（结果丢弃、不再被 nursery 等待，S-09）。
///
/// # Safety
///
/// `task` 必须是存活句柄。
pub(crate) unsafe fn cancel(task: *mut QlTask) {
    unsafe {
        validate(task);
        if (*task).detached {
            trap::trap(&format!(
                "cancel of detached fiber #{}: the handle was consumed",
                (*task).id
            ));
        }
        (*task).cancelled.store(true, Ordering::SeqCst);
    }
}

/// 读取协作式取消标志。
///
/// # Safety
///
/// `task` 必须是存活句柄。
pub(crate) unsafe fn cancelled(task: *mut QlTask) -> bool {
    // 根 fiber 没有 QlTask 记录（`qlrt_task_self` 返回 null），根上下文永远不会
    // 被置取消位；因此对 null 查询返回 false 而不是触发校验 trap（S-09）。
    if task.is_null() {
        return false;
    }
    unsafe {
        validate(task);
        (*task).cancelled.load(Ordering::SeqCst)
    }
}

/// 打开一个 nursery 作用域。
pub(crate) fn scope_enter() -> *mut QlScope {
    let scope = Box::into_raw(Box::new(QlScope { tasks: Vec::new() }));
    with_scopes(|scopes| scopes.push(scope));
    scope
}

/// 关闭 nursery：按 spawn 顺序 join 并 free 其内挂靠的全部任务。
///
/// # Safety
///
/// `scope` 必须来自 `qlrt_scope_enter`，且还没有被关闭。
pub(crate) unsafe fn scope_exit(scope: *mut QlScope) {
    unsafe {
        if scope.is_null() {
            trap::trap("qlrt_scope_exit: null scope handle");
        }
        let is_innermost = with_scopes(|scopes| scopes.last().copied() == Some(scope));
        if !is_innermost {
            trap::trap(
                "qlrt_scope_exit: scope is not the innermost active scope (exit out of order)",
            );
        }
        // 先出栈再 join：退出过程中新 spawn 的任务归外层作用域，避免漏 join。
        with_scopes(|scopes| {
            scopes.pop();
        });
        let tasks = std::mem::take(&mut (*scope).tasks);
        for task in tasks {
            // 已脱管的任务在 detach 时就已经摘出去了；这里再防一手，
            // 避免将来重构把 detach 任务重新留在 scope 里被 join。
            if (*task).detached {
                continue;
            }
            join(task);
            (*task).scope = ptr::null_mut();
            free(task);
        }
        // SAFETY: scope 由 scope_enter 的 Box::into_raw 产生，且只在这里释放。
        drop(Box::from_raw(scope));
    }
}

/// 当前 fiber 的入口包装：运行 thunk，然后进入永不返回的收尾流程。
///
/// # Safety
///
/// 只能由 [`switch::bootstrap`] 以合法的任务指针调用一次。
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn qlrt_task_body(task: *mut QlTask) -> ! {
    unsafe {
        let current_task = &mut *task;
        debug_assert_eq!(CURRENT.with(Cell::get), task);
        current_task.state = TaskState::Running;
        // 入口处先确认伪造的启动帧还在栈内：这条检查让"启动帧被写坏/栈指针
        // 非法"在任务真正跑起来之前就以确定诊断失败。
        check_stack_guard(task, "entry");
        (current_task.thunk)(current_task.env, current_task.out);
        finish_current_task()
    }
}

/// 结束当前 fiber：保存结果、唤醒等待者、把栈交给下一个上下文回收，然后切走。
///
/// # Safety
///
/// 必须在 fiber 上、且该 fiber 已从调度结构里摘除时调用。
pub(crate) unsafe fn finish_current_task() -> ! {
    unsafe {
        let current_task = current();
        if current_task.is_null() {
            trap::trap("internal error: finish_current_task without a current fiber");
        }
        let id = (*current_task).id;
        if !(*current_task).stack.canary_intact() {
            trap::trap(&format!(
                "stack overflow in fiber #{id}: the guard canary at the stack base was \
                 overwritten (stack size {} bytes)",
                (*current_task).stack.size()
            ));
        }
        if !(*current_task).scopes.is_empty() {
            trap::trap(&format!(
                "fiber #{id} finished with {} scope(s) still open",
                (*current_task).scopes.len()
            ));
        }
        (*current_task).state = TaskState::Done;
        (*current_task).done = true;
        match (*current_task).joiner {
            Waiter::None => {}
            Waiter::Root => with_state(|state| state.root_runnable = true),
            Waiter::Fiber(waiter) => {
                if (*waiter).state == TaskState::Blocked {
                    (*waiter).state = TaskState::Ready;
                    with_state(|state| state.ready.push_back(waiter));
                }
            }
        }
        (*current_task).joiner = Waiter::None;
        // 不能在自己的栈上释放自己的栈：交给下一个恢复运行的上下文回收。
        with_state(|state| state.graveyard.push(current_task));
        let next = take_next();
        switch_away_from_finished(current_task, next)
    }
}

/// 轻量句柄校验：null、魔数，以及 S4.0 起的 owner 线程亲和。
///
/// 任务句柄仍然**只在 spawn 它的 OS 线程上**有效：S4.0 的跨线程只允许投递唤醒
/// （见 `fiber::owner`），不允许在别的线程上推进、join 或释放任务。用 epoch 而
/// 不是 `ThreadId` 比较，避免 OS 复用线程 id 时把旧句柄误判为新线程的句柄。
unsafe fn validate(task: *mut QlTask) {
    unsafe {
        if task.is_null() {
            trap::trap("null task handle");
        }
        if (*task).magic != super::task::task_magic() {
            trap::trap("invalid task handle (magic mismatch)");
        }
        let current_epoch = owner::current_epoch();
        if (*task).owner_epoch != current_epoch {
            trap::trap(&format!(
                "cross-thread use of fiber #{}: task handles are thread-affine in S4.0 (owner \
                 epoch {}, current thread epoch {}); only the owner thread may join, free or \
                 wake a task",
                (*task).id,
                (*task).owner_epoch,
                current_epoch
            ));
        }
    }
}

/// 当前线程的调度器统计。
pub fn stats() -> RuntimeStats {
    with_state(|state| state.stats)
}

/// 当前线程仍然存活（已 spawn 未 free）的任务数。
pub fn live_task_count() -> u64 {
    let stats = stats();
    stats.tasks_spawned.saturating_sub(stats.tasks_freed)
}
