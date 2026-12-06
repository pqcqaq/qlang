//! owner 线程登记与跨线程唤醒队列（S4.0，ABI v1.3）。
//!
//! S4.0 仍然是每线程一个 M:1 调度器，但通道与受控阻塞 worker 需要"别的 OS 线程
//! 唤醒本线程上的某个上下文"。这里提供最小基础设施：
//!
//! - 每个第一次进入运行时的 OS 线程登记一个唯一的 [`OwnerEpoch`]（单调递增的
//!   `u64`）。用 epoch 而不是裸 `ThreadId`，是因为 OS 可能复用线程 id，裸 id 会让
//!   过期唤醒投递到新线程的调度器上（数据竞争）。
//! - 每个 owner 线程有一个 [`OwnerNotify`] 队列。外部线程只能把 [`WakeTarget`]
//!   投进目标 owner 的队列；任务状态的修改永远只发生在该任务所属的 owner 线程上。
//! - owner 线程在 `sched::take_next` 里排空队列，交给调度器唤醒对应上下文。
//!
//! 不变量：
//! 1. `REGISTRY` 里同一 epoch 只会出现一次；epoch 永不复用。
//! 2. 外部线程只 push 队列、绝不 dereference `*mut QlTask`；因此被投递的任务只要
//!    在 owner 排空之前保持存活（它正阻塞着，必然存活）就是安全的。
//! 3. 队列的 push/pop 由 `Mutex` 保护；数据（如通道元素）的可见性靠
//!    "写入者先完成写、再 push" + "owner 先 pop、再读" 的互斥序建立 happens-before。
//! 4. 登记表只增不删：线程退出时遗留一个 `Arc`，这是有意接受的每线程常量级泄漏
//!    （S4.0 没有线程 join 钩子；见 report 的 deferred 段）。

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::sched;
use super::task::QlTask;

/// 一个 OS 线程在运行时里的唯一身份。
pub(crate) type OwnerEpoch = u64;

/// 投递给 owner 的唤醒目标；`None` 表示根上下文（`*mut QlTask` 为 null）。
#[derive(Clone, Copy, Debug)]
struct WakeTarget {
    task: usize,
}

impl WakeTarget {
    fn root() -> Self {
        Self { task: 0 }
    }

    fn task(task: *mut QlTask) -> Self {
        Self {
            task: task as usize,
        }
    }
}

/// 单个 owner 线程的跨线程唤醒队列。
struct OwnerNotify {
    queue: Mutex<VecDeque<WakeTarget>>,
    cv: Condvar,
}

impl OwnerNotify {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
        }
    }

    fn push(&self, target: WakeTarget) {
        // 先写数据、后 push：与 owner 侧的 pop-then-read 构成 happens-before。
        let mut queue = self.queue.lock().unwrap_or_else(|error| error.into_inner());
        queue.push_back(target);
        drop(queue);
        self.cv.notify_one();
    }
}

thread_local! {
    /// 0 表示"本线程尚未登记"。
    static EPOCH: Cell<OwnerEpoch> = const { Cell::new(0) };
    static NOTIFY: RefCell<Option<Arc<OwnerNotify>>> = const { RefCell::new(None) };
}

static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);
/// 只增表：`(epoch, notify)`；线程数很少，线性查找足够。
static REGISTRY: Mutex<Vec<(OwnerEpoch, Arc<OwnerNotify>)>> = Mutex::new(Vec::new());

/// owner 线程惰性登记（幂等）；返回本线程的 epoch。
pub(crate) fn current_epoch() -> OwnerEpoch {
    let existing = EPOCH.with(Cell::get);
    if existing != 0 {
        return existing;
    }
    let epoch = NEXT_EPOCH.fetch_add(1, Ordering::Relaxed);
    let notify = Arc::new(OwnerNotify::new());
    NOTIFY.with(|slot| {
        *slot.borrow_mut() = Some(Arc::clone(&notify));
    });
    REGISTRY
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push((epoch, notify));
    EPOCH.with(|slot| slot.set(epoch));
    epoch
}

/// 已登记线程的 epoch；未登记返回 `None`（外部 worker 线程就是这种状态）。
pub(crate) fn registered_epoch() -> Option<OwnerEpoch> {
    let epoch = EPOCH.with(Cell::get);
    if epoch == 0 { None } else { Some(epoch) }
}

/// 把"唤醒任务 `task`（null 表示根上下文）"投递给 `owner`。
///
/// 同线程调用走直投路径（此时调用方可能持有通道锁，但调度器从不反向取通道锁，
/// 锁序是 通道 -> 调度器，安全）；跨线程只入队，绝不触碰目标线程的调度状态。
///
/// 返回 `false` 表示目标 owner 已不存在（线程已退出）；调用方可以把它当"唤醒丢失"，
/// 但此时目标上下文本来也不可能再运行。
pub(crate) fn notify(owner: OwnerEpoch, task: *mut QlTask) -> bool {
    if registered_epoch() == Some(owner) {
        // SAFETY: 同线程直投，调度器状态由本线程独占。
        unsafe { sched::deliver_wake(task) };
        return true;
    }
    let notifier = REGISTRY
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .find(|(epoch, _)| *epoch == owner)
        .map(|(_, notify)| Arc::clone(notify));
    match notifier {
        Some(notify) => {
            notify.push(if task.is_null() {
                WakeTarget::root()
            } else {
                WakeTarget::task(task)
            });
            true
        }
        None => false,
    }
}

/// owner 线程排空自己的唤醒队列并把唤醒交给调度器；返回投递条数。
///
/// 只能由 owner 线程调用（在 `sched::take_next` 的循环里）。
pub(crate) fn take_pending_wakes() -> usize {
    let Some(notify) = NOTIFY.with(|slot| slot.borrow().as_ref().cloned()) else {
        return 0;
    };
    let drained: Vec<WakeTarget> = {
        let mut queue = notify
            .queue
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if queue.is_empty() {
            return 0;
        }
        queue.drain(..).collect()
    };
    let delivered = drained.len();
    for target in drained {
        let task = target.task as *mut QlTask;
        // SAFETY: 同线程 owner 正在处理自己的队列；被投递的任务在本线程上阻塞，
        // 在排空之前不会消失。
        unsafe { sched::deliver_wake(task) };
    }
    delivered
}

/// owner 线程等待一条外部唤醒；`timeout == None` 表示无限等待。
///
/// 返回 `true` 表示被唤醒（队列里至少有一条）；`false` 只可能来自超时。
pub(crate) fn wait_for_wake(timeout: Option<Duration>) -> bool {
    let Some(notify) = NOTIFY.with(|slot| slot.borrow().as_ref().cloned()) else {
        return false;
    };
    let mut queue = notify
        .queue
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !queue.is_empty() {
        return true;
    }
    match timeout {
        None => {
            while queue.is_empty() {
                queue = notify
                    .cv
                    .wait(queue)
                    .unwrap_or_else(|error| error.into_inner());
            }
            true
        }
        Some(duration) => {
            let (guard, _) = notify
                .cv
                .wait_timeout(queue, duration)
                .unwrap_or_else(|error| error.into_inner());
            !guard.is_empty()
        }
    }
}

/// 供外部 worker 使用：投递"阻塞操作完成"唤醒。
///
/// 单独一个入口是为了让 worker 代码不必构造 `WakeTarget`；语义与 [`notify`] 相同。
pub(crate) fn notify_blocking_done(owner: OwnerEpoch, task: *mut QlTask) {
    let _ = notify(owner, task);
}
