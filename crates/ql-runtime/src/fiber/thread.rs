//! 受控阻塞 worker（S4.0，ABI v1.3）。
//!
//! S4.0 不做 M:N、也不做 work stealing：fiber 永远只在它所属的 OS 线程上运行，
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
//!    `(owner, task)` 投递给 owner 队列。因此 S4.0 不存在两个线程同时推进同一个
//!    任务的可能。
//! 2. `Job` 在投递后由 worker 独占；`wait` 只读 `done` 标志并在 owner 线程上
//!    重新检查，所以不存在"完成事件丢失"：即使 notify 早于阻塞，`block_*` 的
//!    待消费唤醒路径会让它立刻返回。
//! 3. worker 池大小固定（2..=4），任务队列有界由 callers 控制；S4.0 不提供
//!    "每个阻塞调用一个线程"的无限扩展。
//! 4. `env` 缓冲归 job 所有：Thunk 执行完由 worker 释放；调用方交出所有权后
//!    不得再读写。
//! 5. 误用（等待未知 job、在 worker 线程上调任务 ABI）都有确定诊断：任务的
//!    owner 校验在 `sched::validate`，本模块的 `wait` 对未知 id 返回 1。

use std::alloc::{Layout, dealloc};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use super::owner::{self, OwnerEpoch};
use super::sched;
use super::task::QlTask;
use super::trap;

/// worker 池大小上限：S4.0 只承诺"少量受控并发"，不承诺无限并行。
const MAX_WORKERS: usize = 4;
/// worker 池大小的下限：至少 2，保证 `std.thread.sleep` 能演示真实并行。
const MIN_WORKERS: usize = 2;
/// `env` 缓冲的对齐（与 `std.atomic` 的堆单元一致，8 字节足够覆盖标量）。
const ENV_ALIGN: usize = 8;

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
}

struct Job {
    action: JobAction,
    /// 发起者线程的 epoch 与当时的上下文（null = 根上下文）。
    owner: OwnerEpoch,
    task: usize,
    done: AtomicBool,
}

impl Drop for Job {
    fn drop(&mut self) {
        if let JobAction::Thunk { env, env_size, .. } = self.action {
            if env != 0 {
                // SAFETY: env 由 `qlrt_thread_spawn_blocking` 按 (env_size.max(1), 8) 分配，
                // 且所有权已随 job 转移给运行时。
                unsafe {
                    dealloc(
                        env as *mut u8,
                        Layout::from_size_align_unchecked(env_size.max(1), ENV_ALIGN),
                    );
                }
            }
        }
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

fn worker_loop(receiver: &Mutex<std::sync::mpsc::Receiver<Arc<Job>>>) {
    loop {
        let job = {
            let receiver = receiver.lock().unwrap_or_else(|error| error.into_inner());
            receiver.recv()
        };
        let Ok(job) = job else { break };
        match &job.action {
            JobAction::Sleep(millis) => {
                if *millis > 0 {
                    thread::sleep(Duration::from_millis(*millis));
                }
            }
            JobAction::Thunk { function, env, .. } => {
                // 调用方保证 thunk 是本进程内有效的 C-ABI 函数指针，env 归 job。
                function(*env as *mut u8);
            }
        }
        // 先置完成、再投递唤醒：`wait` 侧看到 done=true 后不依赖唤醒顺序。
        job.done.store(true, Ordering::Release);
        owner::notify_blocking_done(job.owner, job.task as *mut QlTask);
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
    loop {
        let state = {
            let jobs = JOBS.lock().unwrap_or_else(|error| error.into_inner());
            jobs.get(&job_id)
                .map(|job| job.done.load(Ordering::Acquire))
        };
        match state {
            None => return 1,
            Some(true) => {
                JOBS.lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .remove(&job_id);
                return 0;
            }
            Some(false) => {
                // 完成事件由 worker 投递到本 owner 的唤醒队列；这里 park 到被唤醒，
                // 醒后回到循环顶部重新检查 done（允许伪唤醒/重复唤醒）。
                unsafe { sched::block_on_worker("thread_wait") };
            }
        }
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
