//! S0 fiber 运行时的行为验收测试。
//!
//! 这些测试直接调用稳定 C-ABI（`qlrt_task_*` / `qlrt_scope_*`），不经过内部类型。
//! 每个测试线程都有独立的调度器状态；测试数据通过 env 传递：ABI 会按字节拷贝 env，
//! 所以这里把"指向测试数据的裸指针"当作 env 负载，thunk 侧再解引用。

use std::process::Command;
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use ql_runtime::fiber::{
    live_task_count, qlrt_scope_enter, qlrt_scope_exit, qlrt_scope_spawn, qlrt_task_cancel,
    qlrt_task_cancelled, qlrt_task_free, qlrt_task_join, qlrt_task_park, qlrt_task_result,
    qlrt_task_self, qlrt_task_spawn, qlrt_task_try_join, qlrt_task_wake, qlrt_task_yield, stats,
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

#[test]
fn deadlock_reports_readable_trap() {
    let exe = std::env::current_exe().expect("test binary path");
    let output = Command::new(exe)
        .args(["--exact", "child_deadlock_probe", "--nocapture"])
        .env("QL_RT_DEADLOCK_CHILD", "1")
        .output()
        .expect("spawn deadlock child");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "deadlock child must fail; stderr: {stderr}"
    );
    assert!(
        stderr.contains("deadlock: no runnable task"),
        "trap must explain deadlock; stderr: {stderr}"
    );
    assert!(
        stderr.contains("blocked on park"),
        "trap must name the blocking reason; stderr: {stderr}"
    );
}
