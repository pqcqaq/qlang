//! S4.2 受控阻塞 worker 的单元测试（规范 S-05 / S-10，ABI v1.3）。
//!
//! 覆盖四个必须证明的行为：
//! 1. worker 完成事件能唤醒 park 的 owner（根上下文与 fiber 两条路径）；
//! 2. 多个 job 并发执行时，各自只观察自己的 env，join 互不影响；
//! 3. worker 上的 panic 被隔离成"任务失败"，等待方拿到可读 trap（A-02），
//!    且池本身继续服务后续 job（子进程验证，因为 trap 会 abort）；
//! 4. 池大小固定（2..=4）时，超过 worker 数的派发积压仍全部完成；
//! 5. 完成/记录回收顺序跟随每个 job 自己的完成，而不是派发顺序。
//!
//! 测试直接调用 crate 内部实现（`fiber::thread`、`fiber::sched`），因此放在
//! `src/fiber/tests.rs` 而不是 `tests/` 下的集成测试。

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use super::sched;
use super::thread::{qlrt_thread_spawn_blocking_borrowed, qlrt_thread_wait, qlrt_thread_workers};

/// 借用 env 的 C-unwind 工作函数：给 `AtomicU64` 加一。
extern "C-unwind" fn increment_counter(env: *mut u8) {
    // SAFETY: 调用方保证 env 指向存活的 AtomicU64，且等待期间不改动它。
    let counter = unsafe { &*(env as *const AtomicU64) };
    counter.fetch_add(1, Ordering::SeqCst);
}

/// 借用 env 的 C-unwind 工作函数：写一个可观察的标记。
extern "C-unwind" fn write_marker(env: *mut u8) {
    // SAFETY: 同 [`increment_counter`]。
    let marker = unsafe { &*(env as *const AtomicU64) };
    marker.store(0x42, Ordering::SeqCst);
}

/// 借用 env 的 C-unwind 工作函数：把一个 Bool 置位。
extern "C-unwind" fn set_flag(env: *mut u8) {
    // SAFETY: 同 [`increment_counter`]。
    let flag = unsafe { &*(env as *const AtomicBool) };
    flag.store(true, Ordering::SeqCst);
}

/// 借用 env 的 C-unwind 工作函数：睡眠 env 指向的毫秒数。
extern "C-unwind" fn sleep_worker(env: *mut u8) {
    // SAFETY: 同 [`increment_counter`]；env 指向 u64 毫秒数。
    let millis = unsafe { &*(env as *const u64) };
    std::thread::sleep(Duration::from_millis(*millis));
}

/// "完成顺序 vs 派发顺序"观测用的环境：先等闸门、再写标记。
struct GatedLog {
    marker: u64,
    /// 非空时，thunk 先自旋等这个闸门打开，保证完成顺序可控。
    gate: Option<&'static AtomicBool>,
}

/// 完成日志；跨测试共享，测试内先清空。
static COMPLETION_LOG: Mutex<Vec<u64>> = Mutex::new(Vec::new());

extern "C-unwind" fn log_after_gate(env: *mut u8) {
    // SAFETY: 调用方保证 env 指向存活到 wait 返回的 GatedLog。
    let spec = unsafe { &*(env as *const GatedLog) };
    if let Some(gate) = spec.gate {
        while !gate.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
    }
    COMPLETION_LOG
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(spec.marker);
}

/// 故意 panic 的 C-unwind thunk：panic 必须被 worker 隔离，不能穿到 owner 栈。
extern "C-unwind" fn panic_on_worker(_env: *mut u8) {
    panic!("intentional worker panic raised by the S4.2 panic-isolation test");
}

fn clear_completion_log() {
    COMPLETION_LOG
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clear();
}

#[test]
fn blocking_job_completion_wakes_the_owner() {
    let marker = AtomicU64::new(0);
    let job = unsafe {
        qlrt_thread_spawn_blocking_borrowed(write_marker, &marker as *const AtomicU64 as *mut u8)
    };
    assert_ne!(job, 0, "the blocking pool must accept jobs");
    // owner 在 wait 里 park 到 worker 投递完成事件（S-10：不是死锁 trap）。
    assert_eq!(unsafe { qlrt_thread_wait(job) }, 0);
    assert_eq!(marker.load(Ordering::SeqCst), 0x42);
    // 完成记录只被回收一次：重复 wait 得到"未知 job"。
    assert_eq!(unsafe { qlrt_thread_wait(job) }, 1);
}

#[test]
fn concurrent_blocking_jobs_join_independently() {
    let slots: [AtomicU64; 4] = [
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
    ];
    let mut jobs = Vec::with_capacity(slots.len());
    for slot in &slots {
        // 每个 job 拿自己的槽位地址：并发执行时 env 不能互相串。
        let job = unsafe {
            qlrt_thread_spawn_blocking_borrowed(
                increment_counter,
                slot as *const AtomicU64 as *mut u8,
            )
        };
        assert_ne!(job, 0);
        jobs.push(job);
    }
    // 逆序 join：完成顺序无关，句柄各自对应自己的 job。
    for job in jobs.iter().rev() {
        assert_eq!(unsafe { qlrt_thread_wait(*job) }, 0);
    }
    for slot in &slots {
        assert_eq!(
            slot.load(Ordering::SeqCst),
            1,
            "every job must observe exactly its own env buffer"
        );
    }
}

/// fiber 上派发阻塞 job 并等待：根上下文 join 时调度器必须 park 等外部事件，
/// 而不是把"全部阻塞"误判成死锁。
static FIBER_COUNTERS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

extern "C" fn blocking_job_in_fiber(env: *mut u8, out: *mut u8) {
    // SAFETY: spawn 把 env 字节拷贝到任务私有缓冲，env 指向拷贝后的 usize 下标。
    let index = unsafe { *(env as *const usize) };
    let counter = &FIBER_COUNTERS[index];
    let job = unsafe {
        qlrt_thread_spawn_blocking_borrowed(
            increment_counter,
            counter as *const AtomicU64 as *mut u8,
        )
    };
    let status = unsafe { qlrt_thread_wait(job) } as i32;
    // SAFETY: out 是 sched::spawn 分配的 4 字节结果缓冲。
    unsafe { *(out as *mut i32) = status };
}

#[test]
fn two_fibers_block_on_workers_and_both_join() {
    let mut tasks = Vec::with_capacity(2);
    for index in 0..2usize {
        // 每个 fiber 通过私有 env 拷贝拿到自己的下标，各自加自己的计数器。
        let task = unsafe {
            sched::spawn(
                blocking_job_in_fiber,
                &index as *const usize as *const u8,
                std::mem::size_of::<usize>(),
                4,
                0,
                false,
            )
        };
        assert!(!task.is_null());
        tasks.push(task);
    }
    for (index, task) in tasks.into_iter().enumerate() {
        // join 让根上下文 park：此时两个 fiber 都阻塞在 worker 上，调度器必须等
        // 外部完成事件（pending_external 路径），不能报 deadlock。
        let result = unsafe { sched::join(task) };
        assert_eq!(unsafe { *(result as *const i32) }, 0);
        assert_eq!(FIBER_COUNTERS[index].load(Ordering::SeqCst), 1);
        unsafe { sched::free(task) };
    }
    sched::reap_finished_stacks();
}

#[test]
fn blocking_pool_exhaustion_still_completes_every_job() {
    let workers = unsafe { qlrt_thread_workers() };
    assert!(
        (2..=4).contains(&workers),
        "the controlled pool must stay bounded, got {workers}"
    );
    let millis = 5u64;
    let mut jobs = Vec::with_capacity(workers + 3);
    // 派发数 = worker 数 + 3：队列里必然有积压，前 workers 个占满池。
    for _ in 0..workers + 3 {
        let job = unsafe {
            qlrt_thread_spawn_blocking_borrowed(sleep_worker, &millis as *const u64 as *mut u8)
        };
        assert_ne!(job, 0);
        jobs.push(job);
    }
    // 积压的 job 在池里排队，逐个完成；没有一个被丢弃。
    for job in &jobs {
        assert_eq!(unsafe { qlrt_thread_wait(*job) }, 0);
    }
}

#[test]
fn blocking_job_completion_order_follows_the_jobs_not_dispatch_order() {
    clear_completion_log();
    static GATE: AtomicBool = AtomicBool::new(false);
    GATE.store(false, Ordering::SeqCst);
    // slow 先派发但被闸门挡住；fast 后派发且立刻完成。
    let slow = GatedLog {
        marker: 1,
        gate: Some(&GATE),
    };
    let fast = GatedLog {
        marker: 2,
        gate: None,
    };
    let slow_job = unsafe {
        qlrt_thread_spawn_blocking_borrowed(log_after_gate, &slow as *const GatedLog as *mut u8)
    };
    let fast_job = unsafe {
        qlrt_thread_spawn_blocking_borrowed(log_after_gate, &fast as *const GatedLog as *mut u8)
    };
    assert_ne!(slow_job, 0);
    assert_ne!(fast_job, 0);
    // 先等 fast：完成记录按 job 自己的完成回收，和派发顺序无关。
    assert_eq!(unsafe { qlrt_thread_wait(fast_job) }, 0);
    assert_eq!(
        *COMPLETION_LOG
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
        vec![2]
    );
    // fast 的记录已回收，slow 的还活着（它仍被闸门挡着）。
    assert_eq!(unsafe { qlrt_thread_wait(fast_job) }, 1);
    GATE.store(true, Ordering::SeqCst);
    assert_eq!(unsafe { qlrt_thread_wait(slow_job) }, 0);
    assert_eq!(
        *COMPLETION_LOG
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
        vec![2, 1]
    );
    assert_eq!(unsafe { qlrt_thread_wait(slow_job) }, 1);
}

/// 子进程入口：trap 会 abort 整个进程，所以 panic 相关行为只能在子进程里验证。
///
/// 由 [`run_blocking_probe`] 用 `--exact fiber::tests::blocking_probe_entry` 拉起。
#[test]
fn blocking_probe_entry() {
    if std::env::var_os("QL_S42_PROBE_CHILD").is_none() {
        return;
    }
    match std::env::var("QL_S42_PROBE_SCENARIO").as_deref() {
        Ok("worker-panic") => {
            // 等待一个 panic 的 job：worker 隔离 panic，wait 必须转成可读 trap。
            let job = unsafe {
                qlrt_thread_spawn_blocking_borrowed(panic_on_worker, std::ptr::null_mut())
            };
            let status = unsafe { qlrt_thread_wait(job) };
            // 走到这里说明 panic 没有被转成 trap，用非零码让父进程失败。
            eprintln!("qlang s4.2 probe: wait returned {status} instead of trapping");
            std::process::exit(90);
        }
        Ok("panic-isolated") => {
            // 一个 job panic 不等待；池必须继续服务后续 job（worker 线程存活）。
            let _panicked = unsafe {
                qlrt_thread_spawn_blocking_borrowed(panic_on_worker, std::ptr::null_mut())
            };
            let marker = AtomicBool::new(false);
            let job = unsafe {
                qlrt_thread_spawn_blocking_borrowed(
                    set_flag,
                    &marker as *const AtomicBool as *mut u8,
                )
            };
            let status = unsafe { qlrt_thread_wait(job) };
            if status != 0 || !marker.load(Ordering::SeqCst) {
                eprintln!(
                    "qlang s4.2 probe: the pool stopped serving jobs after a panic (status {status})"
                );
                std::process::exit(90);
            }
            eprintln!(
                "qlang s4.2 probe: worker panic isolated, the blocking pool still serves jobs"
            );
            // 用非零退出码让父进程把它当作"子进程按预期结束"。
            std::process::exit(91);
        }
        Ok(other) => {
            eprintln!("qlang s4.2 probe: unknown scenario {other:?}");
            std::process::exit(92);
        }
        Err(_) => std::process::exit(93),
    }
}

/// 跑一个探测子场景，要求子进程非零退出且 stderr 含指定片段。
fn run_blocking_probe(scenario: &str, expected: &str) {
    let executable = std::env::current_exe().expect("test binary path");
    let output = std::process::Command::new(executable)
        .args([
            "--exact",
            "fiber::tests::blocking_probe_entry",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("QL_S42_PROBE_CHILD", "1")
        .env("QL_S42_PROBE_SCENARIO", scenario)
        .output()
        .expect("spawn the S4.2 blocking probe child");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "probe `{scenario}` must end with a trap/abort, stderr:\n{stderr}"
    );
    assert!(
        stderr.contains(expected),
        "probe `{scenario}` stderr must contain {expected:?}, got:\n{stderr}"
    );
}

#[test]
fn worker_panic_becomes_a_readable_trap() {
    run_blocking_probe(
        "worker-panic",
        "the blocking job panicked on its worker thread",
    );
}

#[test]
fn worker_panic_does_not_kill_the_blocking_pool() {
    run_blocking_probe("panic-isolated", "worker panic isolated");
}
