//! 裸机调度器状态机（S5.1）：与宿主 `fiber::sched` 语义一致，去掉堆/线程局部。
//!
//! 这一层**只做决策，不做切换**：
//! - 所有结构（任务表、就绪队列、作用域栈、回收队列）都是固定容量静态数据；
//! - 每个可能让出执行权的操作返回 [`SwitchPlan`]，由平台后端决定是否真的执行
//!   `PendSV`（S5.2）还是 trap（S5.1）；
//! - 单个 `SchedCore` 实例即"一个执行器"，裸机上就是整个芯片（单核）。
//!
//! 与宿主实现的行为对齐点（见 `crates/ql-runtime/task.md` 陷阱表）：
//! - 就绪队列 FIFO，`yield` 把当前 fiber 放到队尾；
//! - 唤醒 Running 中的 fiber 只置 `wake_pending`，下次 park 直接返回（不丢唤醒）；
//! - join 只允许一个等待者，重复 join / join 自己 / join detached 都是 trap；
//! - 作用域按 spawn 顺序 join + free，退出顺序必须是栈式；
//! - 无可运行上下文时给出带当前上下文与就绪队列信息的死锁文案。
//!
//! # 不变量
//!
//! - `current == NO_TASK` 表示根上下文在运行；否则 `current` 指向表内 Running 记录。
//! - 就绪队列里的每个下标都指向 `Ready` 记录，且同一任务不会重复入队。
//! - `reaping` 里的任务都已 `Done` 且栈尚未释放；记录本身要等 join/free 或
//!   detach 回收路径释放（不得在自己的栈上释放自己的栈）。
//! - 一个任务同时至多一个 join 等待者（`joiner` 字段）。

use core::fmt;

use super::ring::ReadyRing;
use super::stack_pool::StackPoolError;
use super::task_table::{
    NO_SCOPE, NO_STACK, NO_TASK, QlTask, TaskState, TaskTable, TaskTableError, Waiter,
};

/// 一次调度决策的结果。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SwitchPlan {
    /// 不需要真正切换（切到"自己"或根上下文本来就在运行）。
    Stay,
    /// 切回根上下文。
    ToRoot,
    /// 切到任务表下标对应的 fiber。
    ToTask(u16),
}

/// 关闭作用域后需要调用方处理的两组任务。
///
/// `released` 是已经完成、已释放记录、只剩栈槽要归还池子的；
/// `pending` 是还需要 join（可能阻塞）的任务，按 spawn 顺序排列。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ScopeExit<const TASKS: usize> {
    pub(crate) pending: ReadyRing<TASKS>,
    pub(crate) released: ReadyRing<TASKS>,
}

/// join 的结果：已完成（结果指针可用）或需要阻塞（携带切换决策）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum JoinOutcome {
    Ready(*mut u8),
    Blocked(SwitchPlan),
}

/// 作用域句柄 = 当前嵌套深度（1-based）。裸机句柄被编码成伪 `*mut QlScope`，
/// 从不解引用；这里保留深度值以便校验"必须是最内层"。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ScopeHandle {
    depth: u16,
}

impl ScopeHandle {
    /// 从裸机 ABI 的伪指针编码恢复句柄（depth 来自 *mut QlScope 的整数值）。
    pub(crate) const fn from_depth(depth: u16) -> Self {
        Self { depth }
    }
    pub(crate) const fn depth(self) -> u16 {
        self.depth
    }
}

/// 调度器统计（与宿主 `RuntimeStats` 同名字段；裸机不对外暴露 ABI）。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SchedStats {
    pub(crate) tasks_spawned: u64,
    pub(crate) tasks_freed: u64,
    pub(crate) tasks_detached: u64,
    pub(crate) context_switches: u64,
    pub(crate) parks: u64,
    pub(crate) wakes: u64,
}

/// 契约违例 / 资源耗尽。全部不可恢复：调用方把 `Display` 文案交给陷阱层。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SchedError {
    TaskPoolExhausted {
        capacity: usize,
    },
    StackPoolExhausted {
        capacity: usize,
    },
    EnvTooLarge {
        requested: usize,
        capacity: usize,
    },
    OutTooLarge {
        requested: usize,
        capacity: usize,
    },
    NullEnv {
        env_size: usize,
    },
    NullTaskHandle,
    InvalidTaskHandle,
    InvalidIndex,
    DoubleJoin {
        id: u64,
    },
    JoinDetached {
        id: u64,
    },
    JoinSelf {
        id: u64,
    },
    MultipleWaiters {
        id: u64,
    },
    DetachTwice {
        id: u64,
    },
    DetachJoined {
        id: u64,
    },
    CancelDetached {
        id: u64,
    },
    FreeDetached {
        id: u64,
    },
    FreeUnfinished {
        id: u64,
    },
    FreeScopeAttached {
        id: u64,
    },
    ParkRoot,
    NullScopeHandle,
    ScopeOrderViolation,
    ScopeStackOverflow {
        capacity: usize,
    },
    NoActiveScope,
    FinishWithOpenScopes {
        id: u64,
        count: u16,
    },
    Deadlock {
        current_id: Option<u64>,
        current_reason: &'static str,
        ready: usize,
        root_suspended: bool,
        root_runnable: bool,
        waiting_on: Option<u64>,
    },
}

impl fmt::Display for SchedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TaskPoolExhausted { capacity } => write!(
                f,
                "task pool exhausted: cannot create fiber; all {capacity} task slots are in use \
                 (QL_BARE_TASK_SLOTS)"
            ),
            Self::StackPoolExhausted { capacity } => write!(
                f,
                "stack overflow: no free stack in the static pool; all {capacity} slots are in \
                 use (QL_BARE_STACK_SLOTS)"
            ),
            Self::EnvTooLarge {
                requested,
                capacity,
            } => write!(
                f,
                "qlrt_task_spawn: env_size {requested} exceeds the bare static env buffer \
                 ({capacity} bytes, QL_BARE_ENV_BYTES)"
            ),
            Self::OutTooLarge {
                requested,
                capacity,
            } => write!(
                f,
                "qlrt_task_spawn: out_size {requested} exceeds the bare static result buffer \
                 ({capacity} bytes, QL_BARE_OUT_BYTES)"
            ),
            Self::NullEnv { .. } => write!(f, "qlrt_task_spawn: env is null but env_size > 0"),
            Self::NullTaskHandle => write!(f, "null task handle"),
            Self::InvalidTaskHandle => {
                write!(f, "invalid task handle (not a live bare task slot)")
            }
            Self::InvalidIndex => write!(f, "internal scheduler error: invalid task index"),
            Self::DoubleJoin { id } => {
                write!(f, "double join: fiber #{id} has already been joined")
            }
            Self::JoinDetached { id } => write!(
                f,
                "join of detached fiber #{id}: detach transferred ownership to the runtime"
            ),
            Self::JoinSelf { id } => write!(f, "join on self (fiber #{id}): this would deadlock"),
            Self::MultipleWaiters { id } => write!(
                f,
                "fiber #{id} already has a joiner; S0 allows a single waiter"
            ),
            Self::DetachTwice { id } => write!(f, "detach of already-detached fiber #{id}"),
            Self::DetachJoined { id } => write!(
                f,
                "detach of already-joined fiber #{id}: the handle was consumed"
            ),
            Self::CancelDetached { id } => {
                write!(f, "cancel of detached fiber #{id}: the handle was consumed")
            }
            Self::FreeDetached { id } => write!(
                f,
                "free of detached fiber #{id}: the runtime owns it and frees it on completion"
            ),
            Self::FreeUnfinished { id } => write!(
                f,
                "free of unfinished fiber #{id}: join (or cancel then join) it first"
            ),
            Self::FreeScopeAttached { id } => write!(
                f,
                "free of scope-attached fiber #{id}: qlrt_scope_exit owns it"
            ),
            Self::ParkRoot => write!(
                f,
                "qlrt_task_park: cannot park the root context; use qlrt_task_yield instead"
            ),
            Self::NullScopeHandle => write!(f, "qlrt_scope_exit: null scope handle"),
            Self::ScopeOrderViolation => write!(
                f,
                "qlrt_scope_exit: scope is not the innermost active scope (exit out of order)"
            ),
            Self::ScopeStackOverflow { capacity } => write!(
                f,
                "qlrt_scope_enter: scope nesting exceeds the bare static scope stack \
                 ({capacity} levels, QL_BARE_SCOPE_DEPTH)"
            ),
            Self::NoActiveScope => write!(
                f,
                "qlrt_scope_spawn: no active scope; wrap the spawn in qlrt_scope_enter"
            ),
            Self::FinishWithOpenScopes { id, count } => {
                write!(f, "fiber #{id} finished with {count} scope(s) still open")
            }
            Self::Deadlock {
                current_id,
                current_reason,
                ready,
                root_suspended,
                root_runnable,
                waiting_on,
            } => {
                let waiting_on = *waiting_on;
                match current_id {
                    Some(id) => {
                        let reason = if current_reason.is_empty() {
                            "nothing"
                        } else {
                            current_reason
                        };
                        write!(
                            f,
                            "deadlock: no runnable task; current = fiber #{id} (blocked on \
                             {reason}); ready queue = {ready}; root suspended = \
                             {root_suspended}, root runnable = {root_runnable}, root waiting on = "
                        )?;
                    }
                    None => write!(
                        f,
                        "deadlock: no runnable task; current = root context (root is blocked \
                         ({current_reason})); ready queue = {ready}; root suspended = \
                         {root_suspended}, root runnable = {root_runnable}, root waiting on = "
                    )?,
                }
                match waiting_on {
                    Some(id) => write!(f, "fiber #{id}"),
                    None => write!(f, "none"),
                }
            }
        }
    }
}

impl From<TaskTableError> for SchedError {
    fn from(error: TaskTableError) -> Self {
        match error {
            TaskTableError::PoolExhausted { capacity } => {
                SchedError::TaskPoolExhausted { capacity }
            }
            TaskTableError::EnvTooLarge {
                requested,
                capacity,
            } => SchedError::EnvTooLarge {
                requested,
                capacity,
            },
            TaskTableError::OutTooLarge {
                requested,
                capacity,
            } => SchedError::OutTooLarge {
                requested,
                capacity,
            },
            TaskTableError::InvalidIndex => SchedError::InvalidIndex,
        }
    }
}

impl From<StackPoolError> for SchedError {
    fn from(_error: StackPoolError) -> Self {
        // 栈池错误在上层（backend）已翻译成带任务编号的栈溢出文案；
        // 状态机自己不会直接接触栈池，这里保底映射成内部错误。
        SchedError::InvalidIndex
    }
}

/// 一个作用域槽：只记录挂靠任务的表下标（按 spawn 顺序）。
#[derive(Clone, Copy)]
struct ScopeSlot<const TASKS: usize> {
    tasks: ReadyRing<TASKS>,
}

impl<const TASKS: usize> ScopeSlot<TASKS> {
    const fn new() -> Self {
        Self {
            tasks: ReadyRing::new(),
        }
    }
}

/// 固定深度的 nursery 作用域栈。
pub(crate) struct ScopeStack<const DEPTH: usize, const TASKS: usize> {
    slots: [ScopeSlot<TASKS>; DEPTH],
    depth: usize,
}

impl<const DEPTH: usize, const TASKS: usize> ScopeStack<DEPTH, TASKS> {
    pub(crate) const fn new() -> Self {
        assert!(DEPTH >= 1, "作用域栈至少要有 1 层");
        Self {
            slots: [ScopeSlot::new(); DEPTH],
            depth: 0,
        }
    }

    /// 当前嵌套深度。
    pub(crate) const fn depth(&self) -> usize {
        self.depth
    }

    /// 打开一层作用域，返回 1-based 深度句柄。
    pub(crate) fn push(&mut self) -> Result<ScopeHandle, SchedError> {
        if self.depth >= DEPTH {
            return Err(SchedError::ScopeStackOverflow { capacity: DEPTH });
        }
        self.depth += 1;
        self.slots[self.depth - 1].tasks.clear();
        Ok(ScopeHandle {
            depth: self.depth as u16,
        })
    }

    /// 把任务挂到最内层作用域。
    pub(crate) fn attach(&mut self, task: u16) -> Result<(), SchedError> {
        if self.depth == 0 {
            return Err(SchedError::NoActiveScope);
        }
        if !self.slots[self.depth - 1].tasks.push_back(task) {
            // 容量 = 任务表容量，且每个任务只会挂一次，理论上不可达。
            return Err(SchedError::InvalidIndex);
        }
        Ok(())
    }

    /// 把任务从所有作用域里摘除（detach 路径）。
    pub(crate) fn detach(&mut self, task: u16) {
        let mut index = 0;
        while index < self.depth {
            self.slots[index].tasks.remove(task);
            index += 1;
        }
    }

    /// 关闭最内层作用域，返回其挂靠任务（spawn 顺序）。
    pub(crate) fn pop(&mut self, handle: ScopeHandle) -> Result<ReadyRing<TASKS>, SchedError> {
        if handle.depth == 0 {
            return Err(SchedError::NullScopeHandle);
        }
        if handle.depth as usize != self.depth {
            return Err(SchedError::ScopeOrderViolation);
        }
        self.depth -= 1;
        let tasks = self.slots[self.depth].tasks;
        self.slots[self.depth].tasks.clear();
        Ok(tasks)
    }
}

/// 调度器状态机。
pub(crate) struct SchedCore<
    const TASKS: usize,
    const ENV_BYTES: usize,
    const OUT_BYTES: usize,
    const SCOPE_DEPTH: usize,
> {
    tasks: TaskTable<TASKS, ENV_BYTES, OUT_BYTES>,
    ready: ReadyRing<TASKS>,
    scopes: ScopeStack<SCOPE_DEPTH, TASKS>,
    /// 当前执行的 fiber 下标；[`NO_TASK`] 表示根上下文。
    current: u16,
    /// 最近一次调度决策里"从谁切走"；S5.2 的保存路径用它挑选保存区。
    previous: u16,
    root_suspended: bool,
    root_runnable: bool,
    root_waiting_on: u16,
    root_wait_reason: &'static str,
    /// 已完成但栈尚未释放的任务（不能在自己的栈上释放自己的栈）。
    reaping: ReadyRing<TASKS>,
    stats: SchedStats,
}

impl<const TASKS: usize, const ENV_BYTES: usize, const OUT_BYTES: usize, const SCOPE_DEPTH: usize>
    SchedCore<TASKS, ENV_BYTES, OUT_BYTES, SCOPE_DEPTH>
{
    /// 建一个只有根上下文在运行的调度器。
    pub(crate) const fn new() -> Self {
        Self {
            tasks: TaskTable::new(),
            ready: ReadyRing::new(),
            scopes: ScopeStack::new(),
            current: NO_TASK,
            previous: NO_TASK,
            root_suspended: false,
            root_runnable: false,
            root_waiting_on: NO_TASK,
            root_wait_reason: "",
            reaping: ReadyRing::new(),
            stats: SchedStats {
                tasks_spawned: 0,
                tasks_freed: 0,
                tasks_detached: 0,
                context_switches: 0,
                parks: 0,
                wakes: 0,
            },
        }
    }

    // ---- 只读查询 ----

    pub(crate) fn stats(&self) -> SchedStats {
        self.stats
    }

    pub(crate) fn live_tasks(&self) -> usize {
        self.tasks.used()
    }

    pub(crate) fn current(&self) -> u16 {
        self.current
    }

    pub(crate) fn previous(&self) -> u16 {
        self.previous
    }

    pub(crate) fn ready_len(&self) -> usize {
        self.ready.len()
    }

    pub(crate) fn current_ptr(&self) -> *mut QlTask<ENV_BYTES, OUT_BYTES> {
        if self.current == NO_TASK {
            core::ptr::null_mut()
        } else {
            self.tasks.ptr(self.current)
        }
    }

    pub(crate) fn task_ptr(&self, index: u16) -> *mut QlTask<ENV_BYTES, OUT_BYTES> {
        self.tasks.ptr(index)
    }

    /// 句柄 → 下标；null 与失效句柄给出不同错误（与宿主陷阱文案对齐）。
    pub(crate) fn require(
        &self,
        task: *mut QlTask<ENV_BYTES, OUT_BYTES>,
    ) -> Result<u16, SchedError> {
        if task.is_null() {
            return Err(SchedError::NullTaskHandle);
        }
        self.tasks
            .index_of(task)
            .ok_or(SchedError::InvalidTaskHandle)
    }

    /// 任务记录只读视图（调用方保证下标来自 [`Self::require`] 或内部结构）。
    pub(crate) fn record(&self, index: u16) -> &QlTask<ENV_BYTES, OUT_BYTES> {
        self.tasks.get(index)
    }

    // ---- spawn ----

    /// 登记一个新任务并放入就绪队列（**不切换**，与宿主一致）。
    ///
    /// `stack_slot` 由平台后端从静态栈池申请；失败时调用方负责归还栈槽。
    /// `initial_sp` 是 S5.2 启动帧的栈顶（S5.1 只记录，不使用）。
    ///
    /// # Safety
    ///
    /// `env_size > 0` 时 `env` 必须可读 `env_size` 字节。
    // ABI 参数与宿主 `qlrt_task_spawn` 一一对应；拆成结构体会让 ABI 适配层多一层包装，
    // 而这里只是一次内部调用，保持参数平铺更贴近冻结的符号表面。
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn spawn(
        &mut self,
        thunk: extern "C" fn(*mut u8, *mut u8),
        env: *const u8,
        env_size: usize,
        out_size: usize,
        stack_slot: u16,
        initial_sp: *mut u8,
        attach_to_scope: bool,
    ) -> Result<u16, SchedError> {
        if env_size > 0 && env.is_null() {
            return Err(SchedError::NullEnv { env_size });
        }
        if attach_to_scope && self.scopes.depth() == 0 {
            return Err(SchedError::NoActiveScope);
        }
        // SAFETY: 由调用方保证 env 可读；容量校验在 allocate 内完成。
        let index = unsafe { self.tasks.allocate(thunk, env, env_size, out_size) }?;
        {
            let record = self.tasks.get_mut(index);
            record.state = TaskState::Ready;
            record.stack_slot = stack_slot;
            record.sp = initial_sp;
        }
        if attach_to_scope {
            if let Err(error) = self.scopes.attach(index) {
                // 回滚：作用域挂靠失败时不能留下半个任务。
                let _ = self.tasks.free(index);
                return Err(error);
            }
            let scope = self.scopes.depth() as u16;
            self.tasks.get_mut(index).scope = scope;
        }
        if !self.ready.push_back(index) {
            if attach_to_scope {
                self.scopes.detach(index);
            }
            let _ = self.tasks.free(index);
            return Err(SchedError::TaskPoolExhausted { capacity: TASKS });
        }
        self.stats.tasks_spawned = self.stats.tasks_spawned.saturating_add(1);
        Ok(index)
    }

    // ---- 调度决策 ----

    /// 记录一次上下文恢复：切回根上下文后清掉根的挂起状态；切回 fiber 后恢复
    /// Running 并清掉阻塞原因。
    ///
    /// 平台后端在**每次真的完成切换**后必须调用（S5.2 的 `switch` 返回处）。
    pub(crate) fn resume_context(&mut self) {
        if self.current == NO_TASK {
            self.root_suspended = false;
            self.root_runnable = false;
            self.root_waiting_on = NO_TASK;
            self.root_wait_reason = "";
            return;
        }
        let index = self.current;
        let record = self.tasks.get_mut(index);
        record.state = TaskState::Running;
        record.wait_reason = "";
        record.wait_target = NO_TASK;
    }

    /// 根上下文让出：把就绪队列跑到排空再回来（宿主 `yield_now` 的根分支）。
    pub(crate) fn yield_now(&mut self) -> Result<SwitchPlan, SchedError> {
        if self.current == NO_TASK {
            if self.ready.is_empty() {
                return Ok(SwitchPlan::Stay);
            }
            self.root_suspended = true;
            self.root_runnable = true;
            self.root_waiting_on = NO_TASK;
            self.root_wait_reason = "yield";
            return self.resolve_next();
        }
        let current = self.current;
        {
            let record = self.tasks.get_mut(current);
            record.state = TaskState::Ready;
        }
        if !self.ready.push_back(current) {
            // 队列容量 = 任务表容量，且任务已从 Running 摘出，理论上不可达。
            return Err(SchedError::InvalidIndex);
        }
        self.resolve_next()
    }

    /// 中断里 `wake` 之后请求的延迟抢占（S5.2 / B-03）。
    ///
    /// ISR 不允许直接切栈（B-04），但被唤醒的任务应当尽快运行：把被打断的 fiber
    /// 放回就绪队尾、挑选下一个可运行上下文，真正的换栈由平台后端挂 PendSV 完成。
    ///
    /// 不变量：
    /// - **根上下文不被抢占**：根没有"被挂起"的登记，只能自己通过 join/yield
    ///   让出 CPU；否则唤醒后的 fiber 跑完也回不到一个可被调度的根上下文。
    /// - 队列里没有别的可运行任务时返回 `Stay`（避免把当前 fiber 推回队列却
    ///   又选中它自己，造成"Running 的任务还在就绪环里"的重复调度）。
    pub(crate) fn preempt_from_isr(&mut self) -> Result<SwitchPlan, SchedError> {
        if self.current == NO_TASK {
            return Ok(SwitchPlan::Stay);
        }
        let current = self.current;
        if self.ready.is_empty() {
            return Ok(SwitchPlan::Stay);
        }
        {
            let record = self.tasks.get_mut(current);
            if record.state != TaskState::Running {
                return Ok(SwitchPlan::Stay);
            }
            record.state = TaskState::Ready;
        }
        if !self.ready.push_back(current) {
            // 容量 = 任务表容量，且当前任务刚从 Running 摘出，理论上不可达。
            return Err(SchedError::InvalidIndex);
        }
        self.resolve_next()
    }

    /// park 当前 fiber：直到有人 [`Self::wake`] 才继续；根上下文 park 是 trap。
    pub(crate) fn park(&mut self) -> Result<SwitchPlan, SchedError> {
        if self.current == NO_TASK {
            return Err(SchedError::ParkRoot);
        }
        self.stats.parks = self.stats.parks.saturating_add(1);
        let current = self.current;
        if self.tasks.get_mut(current).wake_pending {
            self.tasks.get_mut(current).wake_pending = false;
            return Ok(SwitchPlan::Stay);
        }
        self.suspend("park", None)
    }

    /// 唤醒任务：Blocked → Ready 入队；Running → 只置 `wake_pending`；
    /// Ready/Done 静默忽略（宿主语义）。
    pub(crate) fn wake(&mut self, task: u16) -> Result<(), SchedError> {
        let record = self.tasks.get_mut(task);
        match record.state {
            TaskState::Blocked => {
                record.state = TaskState::Ready;
                if !self.ready.push_back(task) {
                    return Err(SchedError::InvalidIndex);
                }
                self.stats.wakes = self.stats.wakes.saturating_add(1);
            }
            TaskState::Running => {
                record.wake_pending = true;
                self.stats.wakes = self.stats.wakes.saturating_add(1);
            }
            TaskState::Ready | TaskState::Done | TaskState::Free => {}
        }
        Ok(())
    }

    /// 阻塞当前上下文并挑选下一个可运行上下文。
    ///
    /// `target` 是等待目标（join 用），仅用于诊断文案与 `wait_target`。
    fn suspend(
        &mut self,
        reason: &'static str,
        target: Option<u16>,
    ) -> Result<SwitchPlan, SchedError> {
        if self.current == NO_TASK {
            // 根上下文：唤醒许可可能已经到（根 yield 让自己可运行），先消费。
            if self.root_runnable {
                self.root_runnable = false;
                return Ok(SwitchPlan::Stay);
            }
            self.root_suspended = true;
            self.root_waiting_on = target.unwrap_or(NO_TASK);
            self.root_wait_reason = reason;
            return self.resolve_next();
        }
        let current = self.current;
        {
            let record = self.tasks.get_mut(current);
            if record.wake_pending {
                // 阻塞前已收到唤醒：不进入阻塞，让调用方重新检查条件（不丢唤醒）。
                record.wake_pending = false;
                return Ok(SwitchPlan::Stay);
            }
            record.state = TaskState::Blocked;
            record.wait_reason = reason;
            record.wait_target = target.unwrap_or(NO_TASK);
        }
        self.resolve_next()
    }

    /// 完成当前 fiber：写入 Done、唤醒 join 等待者、把栈交给下个上下文回收。
    pub(crate) fn finish_current(&mut self) -> Result<SwitchPlan, SchedError> {
        if self.current == NO_TASK {
            return Err(SchedError::InvalidTaskHandle);
        }
        let current = self.current;
        let id = self.tasks.get(current).id;
        let open_scopes = self.tasks.get(current).scopes_opened;
        if open_scopes != 0 {
            return Err(SchedError::FinishWithOpenScopes {
                id,
                count: open_scopes,
            });
        }
        let joiner = {
            let record = self.tasks.get_mut(current);
            record.state = TaskState::Done;
            record.wait_reason = "";
            record.wait_target = NO_TASK;
            let joiner = record.joiner;
            record.joiner = Waiter::None;
            joiner
        };
        match joiner {
            Waiter::None => {}
            Waiter::Root => self.root_runnable = true,
            Waiter::Task(waiter) => {
                if self.tasks.get(waiter).state == TaskState::Blocked {
                    self.tasks.get_mut(waiter).state = TaskState::Ready;
                    if !self.ready.push_back(waiter) {
                        return Err(SchedError::InvalidIndex);
                    }
                }
            }
        }
        if !self.reaping.push_back(current) {
            return Err(SchedError::InvalidIndex);
        }
        self.resolve_next()
    }

    /// 释放一个已完成任务的栈槽；若它已 detach，顺带释放任务记录。
    ///
    /// 调用方必须把返回的栈下标归还给栈池。
    pub(crate) fn reap_finished(&mut self) -> Option<ReapItem> {
        let index = self.reaping.pop_front()?;
        let record = self.tasks.get_mut(index);
        let stack_slot = record.stack_slot;
        record.stack_slot = NO_STACK;
        if record.detached {
            if self.tasks.free(index).is_ok() {
                self.stats.tasks_freed = self.stats.tasks_freed.saturating_add(1);
            }
            return Some(match stack_slot {
                NO_STACK => ReapItem::Record,
                slot => ReapItem::RecordAndStack(slot),
            });
        }
        Some(match stack_slot {
            NO_STACK => ReapItem::Nothing,
            slot => ReapItem::Stack(slot),
        })
    }

    /// 弹出就绪队列并挑选下一个上下文；无可用上下文时构造死锁诊断。
    fn resolve_next(&mut self) -> Result<SwitchPlan, SchedError> {
        let previous = self.current;
        if let Some(index) = self.ready.pop_front() {
            let record = self.tasks.get_mut(index);
            debug_assert_eq!(record.state, TaskState::Ready);
            record.state = TaskState::Running;
            self.previous = previous;
            self.current = index;
            self.stats.context_switches = self.stats.context_switches.saturating_add(1);
            return Ok(if index == previous {
                SwitchPlan::Stay
            } else {
                SwitchPlan::ToTask(index)
            });
        }
        if self.root_suspended && self.root_runnable {
            self.previous = previous;
            self.current = NO_TASK;
            self.stats.context_switches = self.stats.context_switches.saturating_add(1);
            return Ok(if previous == NO_TASK {
                SwitchPlan::Stay
            } else {
                SwitchPlan::ToRoot
            });
        }
        Err(self.deadlock())
    }

    fn deadlock(&self) -> SchedError {
        let current_id = if self.current == NO_TASK {
            None
        } else {
            Some(self.tasks.get(self.current).id)
        };
        let current_reason = if self.current == NO_TASK {
            self.root_wait_reason
        } else {
            self.tasks.get(self.current).wait_reason
        };
        let waiting_on = if self.root_waiting_on == NO_TASK {
            None
        } else {
            Some(self.tasks.get(self.root_waiting_on).id)
        };
        SchedError::Deadlock {
            current_id,
            current_reason,
            ready: self.ready.len(),
            root_suspended: self.root_suspended,
            root_runnable: self.root_runnable,
            waiting_on,
        }
    }

    // ---- join / 结果 / 所有权 ----

    /// 阻塞 join：已完成立即返回结果指针；否则登记唯一等待者并返回切换决策。
    ///
    /// 若返回 [`JoinOutcome::Blocked`]，后端在切回本上下文后必须调用
    /// [`Self::complete_join`] 把句柄标记为已消费并取结果。
    pub(crate) fn join(&mut self, task: u16) -> Result<JoinOutcome, SchedError> {
        let record = self.tasks.get(task);
        let id = record.id;
        if record.joined {
            return Err(SchedError::DoubleJoin { id });
        }
        if record.detached {
            return Err(SchedError::JoinDetached { id });
        }
        if record.is_done() {
            self.tasks.get_mut(task).joined = true;
            return Ok(JoinOutcome::Ready(
                self.tasks.get_mut(task).out.as_mut_ptr(),
            ));
        }
        if self.current == task {
            return Err(SchedError::JoinSelf { id });
        }
        if self.tasks.get(task).joiner != Waiter::None {
            return Err(SchedError::MultipleWaiters { id });
        }
        let joiner = if self.current == NO_TASK {
            Waiter::Root
        } else {
            Waiter::Task(self.current)
        };
        self.tasks.get_mut(task).joiner = joiner;
        let plan = self.suspend("join", Some(task))?;
        Ok(JoinOutcome::Blocked(plan))
    }

    /// join 被唤醒后收尾：标记句柄已消费并返回结果缓冲。
    pub(crate) fn complete_join(&mut self, task: u16) -> Result<*mut u8, SchedError> {
        let record = self.tasks.get_mut(task);
        record.joined = true;
        Ok(record.out.as_mut_ptr())
    }

    /// 非阻塞轮询。
    pub(crate) fn try_join(&self, task: u16) -> bool {
        self.tasks.get(task).is_done()
    }

    /// 结果指针；未完成返回 null。
    pub(crate) fn result(&self, task: u16) -> *mut u8 {
        let record = self.tasks.get(task);
        if record.is_done() {
            record.out.as_ptr() as *mut u8
        } else {
            core::ptr::null_mut()
        }
    }

    /// 协作式取消标志置位；对 detached 句柄是违约（宿主语义）。
    pub(crate) fn cancel(&mut self, task: u16) -> Result<(), SchedError> {
        let record = self.tasks.get_mut(task);
        if record.detached {
            return Err(SchedError::CancelDetached { id: record.id });
        }
        record.cancelled = true;
        Ok(())
    }

    /// 取消标志读取（对 null 句柄返回 false 由 ABI 层处理）。
    pub(crate) fn is_cancelled(&self, task: u16) -> bool {
        self.tasks.get(task).cancelled
    }

    /// 释放已完成任务的句柄与静态缓冲；返回要归还池子的栈槽。
    pub(crate) fn free(&mut self, task: u16) -> Result<Option<u16>, SchedError> {
        let record = self.tasks.get(task);
        let id = record.id;
        if record.detached {
            return Err(SchedError::FreeDetached { id });
        }
        if !record.is_done() {
            return Err(SchedError::FreeUnfinished { id });
        }
        if record.scope != NO_SCOPE {
            return Err(SchedError::FreeScopeAttached { id });
        }
        Ok(self.free_record(task))
    }

    /// 转后台：已完成则立即回收记录，未完成则标记 detached 交给回收路径。
    pub(crate) fn detach(&mut self, task: u16) -> Result<Option<u16>, SchedError> {
        let record = self.tasks.get(task);
        let id = record.id;
        if record.detached {
            return Err(SchedError::DetachTwice { id });
        }
        if record.joined {
            return Err(SchedError::DetachJoined { id });
        }
        self.unlink_scope(task);
        if self.tasks.get(task).is_done() {
            return Ok(self.free_record(task));
        }
        self.tasks.get_mut(task).detached = true;
        self.stats.tasks_detached = self.stats.tasks_detached.saturating_add(1);
        Ok(None)
    }

    /// 释放记录并把栈槽交还调用方；不检查所有权（调用方必须先校验）。
    fn free_record(&mut self, task: u16) -> Option<u16> {
        self.reaping.remove(task);
        let stack_slot = self.tasks.get(task).stack_slot;
        if self.tasks.free(task).is_ok() {
            self.stats.tasks_freed = self.stats.tasks_freed.saturating_add(1);
        }
        if stack_slot == NO_STACK {
            None
        } else {
            Some(stack_slot)
        }
    }

    fn unlink_scope(&mut self, task: u16) {
        if self.tasks.get(task).scope != NO_SCOPE {
            self.scopes.detach(task);
            self.tasks.get_mut(task).scope = NO_SCOPE;
        }
    }

    // ---- nursery 作用域 ----

    /// 打开一层 nursery 作用域。
    pub(crate) fn scope_enter(&mut self) -> Result<ScopeHandle, SchedError> {
        let handle = self.scopes.push()?;
        if self.current != NO_TASK {
            let record = self.tasks.get_mut(self.current);
            record.scopes_opened = record.scopes_opened.saturating_add(1);
        }
        Ok(handle)
    }

    /// 关闭最内层作用域：
    /// - 已完成的任务直接标记 joined、释放记录，栈槽放进 `released`；
    /// - 未完成的任务按 spawn 顺序放进 `pending`，由调用方逐个 join。
    pub(crate) fn scope_exit(
        &mut self,
        handle: ScopeHandle,
    ) -> Result<ScopeExit<TASKS>, SchedError> {
        let mut tasks = self.scopes.pop(handle)?;
        if self.current != NO_TASK {
            let record = self.tasks.get_mut(self.current);
            record.scopes_opened = record.scopes_opened.saturating_sub(1);
        }
        let mut pending = ReadyRing::new();
        let mut released = ReadyRing::new();
        while let Some(task) = tasks.pop_front() {
            let record = self.tasks.get(task);
            if record.detached {
                // 防御：detach 已把任务从作用域摘除；这里避免把转后台的任务重新 join。
                continue;
            }
            if record.is_done() {
                self.tasks.get_mut(task).joined = true;
                self.tasks.get_mut(task).scope = NO_SCOPE;
                if let Some(slot) = self.free_record(task) {
                    // 容量 = TASKS，pending 与 released 不可能同时超限。
                    let _ = released.push_back(slot);
                }
            } else {
                let _ = pending.push_back(task);
            }
        }
        Ok(ScopeExit { pending, released })
    }

    /// 作用域内某个任务 join 完成后回收记录，返回要归还池子的栈槽。
    pub(crate) fn release_scope_task(&mut self, task: u16) -> Result<Option<u16>, SchedError> {
        let record = self.tasks.get(task);
        let id = record.id;
        if !record.is_done() {
            return Err(SchedError::FreeUnfinished { id });
        }
        self.tasks.get_mut(task).joined = true;
        self.tasks.get_mut(task).scope = NO_SCOPE;
        Ok(self.free_record(task))
    }

    /// 已 detach 的任务（作用域关闭路径用来跳过）。
    pub(crate) fn is_detached(&self, task: u16) -> bool {
        self.tasks.get(task).detached
    }

    /// 任务记录的 `sp` 字段地址；S5.2 的 PendSV 保存区写这里。
    pub(crate) fn sp_slot(&mut self, task: u16) -> *mut *mut u8 {
        core::ptr::addr_of_mut!(self.tasks.get_mut(task).sp)
    }

    /// 根上下文的栈指针槽由后端单独保存；这里暴露"当前是否根"给切换路径。
    pub(crate) fn is_root_current(&self) -> bool {
        self.current == NO_TASK
    }
}

/// 一次回收动作的结果。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReapItem {
    /// 只释放了栈槽（记录等 join/free 回收）。
    Stack(u16),
    /// 只释放了记录（任务没有栈槽，理论上不出现）。
    Record,
    /// 记录与栈槽都释放（detach 完成）。
    RecordAndStack(u16),
    /// 什么都没有（记录里没有栈槽）。
    Nothing,
}

#[cfg(test)]
#[path = "sched_tests.rs"]
mod tests;
