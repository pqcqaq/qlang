//! 裸机静态任务表：固定槽位的任务记录池（S5.1）。
//!
//! 宿主实现用 `Box<QlTask>`，裸机没有分配器，因此任务记录放在静态数组里，
//! 句柄直接是指向数组元素的指针（与宿主 ABI 的 `*mut QlTask` 同形）。
//!
//! 句柄有效性由三层校验共同保证：
//! 1. 指针必须落在本表的 `[records, records + TASKS)` 区间内；
//! 2. 偏移必须恰好是记录大小的整数倍（排除指向记录中部的野指针）；
//! 3. 槽位已被占用且 `magic` 等于 [`TASK_MAGIC`]（排除释放后悬垂的旧句柄）。
//!
//! 任务记录本身是 `#[repr(C)]`，但它的字段布局只在 Rust 内部使用；C 侧只有
//! 不透明句柄，因此这里不需要冻结字段偏移。

/// 每个已占用任务记录的魔数（"QLRTBARE" 的 ASCII）。
pub(crate) const TASK_MAGIC: u64 = 0x514C_5254_4241_5245;

/// 无任务 / 无栈槽 / 无作用域 / 无等待目标的哨兵。
pub(crate) const NO_TASK: u16 = u16::MAX;
pub(crate) const NO_STACK: u16 = u16::MAX;
pub(crate) const NO_SCOPE: u16 = u16::MAX;

/// 任务生命周期状态（与宿主 `sched::TaskState` 对齐）。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum TaskState {
    /// 槽位空闲。
    #[default]
    Free,
    /// 在就绪队列里等待调度。
    Ready,
    /// 正在运行（同一时刻至多一个）。
    Running,
    /// 阻塞（park / join / 通道 / worker）。
    Blocked,
    /// 已结束，结果缓冲可用，等待 join/free 收尾。
    Done,
}

/// join 等待者：宿主用指针，裸机用索引以保持记录可 `Copy`。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Waiter {
    /// 没人等待。
    #[default]
    None,
    /// 根上下文（不在任务表里）在等。
    Root,
    /// 任务表下标在等。
    Task(u16),
}

/// 任务体签名：平台后端传入的 `thunk(env, out)`；与宿主 `fiber::task::Thunk` 同形。
pub(crate) type Thunk = extern "C" fn(*mut u8, *mut u8);

/// 裸机任务记录。所有容量都来自编译期常量，记录本身可平凡复制（静态表用）。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct QlTask<const ENV_BYTES: usize, const OUT_BYTES: usize> {
    /// 已占用时为 [`TASK_MAGIC`]，释放后清零。
    pub(crate) magic: u64,
    /// 稳定递增的任务编号（诊断用，只增不减）。
    pub(crate) id: u64,
    /// 任务体。
    pub(crate) thunk: Option<Thunk>,
    /// env 负载的静态副本。
    pub(crate) env: [u8; ENV_BYTES],
    /// env 有效字节数。
    pub(crate) env_size: usize,
    /// 结果缓冲（spawn 时清零）。
    pub(crate) out: [u8; OUT_BYTES],
    /// out 的有效字节数（spawn 时记录，thunk 只写这么多）。
    pub(crate) out_size: usize,
    /// 生命周期状态。
    pub(crate) state: TaskState,
    /// 协作式取消标志。
    pub(crate) cancelled: bool,
    /// 所有权是否已转交运行时（detach）。
    pub(crate) detached: bool,
    /// 是否已被 join 消耗。
    pub(crate) joined: bool,
    /// Running 期间收到的唤醒许可（下一次 park 直接返回）。
    pub(crate) wake_pending: bool,
    /// 本 fiber 打开且尚未关闭的作用域数（结束时必须为 0）。
    pub(crate) scopes_opened: u16,
    /// 挂靠的 nursery 作用域（1-based 深度），无则 [`NO_SCOPE`]。
    pub(crate) scope: u16,
    /// 占用的栈池下标，无则 [`NO_STACK`]。
    pub(crate) stack_slot: u16,
    /// 初始 / 已保存的栈指针（S5.2 的 PendSV 使用；S5.1 只保存初值）。
    pub(crate) sp: *mut u8,
    /// join 等待的目标任务下标，无则 [`NO_TASK`]。
    pub(crate) wait_target: u16,
    /// 阻塞原因（诊断文案，静态字符串）。
    pub(crate) wait_reason: &'static str,
    /// 谁在等待本任务结束。
    pub(crate) joiner: Waiter,
}

impl<const ENV_BYTES: usize, const OUT_BYTES: usize> QlTask<ENV_BYTES, OUT_BYTES> {
    /// 一块全零的"空闲"记录，供静态数组初始化。
    pub(crate) const fn empty() -> Self {
        Self {
            magic: 0,
            id: 0,
            thunk: None,
            env: [0; ENV_BYTES],
            env_size: 0,
            out: [0; OUT_BYTES],
            out_size: 0,
            state: TaskState::Free,
            cancelled: false,
            detached: false,
            joined: false,
            wake_pending: false,
            scopes_opened: 0,
            scope: NO_SCOPE,
            stack_slot: NO_STACK,
            sp: core::ptr::null_mut(),
            wait_target: NO_TASK,
            wait_reason: "",
            joiner: Waiter::None,
        }
    }

    /// 是否已完成（结果可读）。
    pub(crate) fn is_done(&self) -> bool {
        self.state == TaskState::Done
    }
}

/// 任务表操作错误。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TaskTableError {
    /// 任务槽位耗尽。
    PoolExhausted { capacity: usize },
    /// env 负载超过静态副本容量。
    EnvTooLarge { requested: usize, capacity: usize },
    /// 结果缓冲超过静态容量。
    OutTooLarge { requested: usize, capacity: usize },
    /// 下标非法（越界或槽位空闲）。
    InvalidIndex,
}

/// 固定容量的静态任务表。
pub(crate) struct TaskTable<const TASKS: usize, const ENV_BYTES: usize, const OUT_BYTES: usize> {
    records: [QlTask<ENV_BYTES, OUT_BYTES>; TASKS],
    occupied: [bool; TASKS],
    next_id: u64,
    used: usize,
}

impl<const TASKS: usize, const ENV_BYTES: usize, const OUT_BYTES: usize>
    TaskTable<TASKS, ENV_BYTES, OUT_BYTES>
{
    /// 建一张全空闲的表。`TASKS` 至少为 1。
    pub(crate) const fn new() -> Self {
        assert!(TASKS >= 1, "任务表至少要有 1 个槽");
        assert!(
            TASKS < NO_TASK as usize,
            "任务槽数必须小于 u16::MAX（哨兵值）"
        );
        Self {
            records: [QlTask::empty(); TASKS],
            occupied: [false; TASKS],
            next_id: 1,
            used: 0,
        }
    }

    /// 槽位总数。
    pub(crate) const fn capacity(&self) -> usize {
        TASKS
    }

    /// 已占用槽数。
    pub(crate) const fn used(&self) -> usize {
        self.used
    }

    /// 记录大小（字节），用于指针区间校验。
    const RECORD_SIZE: usize = core::mem::size_of::<QlTask<ENV_BYTES, OUT_BYTES>>();

    /// 表内第 `index` 个记录的地址（不论是否占用）。
    ///
    /// # Safety
    ///
    /// `index` 必须 `< TASKS`。
    pub(crate) fn ptr(&self, index: u16) -> *mut QlTask<ENV_BYTES, OUT_BYTES> {
        debug_assert!((index as usize) < TASKS);
        let base = self.records.as_ptr() as *mut QlTask<ENV_BYTES, OUT_BYTES>;
        // SAFETY: index < TASKS，指针落在数组内。
        unsafe { base.add(index as usize) }
    }

    /// 把外部句柄解析成表内下标；非法句柄返回 `None`。
    pub(crate) fn index_of(&self, task: *mut QlTask<ENV_BYTES, OUT_BYTES>) -> Option<u16> {
        let base = self.records.as_ptr() as usize;
        let address = task as usize;
        if address < base {
            return None;
        }
        let offset = address - base;
        if !offset.is_multiple_of(Self::RECORD_SIZE) {
            return None;
        }
        let index = offset / Self::RECORD_SIZE;
        if index >= TASKS {
            return None;
        }
        if !self.occupied[index] || self.records[index].magic != TASK_MAGIC {
            return None;
        }
        Some(index as u16)
    }

    /// 按已校验下标读取记录。
    pub(crate) fn get(&self, index: u16) -> &QlTask<ENV_BYTES, OUT_BYTES> {
        debug_assert!((index as usize) < TASKS);
        &self.records[index as usize]
    }

    /// 按已校验下标读写记录。
    pub(crate) fn get_mut(&mut self, index: u16) -> &mut QlTask<ENV_BYTES, OUT_BYTES> {
        debug_assert!((index as usize) < TASKS);
        &mut self.records[index as usize]
    }

    /// 分配一个任务槽并拷贝 env、清零 out。
    ///
    /// 校验顺序与宿主一致：先看容量（env/out），再找空槽；失败时表状态不变。
    ///
    /// # Safety
    ///
    /// `env_size > 0` 时 `env` 必须可读 `env_size` 字节。
    pub(crate) unsafe fn allocate(
        &mut self,
        thunk: Thunk,
        env: *const u8,
        env_size: usize,
        out_size: usize,
    ) -> Result<u16, TaskTableError> {
        if env_size > ENV_BYTES {
            return Err(TaskTableError::EnvTooLarge {
                requested: env_size,
                capacity: ENV_BYTES,
            });
        }
        if out_size > OUT_BYTES {
            return Err(TaskTableError::OutTooLarge {
                requested: out_size,
                capacity: OUT_BYTES,
            });
        }
        let index = match self.find_free() {
            Some(index) => index,
            None => {
                return Err(TaskTableError::PoolExhausted { capacity: TASKS });
            }
        };
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let record = &mut self.records[index];
        *record = QlTask::empty();
        record.magic = TASK_MAGIC;
        record.id = id;
        record.thunk = Some(thunk);
        record.env_size = env_size;
        record.out_size = out_size;
        if env_size > 0 {
            // SAFETY: 调用方保证 env 可读 env_size 字节；目标缓冲区容量已校验。
            unsafe {
                core::ptr::copy_nonoverlapping(env, record.env.as_mut_ptr(), env_size);
            }
        }
        self.occupied[index] = true;
        self.used += 1;
        Ok(index as u16)
    }

    /// 释放一个槽位（把记录清零，旧句柄随之失效）。
    pub(crate) fn free(&mut self, index: u16) -> Result<(), TaskTableError> {
        let slot = index as usize;
        if slot >= TASKS || !self.occupied[slot] {
            return Err(TaskTableError::InvalidIndex);
        }
        self.records[slot] = QlTask::empty();
        self.occupied[slot] = false;
        self.used -= 1;
        Ok(())
    }

    fn find_free(&self) -> Option<usize> {
        let mut index = 0;
        while index < TASKS {
            if !self.occupied[index] {
                return Some(index);
            }
            index += 1;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn noop(_env: *mut u8, _out: *mut u8) {}

    #[test]
    fn allocate_copies_env_and_zeroes_out() {
        let mut table = TaskTable::<2, 8, 4>::new();
        let payload = [1u8, 2, 3];
        let index = unsafe { table.allocate(noop, payload.as_ptr(), payload.len(), 4) }.unwrap();
        let record = table.get(index);
        assert_eq!(record.magic, TASK_MAGIC);
        assert_eq!(record.id, 1);
        assert_eq!(&record.env[..3], &payload);
        assert_eq!(&record.env[3..], &[0; 5]);
        assert_eq!(record.out, [0; 4]);
        assert_eq!(record.out_size, 4);
        assert_eq!(record.state, TaskState::Free);
        assert_eq!(table.used(), 1);
    }

    #[test]
    fn handles_round_trip_and_reject_strangers() {
        let mut table = TaskTable::<2, 8, 4>::new();
        let index = unsafe { table.allocate(noop, core::ptr::null(), 0, 0) }.unwrap();
        let handle = table.ptr(index);
        assert_eq!(table.index_of(handle), Some(index));
        assert_eq!(table.index_of(core::ptr::null_mut()), None);
        // 指向记录中部的指针（偏移不是记录大小的整数倍）必须被拒绝。
        let mid_record = (handle as *mut u8).wrapping_add(1) as *mut QlTask<8, 4>;
        assert_eq!(table.index_of(mid_record), None);
        // 释放后同一指针必须失效（魔数校验）。
        table.free(index).unwrap();
        assert_eq!(table.index_of(handle), None);
    }

    #[test]
    fn pool_exhaustion_and_reuse() {
        let mut table = TaskTable::<2, 8, 4>::new();
        let first = unsafe { table.allocate(noop, core::ptr::null(), 0, 0) }.unwrap();
        let second = unsafe { table.allocate(noop, core::ptr::null(), 0, 0) }.unwrap();
        assert_eq!(
            unsafe { table.allocate(noop, core::ptr::null(), 0, 0) },
            Err(TaskTableError::PoolExhausted { capacity: 2 })
        );
        table.free(first).unwrap();
        let reused = unsafe { table.allocate(noop, core::ptr::null(), 0, 0) }.unwrap();
        assert_eq!(reused, first);
        assert_eq!(table.get(second).id, 2);
        assert_eq!(table.get(reused).id, 3);
    }

    #[test]
    fn oversize_buffers_are_rejected_without_state_change() {
        let mut table = TaskTable::<1, 4, 2>::new();
        let mut payload = [0u8; 5];
        assert_eq!(
            unsafe { table.allocate(noop, payload.as_mut_ptr(), 5, 2) },
            Err(TaskTableError::EnvTooLarge {
                requested: 5,
                capacity: 4
            })
        );
        assert_eq!(
            unsafe { table.allocate(noop, payload.as_mut_ptr(), 1, 3) },
            Err(TaskTableError::OutTooLarge {
                requested: 3,
                capacity: 2
            })
        );
        assert_eq!(table.used(), 0);
    }

    #[test]
    fn free_twice_is_rejected() {
        let mut table = TaskTable::<1, 4, 2>::new();
        let index = unsafe { table.allocate(noop, core::ptr::null(), 0, 0) }.unwrap();
        assert_eq!(table.free(index), Ok(()));
        assert_eq!(table.free(index), Err(TaskTableError::InvalidIndex));
    }
}
