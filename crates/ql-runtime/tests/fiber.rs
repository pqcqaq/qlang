//! S0 fiber 运行时的行为验收测试。
//!
//! 这些测试直接调用稳定 C-ABI（`qlrt_task_*` / `qlrt_scope_*`），不经过内部类型。
//! 每个测试线程都有独立的调度器状态；测试数据通过 env 传递：ABI 会按字节拷贝 env，
//! 所以这里把"指向测试数据的裸指针"当作 env 负载，thunk 侧再解引用。

use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use ql_runtime::fiber::{
    live_task_count, qlrt_scope_enter, qlrt_scope_exit, qlrt_scope_spawn, qlrt_task_cancel,
    qlrt_task_cancelled, qlrt_task_detach, qlrt_task_free, qlrt_task_join, qlrt_task_park,
    qlrt_task_result, qlrt_task_self, qlrt_task_spawn, qlrt_task_try_join, qlrt_task_wake,
    qlrt_task_yield, qlrt_thread_spawn_blocking_borrowed, qlrt_thread_wait, stats,
};

type Thunk = extern "C" fn(*mut u8, *mut u8);

/// 把 `value` 的地址打包成 env 负载再 spawn（env 负载是一个 8 字节裸指针）。
unsafe fn spawn_with<T>(
    thunk: Thunk,
    value: &T,
    out_size: usize,
    stack_size: usize,
) -> *mut ql_runtime::fiber::QlTask {
    let payload: *const T = value;
    let env = ptr::addr_of!(payload) as *const u8;
    let env_size = std::mem::size_of::<*const T>();
    unsafe { qlrt_task_spawn(thunk, env, env_size, out_size, stack_size) }
}

/// 同 [`spawn_with`]，但挂到最内层 nursery 作用域。
unsafe fn scope_spawn_with<T>(thunk: Thunk, value: &T, out_size: usize) {
    let payload: *const T = value;
    let env = ptr::addr_of!(payload) as *const u8;
    let env_size = std::mem::size_of::<*const T>();
    unsafe { qlrt_scope_spawn(thunk, env, env_size, out_size, 0) };
}

/// 从 thunk 收到的 env 里取回测试数据；调用方保证数据活到 join 返回。
unsafe fn payload<'a, T>(env: *mut u8) -> &'a T {
    let raw = unsafe { (env as *const *const T).read() };
    unsafe { &*raw }
}

/// 交错测试共用的日志。
struct SharedLog {
    entries: Mutex<Vec<u8>>,
}

/// 每个 fiber 的任务环境：共享日志 + 自己的 tag。
struct TaskEnv {
    log: *const SharedLog,
    tag: u8,
}

/// 先记一笔、让出一次、再记一笔（tag + 10）。
extern "C" fn log_and_yield_twice(env: *mut u8, _out: *mut u8) {
    let task: &TaskEnv = unsafe { payload(env) };
    let log = unsafe { &*task.log };
    log.entries.lock().unwrap().push(task.tag);
    unsafe { qlrt_task_yield() };
    log.entries.lock().unwrap().push(task.tag + 10);
}

/// 把 u64 结果写进 out 缓冲。
extern "C" fn write_magic_u64(_env: *mut u8, out: *mut u8) {
    unsafe { (out as *mut u64).write(0xDEAD_BEEF_1234_5678) };
}

/// 计数一次，并把"自己的句柄非空"写进 out。
extern "C" fn count_and_check_self(env: *mut u8, out: *mut u8) {
    let counter: &AtomicUsize = unsafe { payload(env) };
    counter.fetch_add(1, Ordering::SeqCst);
    let handle = unsafe { qlrt_task_self() };
    unsafe { (out as *mut bool).write(!handle.is_null()) };
}

/// 挂起前记一笔 park 前的计数，被唤醒后写结果。
extern "C" fn park_then_write(env: *mut u8, out: *mut u8) {
    let counter: &AtomicUsize = unsafe { payload(env) };
    counter.fetch_add(1, Ordering::SeqCst);
    unsafe { qlrt_task_park() };
    counter.fetch_add(10, Ordering::SeqCst);
    unsafe { out.write(99) };
}

/// 读取自己的取消标志。
extern "C" fn read_cancel_flag(_env: *mut u8, out: *mut u8) {
    let handle = unsafe { qlrt_task_self() };
    let cancelled = unsafe { qlrt_task_cancelled(handle) };
    unsafe { (out as *mut bool).write(cancelled) };
}

/// 永远 park：用于死锁探测子进程。
extern "C" fn park_forever(_env: *mut u8, _out: *mut u8) {
    unsafe { qlrt_task_park() };
}

/// 增加进度计数。
extern "C" fn increment_counter(env: *mut u8, _out: *mut u8) {
    let counter: &AtomicUsize = unsafe { payload(env) };
    counter.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn fibers_interleave_in_fifo_order_with_yield() {
    let log = SharedLog {
        entries: Mutex::new(Vec::new()),
    };
    let first = TaskEnv { log: &log, tag: 1 };
    let second = TaskEnv { log: &log, tag: 2 };
    let baseline = live_task_count();
    let task_a = unsafe { spawn_with(log_and_yield_twice, &first, 0, 0) };
    let task_b = unsafe { spawn_with(log_and_yield_twice, &second, 0, 0) };

    unsafe {
        qlrt_task_join(task_a);
        qlrt_task_join(task_b);
        qlrt_task_free(task_a);
        qlrt_task_free(task_b);
    }

    // FIFO + 每个 fiber 一次 yield：a1 b1 a2 b2。
    assert_eq!(*log.entries.lock().unwrap(), vec![1, 2, 11, 12]);
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn join_returns_value_written_by_thunk() {
    let task = unsafe { qlrt_task_spawn(write_magic_u64, ptr::null(), 0, 8, 0) };
    assert!(
        !unsafe { qlrt_task_try_join(task) },
        "task must not run before scheduling"
    );
    assert!(unsafe { qlrt_task_result(task) }.is_null());
    let out = unsafe { qlrt_task_join(task) };
    assert!(!out.is_null());
    let value = unsafe { (out as *const u64).read() };
    assert_eq!(value, 0xDEAD_BEEF_1234_5678);
    assert!(unsafe { qlrt_task_try_join(task) });
    unsafe { qlrt_task_free(task) };
}

#[test]
fn scope_joins_and_frees_its_spawned_tasks_on_exit() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    let scope = unsafe { qlrt_scope_enter() };
    unsafe { scope_spawn_with(count_and_check_self, &counter, 1) };
    unsafe { scope_spawn_with(count_and_check_self, &counter, 1) };
    // scope 退出前任务还没跑，计数仍是 0。
    assert_eq!(counter.load(Ordering::SeqCst), 0);
    unsafe { qlrt_scope_exit(scope) };
    assert_eq!(counter.load(Ordering::SeqCst), 2);
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn nested_scopes_are_exited_like_a_stack() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    let outer = unsafe { qlrt_scope_enter() };
    unsafe { scope_spawn_with(increment_counter, &counter, 0) };
    let inner = unsafe { qlrt_scope_enter() };
    unsafe { scope_spawn_with(increment_counter, &counter, 0) };
    unsafe { qlrt_scope_exit(inner) };
    assert_eq!(
        counter.load(Ordering::SeqCst),
        2,
        "inner scope exit blocks until the inner task finishes; FIFO also drains the outer task"
    );
    unsafe { scope_spawn_with(increment_counter, &counter, 0) };
    unsafe { qlrt_scope_exit(outer) };
    assert_eq!(counter.load(Ordering::SeqCst), 3);
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn detached_task_is_joined_manually() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    // 根上下文不是 fiber：self 返回 null。
    assert!(unsafe { qlrt_task_self() }.is_null());
    let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
    assert!(!task.is_null());
    assert_eq!(counter.load(Ordering::SeqCst), 0);
    unsafe { qlrt_task_join(task) };
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    unsafe { qlrt_task_free(task) };
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn park_blocks_until_wake() {
    let counter = AtomicUsize::new(0);
    let task = unsafe { spawn_with(park_then_write, &counter, 1, 0) };
    // 让出根上下文，让 fiber 跑到 park 后挂起。
    unsafe { qlrt_task_yield() };
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    unsafe { qlrt_task_wake(task) };
    let out = unsafe { qlrt_task_join(task) };
    assert_eq!(counter.load(Ordering::SeqCst), 11);
    assert_eq!(unsafe { out.read() }, 99);
    unsafe { qlrt_task_free(task) };
}

#[test]
fn cancel_flag_is_observable_from_the_task() {
    let baseline = live_task_count();
    let cancelled = unsafe { qlrt_task_spawn(read_cancel_flag, ptr::null(), 0, 1, 0) };
    unsafe { qlrt_task_cancel(cancelled) };
    let out = unsafe { qlrt_task_join(cancelled) };
    assert!(
        unsafe { out.read() } != 0,
        "cancelled task must see the flag"
    );
    unsafe { qlrt_task_free(cancelled) };

    let running = unsafe { qlrt_task_spawn(read_cancel_flag, ptr::null(), 0, 1, 0) };
    let out = unsafe { qlrt_task_join(running) };
    assert!(
        unsafe { out.read() } == 0,
        "un-cancelled task must not see the flag"
    );
    unsafe { qlrt_task_free(running) };
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn ten_thousand_spawn_join_cycles_do_not_leak() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    let switches_before = stats().context_switches;
    for _ in 0..10_000 {
        let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
        unsafe { qlrt_task_join(task) };
        unsafe { qlrt_task_free(task) };
    }
    assert_eq!(counter.load(Ordering::SeqCst), 10_000);
    assert_eq!(live_task_count(), baseline, "task accounting must balance");
    assert!(
        stats().context_switches > switches_before,
        "each join must actually switch into the fiber"
    );
}

/// 死锁探测的"子进程"用例：只有被父测试通过环境变量唤起时才真的制造死锁。
///
/// 陷阱信息必须可读（包含 `deadlock` 与阻塞原因 `park`），而不是裸 abort。
#[test]
fn child_deadlock_probe() {
    if std::env::var_os("QL_RT_DEADLOCK_CHILD").is_none() {
        return;
    }
    let task = unsafe { qlrt_task_spawn(park_forever, ptr::null(), 0, 0, 0) };
    unsafe { qlrt_task_join(task) };
    panic!("deadlock trap did not fire");
}

// ---------------------------------------------------------------------------
// S3：detach / cancel / nursery 所有权（A-03、T-04、S-09）
// ---------------------------------------------------------------------------

/// 运行一个空任务，触发一次"切出再切回"的回收路径
/// （`reap_finished_stacks` 只在 `switch_to` 恢复上下文后执行）。
fn flush_graveyard() {
    let counter = AtomicUsize::new(0);
    let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
    unsafe { qlrt_task_join(task) };
    unsafe { qlrt_task_free(task) };
}

#[test]
fn detach_unfinished_task_is_freed_when_it_finishes() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    let detached_before = stats().tasks_detached;
    let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
    unsafe { qlrt_task_detach(task) };
    assert_eq!(stats().tasks_detached, detached_before + 1);
    // 任务还没跑：它在就绪队列里，记录仍然存活。
    assert_eq!(counter.load(Ordering::SeqCst), 0);
    assert_eq!(live_task_count(), baseline + 1);
    flush_graveyard();
    // 脱管任务跑完即由运行时释放：不需要 join/free，计数回到基线。
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn detach_of_finished_task_releases_immediately() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
    // 让出根上下文，让任务跑完；此时任务在 graveyard 里等回收。
    unsafe { qlrt_task_yield() };
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    unsafe { qlrt_task_detach(task) };
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn scope_exit_joins_its_own_tasks_but_not_detached_ones() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    let scope = unsafe { qlrt_scope_enter() };
    unsafe { scope_spawn_with(increment_counter, &counter, 0) };
    let detached = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
    unsafe { qlrt_task_detach(detached) };
    unsafe { qlrt_scope_exit(scope) };
    // scope 里的任务被 join；FIFO 同步把就绪队列里的脱管任务也跑完了，
    // 但它不是被 nursery 等待的——它的释放走 detach 的运行时所有权。
    assert_eq!(counter.load(Ordering::SeqCst), 2);
    flush_graveyard();
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn cancelled_task_can_be_detached_and_is_reclaimed() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
    // A-03：cancel 的运行时语义 = 置位 + 转后台（codegen 会紧接 detach）。
    unsafe { qlrt_task_cancel(task) };
    unsafe { qlrt_task_detach(task) };
    flush_graveyard();
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    assert_eq!(live_task_count(), baseline);
}

/// 递归到栈底，用来验证溢出检测（S-02）。
#[inline(never)]
#[allow(unconditional_recursion)]
fn recurse_until_guard(depth: usize) -> usize {
    let buffer = [0u8; 256];
    // 黑盒防止编译器把递归优化成循环。
    let seed = std::hint::black_box(depth) + std::hint::black_box(buffer[0]) as usize;
    recurse_until_guard(seed + 1)
}

extern "C" fn overflow_the_stack(_env: *mut u8, out: *mut u8) {
    let depth = recurse_until_guard(0);
    unsafe { (out as *mut usize).write(depth) };
}

// 子进程探针：父测试通过环境变量唤起，只跑 `child_contract_probe_entry`。
// 这样 trap / 溢出终止不会杀掉测试进程本身。

#[test]
fn join_free_double_detach_of_detached_task_trap_with_readable_diagnostics() {
    if std::env::var_os("QL_RT_PROBE_CHILD").is_some() {
        return;
    }
    for (scenario, expect) in [
        ("join", "join of detached fiber"),
        ("free", "free of detached fiber"),
        ("double-detach", "detach of already-detached fiber"),
    ] {
        run_child_probe(
            &[("QL_RT_DETACH_CHILD", scenario), ("QL_RT_EXPECT", expect)],
            expect,
        );
    }
}

#[test]
fn stack_overflow_terminates_the_process_fail_closed() {
    if std::env::var_os("QL_RT_PROBE_CHILD").is_some() {
        return;
    }
    let exe = std::env::current_exe().expect("test executable path");
    let output = std::process::Command::new(exe)
        .arg("--exact")
        .arg("child_contract_probe_entry")
        .arg("--nocapture")
        .env("QL_RT_PROBE_CHILD", "1")
        .env("QL_RT_OVERFLOW_CHILD", "1")
        .output()
        .expect("spawn overflow child probe");
    assert!(
        !output.status.success(),
        "a fiber stack overflow MUST terminate the process (S-02), status = {:?}",
        output.status
    );
}

#[test]
fn red_zone_fallback_path_still_runs_normal_programs() {
    if std::env::var_os("QL_RT_PROBE_CHILD").is_some() {
        return;
    }
    let exe = std::env::current_exe().expect("test executable path");
    let output = std::process::Command::new(exe)
        .arg("--exact")
        .arg("child_contract_probe_entry")
        .arg("--nocapture")
        .env("QL_RT_PROBE_CHILD", "1")
        .env("QL_RT_FALLBACK_CHILD", "1")
        .env("QL_RT_STACK_GUARD", "off")
        .output()
        .expect("spawn fallback child probe");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "red-zone fallback must keep normal programs working, stderr = {stderr}"
    );
}

#[test]
fn child_contract_probe_entry() {
    if std::env::var_os("QL_RT_PROBE_CHILD").is_none() {
        return;
    }
    if std::env::var_os("QL_RT_OVERFLOW_CHILD").is_some() {
        // 最小栈（4 KiB）：几十层递归就会越过保护页/红区。
        let task = unsafe { qlrt_task_spawn(overflow_the_stack, ptr::null(), 0, 0, 4096) };
        unsafe { qlrt_task_join(task) };
        panic!("stack overflow was not detected");
    }
    if std::env::var_os("QL_RT_FALLBACK_CHILD").is_some() {
        // QL_RT_STACK_GUARD=off：红区兜底路径下的正常 spawn/join/yield 必须照常工作。
        let counter = AtomicUsize::new(0);
        let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
        unsafe { qlrt_task_yield() };
        unsafe { qlrt_task_join(task) };
        unsafe { qlrt_task_free(task) };
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        return;
    }
    let scenario = std::env::var("QL_RT_DETACH_CHILD").expect("detach probe scenario");
    let counter = AtomicUsize::new(0);
    let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
    unsafe { qlrt_task_detach(task) };
    match scenario.as_str() {
        "join" => {
            unsafe { qlrt_task_join(task) };
        }
        "free" => unsafe { qlrt_task_free(task) },
        "double-detach" => unsafe { qlrt_task_detach(task) },
        other => panic!("unknown detach probe scenario {other}"),
    }
    panic!("detach contract trap did not fire");
}

/// 父测试：驱动子进程探针，断言"非 0 退出 + 可读诊断"。
fn run_child_probe(extra_env: &[(&str, &str)], expect: &str) {
    let exe = std::env::current_exe().expect("test executable path");
    let mut command = std::process::Command::new(exe);
    command
        .arg("--exact")
        .arg("child_contract_probe_entry")
        .arg("--nocapture")
        .env("QL_RT_PROBE_CHILD", "1");
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let output = command.output().expect("spawn child probe");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "child probe must terminate the process, status = {:?}, stderr = {stderr}",
        output.status
    );
    assert!(
        stderr.contains(expect),
        "child probe diagnostic must contain {expect:?}, stderr = {stderr}"
    );
}

#[test]
fn try_join_false_then_detach_composes_the_abi() {
    let counter = AtomicUsize::new(0);
    let baseline = live_task_count();
    let task = unsafe { spawn_with(increment_counter, &counter, 0, 0) };
    // try_join 只是非阻塞查询：任务未结束时返回 false，句柄并未被消费。
    assert!(!unsafe { qlrt_task_try_join(task) });
    // A-03：未完成 → 转后台（detach），结果丢弃、运行时负责收尾。
    unsafe { qlrt_task_detach(task) };
    flush_graveyard();
    assert_eq!(counter.load(Ordering::SeqCst), 1);
    assert_eq!(live_task_count(), baseline);
}

#[test]
fn cancelled_query_of_the_root_fiber_is_false_instead_of_trapping() {
    // 根 fiber 没有任务记录（`qlrt_task_self` 返回 null）：根上下文永远不会被
    // 置取消位，因此 std.task.cancelled() 在根上下文里必须得到 false（S-09）。
    assert!(unsafe { qlrt_task_self() }.is_null());
    assert!(!unsafe { qlrt_task_cancelled(ptr::null_mut()) });
}

// ---------------------------------------------------------------------------
// task-179 回归：陈旧 root 唤醒不得让 join 提前返回未完成的 fiber
// （flakyprobe 确诊的真 race：`ql test stdlib` 的 spawn_blocking.ql 偶发
//   `free of unfinished fiber` trap）
// ---------------------------------------------------------------------------

/// worker 侧 thunk：把 42 写进 env（指向测试栈帧里的 `AtomicI64`）。
extern "C-unwind" fn write_42_on_worker(env: *mut u8) {
    // SAFETY: env 由调用方传入，指向活到 `qlrt_thread_wait` 返回的 AtomicI64。
    let cell = unsafe { &*(env as *const AtomicI64) };
    cell.store(42, Ordering::SeqCst);
}

/// 复现 QL 侧的 `spin`：忙等到 worker 完成写值，再让一小段时间，保证 worker
/// 投递给根的完成唤醒已经入队（且 `qlrt_thread_wait` 会走 done 快路径、不消费它）。
fn spin_until_worker_done(cell: &AtomicI64) {
    for _ in 0..10_000_000 {
        if cell.load(Ordering::SeqCst) == 42 {
            std::thread::sleep(std::time::Duration::from_millis(1));
            return;
        }
        std::hint::spin_loop();
    }
    panic!("blocking worker did not finish within the bounded spin");
}

/// fiber 侧：内部再起一个 blocking job 并等待，最后把结果写进 out。
extern "C" fn fiber_spawn_blocking_and_wait(_env: *mut u8, out: *mut u8) {
    let cell = AtomicI64::new(0);
    let job = unsafe {
        qlrt_thread_spawn_blocking_borrowed(write_42_on_worker, ptr::addr_of!(cell) as *mut u8)
    };
    assert_ne!(job, 0, "blocking worker pool must be available");
    assert_eq!(
        unsafe { qlrt_thread_wait(job) },
        0,
        "qlrt_thread_wait must report success"
    );
    let value = cell.load(Ordering::SeqCst);
    assert_eq!(
        value, 42,
        "blocking job inside the fiber must have completed"
    );
    unsafe { (out as *mut i64).write(value) };
}

#[test]
fn stale_root_wake_never_lets_join_return_unfinished_fiber() {
    // 修复前（sched.rs 的 block_root 不消费 root_runnable、join 只调一次
    // block_current）：本测试第 1 轮就会在 `qlrt_task_free` 处触发
    // `free of unfinished fiber #1: join (or cancel then join) it first` 并 abort；
    // 修复后坚持 200 轮全部拿到 42 且任务记账平衡。
    let baseline = live_task_count();
    for round in 0..200 {
        // 1) 根上下文起 blocking job 并等它完成：worker 向根投递唤醒，
        //    随后 `qlrt_thread_wait` 走 done 快路径返回，留下一条未消费的陈旧许可。
        let root_cell = AtomicI64::new(0);
        let job = unsafe {
            qlrt_thread_spawn_blocking_borrowed(
                write_42_on_worker,
                ptr::addr_of!(root_cell) as *mut u8,
            )
        };
        assert_ne!(job, 0, "blocking worker pool must be available");
        spin_until_worker_done(&root_cell);
        assert_eq!(unsafe { qlrt_thread_wait(job) }, 0);
        assert_eq!(root_cell.load(Ordering::SeqCst), 42);

        // 2) 对齐 QL 的 `go` + `handle.join()`：fiber 内部再 spawn_blocking+wait。
        let task = unsafe { qlrt_task_spawn(fiber_spawn_blocking_and_wait, ptr::null(), 0, 8, 0) };
        let out = unsafe { qlrt_task_join(task) };
        let value = unsafe { (out as *const i64).read() };
        assert_eq!(
            value, 42,
            "round {round}: join returned before the fiber finished its out write"
        );
        unsafe { qlrt_task_free(task) };
    }
    assert_eq!(live_task_count(), baseline, "task accounting must balance");
}
