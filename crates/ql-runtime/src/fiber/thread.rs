//! 受控阻塞 worker（S4.0，ABI v1.3；S4.2 追加 `spawn_blocking`）。
//!
//! S4 不做 M:N、也不做 work stealing：fiber 永远只在它所属的 OS 线程上运行，
//! 跨线程只允许"投递唤醒"（见 [`super::owner`]）。本模块提供唯一的跨线程执行
//! 形态——**受控阻塞 worker**：一个固定大小的宿主线程池，只执行"会阻塞 OS 线程"
//! 的短任务（sleep、宿主阻塞调用），执行完把完成事件投递回任务所属 owner 的
//! 唤醒队列，由调度器恢复对应上下文。
//!
//! 这样 fiber 在等待时是 park 的（不占 OS 线程），而不是像 `std::thread::sleep`
//! 那样把整个调度器线程睡死。
//!
//! 关键不变量：
//! 1. worker 线程**不运行 fiber**、不碰调度器状态；它只执行 thunk/sleep 并把
//!    `(owner, task)` 投递给 owner 队列。因此不存在两个线程同时推进同一个
//!    任务的可能（S-05）。
//! 2. `Job` 在投递后由 worker 独占；`wait` 只读完成标志并在 owner 线程上
//!    重新检查，所以不存在"完成事件丢失"：即使 notify 早于阻塞，`block_*` 的
//!    待消费唤醒路径会让它立刻返回。
//! 3. worker 池大小固定（2..=4）；投递队列无界，但调用方每提交一个 job 就应该
//!    在 owner 上等待它完成，未等待的 job 仍会执行（结果只是没人回收句柄）。
//! 4. `env` 的所有权按入口区分：`qlrt_thread_spawn_blocking` 转移给运行时
//!    （worker 执行完释放），S4.2 的 `qlrt_thread_spawn_blocking_borrowed`
//!    只借用（调用方必须保证 env 在 `wait` 返回前有效）。
//! 5. 误用（等待未知 job、跨 owner 线程等待、在 worker 线程上调任务 ABI、
//!    env 为空但大小非零）都有确定诊断：本模块的 `wait` 对未知 id 返回 1，
//!    其余误用直接走可读 trap。
//! 6. S4.2 起 worker 上执行的 panic 被 `catch_unwind` 截获并记录为完成状态；
//!    等待方在 `wait` 里把它转成可读 trap（A-02：panic 不得穿过 fiber 栈）。
//!    注意裸 `extern "C"` thunk 的 panic 由 Rust ABI 自身 abort（不可 unwind），
//!    所以"panic 隔离"只对 `extern "C-unwind"` 入口（borrowed 版）成立。
//!
//! 等待原语：owner 线程在 [`super::owner::wait_for_wake`]（`Mutex` + `Condvar`，
//! 即 Windows 上 `WaitOnAddress` 的等价物）上休眠，直到 worker 投递完成事件
//! （S-10：外部等待不算死锁，调度器不会在这里报 deadlock trap）。

use std::alloc::{Layout, dealloc};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use super::owner::{self, OwnerEpoch};
use super::sched;
use super::task::QlTask;
use super::trap;

/// worker 池大小上限：S4 只承诺"少量受控并发"，不承诺无限并行。
const MAX_WORKERS: usize = 4;
/// worker 池大小的下限：至少 2，保证 `std.thread.sleep` 能演示真实并行。
const MIN_WORKERS: usize = 2;
/// `env` 缓冲的对齐（与 `std.atomic` 的堆单元一致，8 字节足够覆盖标量）。
const ENV_ALIGN: usize = 8;
/// job 正常结束。
const OUTCOME_OK: u8 = 1;
/// job 在 worker 上 panic；等待方据此把失败转成 trap。
const OUTCOME_PANICKED: u8 = 2;

/// 一个阻塞任务要执行的动作。
enum JobAction {
    /// 睡眠指定毫秒数。
    Sleep(u64),
    /// 宿主提供的 C-ABI thunk；`env` 的所有权随 job 转移。
    Thunk {
        function: extern "C" fn(*mut u8),
        /// 用 `usize` 存指针，让 `Job` 自动满足 `Send`/`Sync`（所有权独占）。
        env: usize,
        env_size: usize,
    },
    /// S4.2：宿主提供的 C-unwind thunk；`env` 仍归调用方借用（不释放）。
    ///
    /// 用 `C-unwind` 而不是 `C`，是为了让 worker 侧能 `catch_unwind` 截获 panic
    /// 并把"任务失败"作为完成状态交还给等待方（A-02）。QL 生成的工作函数不会
    /// unwind，所以对 QL 而言两种 ABI 完全等价。
    BorrowedThunk {
        function: extern "C-unwind" fn(*mut u8),
        env: usize,
    },
}

struct Job {
    action: JobAction,
    /// 发起者线程的 epoch 与当时的上下文（null = 根上下文）。
    owner: OwnerEpoch,
    task: usize,
    /// 完成标志；`Release`/`Acquire` 与 `outcome` 一起构成"完成事件"发布。
    done: AtomicBool,
    /// `OUTCOME_OK` / `OUTCOME_PANICKED`；在 `done` 之前以 `Release` 写入。
    outcome: AtomicU8,
}

impl Drop for Job {
    fn drop(&mut self) {
        if let JobAction::Thunk { env, env_size, .. } = self.action
            && env != 0
        {
            // SAFETY: env 由 `qlrt_thread_spawn_blocking` 按 (env_size.max(1), 8) 分配，
            // 且所有权已随 job 转移给运行时。
            unsafe {
                dealloc(
                    env as *mut u8,
                    Layout::from_size_align_unchecked(env_size.max(1), ENV_ALIGN),
                );
            }
        }
        // BorrowedThunk 的 env 归调用方，这里刻意不释放（借用语义）。
    }
}

struct WorkerPool {
    sender: Sender<Arc<Job>>,
    worker_count: usize,
    /// 持有 JoinHandle 只为调试/统计；线程随进程退出，无需 join。
    _handles: Vec<thread::JoinHandle<()>>,
}

static POOL: OnceLock<WorkerPool> = OnceLock::new();
static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);
/// 未完成 job 的索引：`wait` 用它把 id 映射回完成标志。
static JOBS: Mutex<BTreeMap<u64, Arc<Job>>> = Mutex::new(BTreeMap::new());

/// 在 worker 线程上执行一个 job，然后发布完成状态并唤醒它的 owner 上下文。
///
/// 所有执行路径都收敛到"先写 outcome、再置 done、最后投递唤醒"：
/// 等待方看到 `done == true` 时一定能读到确定的 outcome 与已完成的数据写入。
fn run_job(job: &Job) {
    // 不变量 1：worker 线程上永远不会出现"当前 fiber"。
    debug_assert!(
        sched::current().is_null(),
        "blocking workers must not run fibers (S-05)"
    );
    let outcome = match &job.action {
        JobAction::Sleep(millis) => {
            if *millis > 0 {
                thread::sleep(Duration::from_millis(*millis));
            }
            OUTCOME_OK
        }
        JobAction::Thunk { function, env, .. } => {
            // 调用方保证 thunk 是本进程内有效的 C-ABI 函数指针，env 归 job。
            // 裸 `extern "C"` thunk 的 panic 由 Rust ABI abort；catch 只为统一路径。
            if catch_unwind(AssertUnwindSafe(|| function(*env as *mut u8))).is_ok() {
                OUTCOME_OK
            } else {
                OUTCOME_PANICKED
            }
        }
        JobAction::BorrowedThunk { function, env } => {
            // `C-unwind` 允许 panic 展开回这里；截获后 worker 线程继续服务后续 job。
            if catch_unwind(AssertUnwindSafe(|| function(*env as *mut u8))).is_ok() {
                OUTCOME_OK
            } else {
                OUTCOME_PANICKED
            }
        }
    };
    job.outcome.store(outcome, Ordering::Release);
    job.done.store(true, Ordering::Release);
    owner::notify_blocking_done(job.owner, job.task as *mut QlTask);
}

fn worker_loop(receiver: &Mutex<std::sync::mpsc::Receiver<Arc<Job>>>) {
    loop {
        let job = {
            let receiver = receiver.lock().unwrap_or_else(|error| error.into_inner());
            receiver.recv()
        };
        let Ok(job) = job else { break };
        run_job(&job);
    }
}

fn pool() -> &'static WorkerPool {
    POOL.get_or_init(|| {
        let worker_count = thread::available_parallelism()
            .map(|parallelism| parallelism.get())
            .unwrap_or(MIN_WORKERS)
            .clamp(MIN_WORKERS, MAX_WORKERS);
        let (sender, receiver) = channel::<Arc<Job>>();
        // 多个 worker 共享一个队列：用 Mutex 串行化 recv，保证每个 job 只执行一次。
        let receiver = Arc::new(Mutex::new(receiver));
        let mut handles = Vec::with_capacity(worker_count);
        for index in 0..worker_count {
            let receiver = Arc::clone(&receiver);
            handles.push(
                thread::Builder::new()
                    .name(format!("qlrt-blocking-{index}"))
                    .spawn(move || worker_loop(&receiver))
                    .expect("failed to spawn a ql-runtime blocking worker"),
            );
        }
        WorkerPool {
            sender,
            worker_count,
            _handles: handles,
        }
    })
}

/// 把动作投递给 worker 池；返回 job id（0 表示池不可用）。
fn dispatch(action: JobAction) -> u64 {
    let id = NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed);
    let job = Arc::new(Job {
        action,
        owner: owner::current_epoch(),
        task: sched::current() as usize,
        done: AtomicBool::new(false),
        outcome: AtomicU8::new(0),
    });
    JOBS.lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(id, Arc::clone(&job));
    let pool = pool();
    if pool.sender.send(job).is_err() {
        JOBS.lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&id);
        return 0;
    }
    id
}

/// 等待 job 完成；未知 id 返回 1。
fn wait(job_id: u64) -> i32 {
    let mut owner_checked = false;
    loop {
        // 一次锁内读出 (done, outcome, owner)：完成事件的三要素要么都可见、要么都不可见。
        let snapshot = {
            let jobs = JOBS.lock().unwrap_or_else(|error| error.into_inner());
            jobs.get(&job_id).map(|job| {
                (
                    job.done.load(Ordering::Acquire),
                    job.outcome.load(Ordering::Acquire),
                    job.owner,
                )
            })
        };
        let Some((done, outcome, owner)) = snapshot else {
            return 1;
        };
        if !owner_checked {
            // 完成事件只会投递到发起 job 的 owner 线程；在别的线程上等待必然永远
            // 等不到唤醒，这里把它变成确定的可读 trap，而不是静默挂死。
            if owner != owner::current_epoch() {
                trap::trap(
                    "qlrt_thread_wait: a blocking job can only be waited on the owner thread \
                     that spawned it",
                );
            }
            owner_checked = true;
        }
        if done {
            JOBS.lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&job_id);
            if outcome == OUTCOME_PANICKED {
                // panic 不得穿过 fiber 栈（A-02）：worker 已经隔离了它，等待方
                // 在这里看到的是"任务失败"，转成可读陷阱而不是 UB。
                trap::trap(
                    "qlrt_thread_wait: the blocking job panicked on its worker thread; panics \
                     must not cross the fiber boundary (A-02)",
                );
            }
            return 0;
        }
        // SAFETY: 完成事件由 worker 投递到本 owner 的唤醒队列；这里 park 到被唤醒，
        // 醒后回到循环顶部重新检查 done（允许伪唤醒/重复唤醒）。
        unsafe { sched::block_on_worker("thread_wait") };
    }
}

/// 睡眠 `millis` 毫秒：睡眠发生在受控 worker 上，当前 fiber/根上下文 park。
///
/// 这是 `std.thread.sleep` 的 ABI 落点；根上下文与 fiber 都可以调用（根上下文的
/// park 走 `block_root`，不会触发 `qlrt_task_park` 的根上下文 trap）。
///
/// # Safety
///
/// 无指针约束。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_thread_sleep(millis: u64) {
    let job_id = dispatch(JobAction::Sleep(millis));
    if job_id == 0 {
        trap::trap("qlrt_thread_sleep: the blocking worker pool is unavailable");
    }
    if wait(job_id) != 0 {
        trap::trap("qlrt_thread_sleep: lost the blocking job record");
    }
}

/// 把一段宿主阻塞工作投递给 worker；立即返回 job id（0 = 池不可用）。
///
/// `function(env)` 在**别的 OS 线程**上执行；它不得调用任何 QL fiber/任务 ABI
/// （任务句柄线程亲和）。`env` 的所有权转移给运行时，`function` 返回后释放。
///
/// # Safety
///
/// `function` 必须是有效的 C-ABI 函数指针；`env` 在 `env_size > 0` 时必须指向
/// 至少 `env_size` 字节的分配（8 字节对齐），且调用后调用方不得再访问。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_thread_spawn_blocking(
    function: extern "C" fn(*mut u8),
    env: *mut u8,
    env_size: usize,
) -> u64 {
    if env_size > 0 && env.is_null() {
        trap::trap("qlrt_thread_spawn_blocking: env is null but env_size > 0");
    }
    dispatch(JobAction::Thunk {
        function,
        env: env as usize,
        env_size,
    })
}

/// S4.2：把一段宿主阻塞工作**借用**给 worker；立即返回 job id（0 = 池不可用）。
///
/// 与 [`qlrt_thread_spawn_blocking`] 的区别：
/// - `env` 不转移所有权：worker 不释放它，调用方必须保证它存活到 `qlrt_thread_wait`
///   返回（通常就是当前栈帧）。这让 QL 侧可以直接传指针，不必自己 malloc；
/// - `function` 是 `C-unwind` ABI：worker 能截获它抛出的 panic，并在 `wait` 时
///   转成可读 trap（A-02），而不是让一个 worker 线程静默消失。
///
/// 这是 `std.task.spawn_blocking` 的 ABI 落点。
///
/// # Safety
///
/// `function` 必须是有效的 C-ABI 函数指针；`env` 必须在 `qlrt_thread_wait` 返回
/// 之前保持有效，且只能由 worker 读取（调用方不得在等待期间并发写它）。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_thread_spawn_blocking_borrowed(
    function: extern "C-unwind" fn(*mut u8),
    env: *mut u8,
) -> u64 {
    dispatch(JobAction::BorrowedThunk {
        function,
        env: env as usize,
    })
}

/// 等待阻塞 job 完成：0 成功，1 未知/已回收的 job id。
///
/// # Safety
///
/// 无指针约束；必须在是该 job 发起者的 owner 线程上调用。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_thread_wait(job_id: u64) -> i32 {
    wait(job_id)
}

/// worker 池大小（惰性创建；首个阻塞调用之后才有值）。
///
/// # Safety
///
/// 无指针约束。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_thread_workers() -> usize {
    pool().worker_count
}
