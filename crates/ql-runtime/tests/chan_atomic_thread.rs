//! S4.0 运行时验收：有界通道、原子单元、受控阻塞工作线程（ABI v1.3）。
//!
//! 与 `fiber.rs` 同样的约定：直接调用稳定 C-ABI，每个测试线程有独立调度器；
//! 测试数据经 env 传递（ABI 按字节拷贝 env，所以 env 负载是"指向测试数据的
//! 裸指针"）。契约性失败（误用 trap）用子进程探针验证：trap 会 abort 进程，
//! 不能在测试进程内断言。

use std::ptr;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use ql_runtime::fiber::{
    live_task_count, qlrt_atomic_alloc, qlrt_atomic_compare_exchange_i64, qlrt_atomic_fence,
    qlrt_atomic_fetch_add_i64, qlrt_atomic_free, qlrt_atomic_load_i64, qlrt_atomic_store_i64,
    qlrt_chan_capacity, qlrt_chan_close, qlrt_chan_free, qlrt_chan_len, qlrt_chan_new,
    qlrt_chan_recv, qlrt_chan_send, qlrt_chan_try_recv, qlrt_chan_try_send, qlrt_task_free,
    qlrt_task_join, qlrt_task_spawn, qlrt_task_yield, qlrt_thread_sleep, qlrt_thread_wait,
    qlrt_thread_workers,
};

type Thunk = extern "C" fn(*mut u8, *mut u8);

/// seq_cst 的 ABI 取值。
const SEQ_CST: i32 = 4;

/// 与 fiber.rs 同款：value 的地址作为 env 负载。
unsafe fn spawn_with<T>(
    thunk: Thunk,
    value: &T,
    out_size: usize,
) -> *mut ql_runtime::fiber::QlTask {
    let payload: *const T = value;
    let env = ptr::addr_of!(payload) as *const u8;
    let env_size = std::mem::size_of::<*const T>();
    unsafe { qlrt_task_spawn(thunk, env, env_size, out_size, 0) }
}

/// 从 thunk 收到的 env 里取回测试数据；调用方保证数据活到 join 返回。
unsafe fn payload<'a, T>(env: *mut u8) -> &'a T {
    let raw = unsafe { (env as *const *const T).read() };
    unsafe { &*raw }
}

/// 在一格 8 字节单元上发送一个 Int。
unsafe fn send_int(channel: *mut u8, value: i64) -> i32 {
    unsafe { qlrt_chan_send(channel, ptr::addr_of!(value) as *const u8) }
}

/// 从通道取回一个 Int；null 表示关闭且空。
unsafe fn recv_int(channel: *mut u8) -> Option<i64> {
    let slot = unsafe { qlrt_chan_recv(channel) };
    if slot.is_null() {
        return None;
    }
    Some(unsafe { (slot as *const i64).read() })
}

/// 两个 fiber 通过容量 1 的通道互发/互收：验证 FIFO 与 park–wake。
struct PingPong {
    channel: *mut u8,
}

extern "C" fn send_three(env: *mut u8, _out: *mut u8) {
    let state: &PingPong = unsafe { payload(env) };
    for value in 1..=3 {
        let status = unsafe { send_int(state.channel, value) };
        assert_eq!(status, 0, "buffered send must succeed");
    }
}

extern "C" fn receive_three(env: *mut u8, out: *mut u8) {
    let state: &PingPong = unsafe { payload(env) };
    let mut sum: i64 = 0;
    let mut count: i64 = 0;
    while count < 3 {
        let value = unsafe { recv_int(state.channel) }.expect("buffered recv must yield a value");
        sum += value;
        count += 1;
    }
    unsafe { (out as *mut i64).write(sum) };
}

#[test]
fn chan_buffered_fifo_and_fiber_handoff() {
    let channel = unsafe { qlrt_chan_new(8, 1) };
    let state = PingPong { channel };
    let sender = unsafe { spawn_with(send_three, &state, 0) };
    let receiver = unsafe { spawn_with(receive_three, &state, std::mem::size_of::<i64>()) };
    let sum = unsafe { (qlrt_task_join(receiver) as *const i64).read() };
    unsafe { qlrt_task_join(sender) };
    assert_eq!(sum, 6, "FIFO buffered values must all arrive");
    unsafe {
        qlrt_chan_close(channel);
        qlrt_chan_free(channel);
    }
}

/// 会合通道：容量 0，发送方要等到接收方取走。根上下文发送会阻塞根上下文，
/// 期间 ready fiber 拿到接收方，这是 `block_root` 的合法路径（不是 park）。
struct Rendezvous {
    channel: *mut u8,
    received: *const AtomicI64,
}

#[test]
fn chan_rendezvous_blocks_root_and_wakes_fiber() {
    let channel = unsafe { qlrt_chan_new(8, 0) };
    let received = AtomicI64::new(-1);
    let state = Rendezvous {
        channel,
        received: &received,
    };
    let receiver = unsafe { spawn_with(receive_one, &state, 0) };
    let status = unsafe { send_int(channel, 42) };
    assert_eq!(status, 0);
    unsafe { qlrt_task_join(receiver) };
    assert_eq!(received.load(Ordering::SeqCst), 42);
    unsafe {
        qlrt_chan_close(channel);
        qlrt_chan_free(channel);
    }
}

extern "C" fn receive_one(env: *mut u8, _out: *mut u8) {
    let state: &Rendezvous = unsafe { payload(env) };
    let value = unsafe { recv_int(state.channel) }.expect("rendezvous recv must yield a value");
    unsafe { &*state.received }.store(value, Ordering::SeqCst);
}

#[test]
fn chan_close_drains_buffer_and_reports_closed() {
    let channel = unsafe { qlrt_chan_new(8, 2) };
    assert_eq!(unsafe { qlrt_chan_capacity(channel) }, 2);
    assert_eq!(unsafe { send_int(channel, 7) }, 0);
    assert_eq!(unsafe { send_int(channel, 8) }, 0);
    assert_eq!(unsafe { qlrt_chan_len(channel) }, 2);
    unsafe { qlrt_chan_close(channel) };
    // 关闭后缓冲元素仍可 recv。
    assert_eq!(unsafe { recv_int(channel) }, Some(7));
    assert_eq!(unsafe { recv_int(channel) }, Some(8));
    assert_eq!(unsafe { recv_int(channel) }, None);
    assert_eq!(unsafe { qlrt_chan_len(channel) }, 0);
    // 关闭后 try_send 报 1（已关闭），close 幂等。
    let value: i64 = 1;
    assert_eq!(
        unsafe { qlrt_chan_try_send(channel, ptr::addr_of!(value) as *const u8) },
        1
    );
    unsafe {
        qlrt_chan_close(channel);
        qlrt_chan_close(channel);
        qlrt_chan_free(channel);
    }
}

#[test]
fn chan_try_operations_report_would_block() {
    let rendezvous = unsafe { qlrt_chan_new(8, 0) };
    let value: i64 = 5;
    assert_eq!(
        unsafe { qlrt_chan_try_send(rendezvous, ptr::addr_of!(value) as *const u8) },
        2,
        "rendezvous try_send without a receiver must report would-block"
    );
    assert!(
        unsafe { qlrt_chan_try_recv(rendezvous) }.is_null(),
        "empty try_recv must report would-block"
    );

    let buffered = unsafe { qlrt_chan_new(8, 1) };
    assert_eq!(
        unsafe { qlrt_chan_try_send(buffered, ptr::addr_of!(value) as *const u8) },
        0
    );
    assert_eq!(
        unsafe { qlrt_chan_try_send(buffered, ptr::addr_of!(value) as *const u8) },
        2,
        "full buffered try_send must report would-block"
    );
    let slot = unsafe { qlrt_chan_try_recv(buffered) };
    assert_eq!(unsafe { (slot as *const i64).read() }, 5);
    assert!(unsafe { qlrt_chan_try_recv(buffered) }.is_null());
    unsafe {
        qlrt_chan_close(rendezvous);
        qlrt_chan_free(rendezvous);
        qlrt_chan_close(buffered);
        qlrt_chan_free(buffered);
    }
}

/// 原子并发：两个 fiber 各做 500 次 fetch_add 并周期性 yield；
/// 单调累加必须一字不差（同一线程上也验证 ABI 封装没有丢更新）。
struct AtomicWork {
    cell: *mut u8,
    iterations: i64,
}

extern "C" fn increment_atomically(env: *mut u8, _out: *mut u8) {
    let work: &AtomicWork = unsafe { payload(env) };
    let mut done: i64 = 0;
    while done < work.iterations {
        unsafe { qlrt_atomic_fetch_add_i64(work.cell, 1, SEQ_CST) };
        done += 1;
        if done % 100 == 0 {
            unsafe { qlrt_task_yield() };
        }
    }
}

#[test]
fn atomic_fetch_add_never_loses_an_update() {
    let cell = unsafe { qlrt_atomic_alloc(8) };
    unsafe { qlrt_atomic_store_i64(cell, 0, SEQ_CST) };
    let work = AtomicWork {
        cell,
        iterations: 500,
    };
    let first = unsafe { spawn_with(increment_atomically, &work, 0) };
    let second = unsafe { spawn_with(increment_atomically, &work, 0) };
    unsafe {
        qlrt_task_join(first);
        qlrt_task_join(second);
    }
    assert_eq!(unsafe { qlrt_atomic_load_i64(cell, SEQ_CST) }, 1000);
    unsafe { qlrt_atomic_free(cell) };
}

#[test]
fn atomic_compare_exchange_returns_the_previous_value() {
    let cell = unsafe { qlrt_atomic_alloc(8) };
    unsafe { qlrt_atomic_store_i64(cell, 11, SEQ_CST) };
    // 成功：返回旧值 11，单元变成 22。
    assert_eq!(
        unsafe { qlrt_atomic_compare_exchange_i64(cell, 11, 22, SEQ_CST, SEQ_CST) },
        11
    );
    assert_eq!(unsafe { qlrt_atomic_load_i64(cell, SEQ_CST) }, 22);
    // 失败：返回当前值 22，单元不变。
    assert_eq!(
        unsafe { qlrt_atomic_compare_exchange_i64(cell, 11, 33, SEQ_CST, SEQ_CST) },
        22
    );
    assert_eq!(unsafe { qlrt_atomic_load_i64(cell, SEQ_CST) }, 22);
    unsafe { qlrt_atomic_free(cell) };
}

/// 栅栏的五档语义（C++ `atomic_thread_fence`）：relaxed 是**合法**的 no-op，
/// 不是错误；另外四档也都正常返回。回归：修复前 relaxed 会落进
/// `std::sync::atomic::fence(Relaxed)` 的 panic，而 panic 穿过 `extern "C"` 无法
/// unwind，进程直接 abort。
#[test]
fn relaxed_fence_is_a_noop_and_all_orders_return() {
    let cell = unsafe { qlrt_atomic_alloc(8) };
    unsafe { qlrt_atomic_store_i64(cell, 42, SEQ_CST) };
    for order in 0..=4 {
        unsafe { qlrt_atomic_fence(order) };
    }
    assert_eq!(unsafe { qlrt_atomic_load_i64(cell, SEQ_CST) }, 42);
    unsafe { qlrt_atomic_free(cell) };
}

/// 根上下文在受控工作线程上睡眠时，ready fiber 照常推进；完成后根上下文被
/// 跨线程唤醒恢复（S-10：外部等待不算死锁）。
#[test]
fn thread_sleep_parks_owner_and_keeps_fibers_running() {
    let counter = AtomicUsize::new(0);
    let worker = unsafe { spawn_with(increment_counter, &counter, 0) };
    unsafe { qlrt_thread_sleep(5) };
    unsafe { qlrt_task_join(worker) };
    assert_eq!(
        counter.load(Ordering::SeqCst),
        1,
        "a ready fiber must run while the root context waits for the blocking worker"
    );
    assert!(unsafe { qlrt_thread_workers() } >= 2);
}

extern "C" fn increment_counter(env: *mut u8, _out: *mut u8) {
    let counter: &AtomicUsize = unsafe { payload(env) };
    counter.fetch_add(1, Ordering::SeqCst);
}

/// fiber 调用 sleep 时 park；根上下文 join 期间由工作线程跨线程唤醒该 fiber。
struct SleepEnv {
    counter: *const AtomicUsize,
}

extern "C" fn sleep_then_count(env: *mut u8, _out: *mut u8) {
    let state: &SleepEnv = unsafe { payload(env) };
    unsafe { qlrt_thread_sleep(5) };
    unsafe { &*state.counter }.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn thread_sleep_wakes_a_parked_fiber_from_another_thread() {
    let counter = AtomicUsize::new(0);
    let state = SleepEnv { counter: &counter };
    let task = unsafe { spawn_with(sleep_then_count, &state, 0) };
    unsafe { qlrt_task_join(task) };
    assert_eq!(counter.load(Ordering::SeqCst), 1);
}

/// 线程池的 job 记录在完成后必须可回收：重复等待返回 0。
#[test]
fn thread_completion_records_are_reclaimed() {
    unsafe { qlrt_thread_sleep(1) };
    // 同线程第二次 sleep 复用唤醒路径，不应残留外部等待（否则会 deadlock trap）。
    unsafe { qlrt_thread_sleep(1) };
    let job = unsafe { qlrt_thread_wait(9_999_999) };
    assert_eq!(job, 1, "unknown blocking job id must report 1");
}

/// 反复 spawn/join/free，直到调度器回收已经结束的任务记录（回收发生在
/// 回到调度器的路径上，与 fiber.rs 的 flush_graveyard 同款）。
fn flush_graveyard() {
    let counter = AtomicUsize::new(0);
    let task = unsafe { spawn_with(increment_counter, &counter, 0) };
    unsafe {
        qlrt_task_join(task);
    }
    unsafe { qlrt_task_free(task) };
}

#[test]
fn channels_do_not_leak_task_records() {
    flush_graveyard();
    let baseline = live_task_count();
    let channel = unsafe { qlrt_chan_new(8, 2) };
    let state = PingPong { channel };
    let receiver = unsafe { spawn_with(receive_three, &state, std::mem::size_of::<i64>()) };
    let sender = unsafe { spawn_with(send_three, &state, 0) };
    unsafe {
        qlrt_task_join(receiver);
        qlrt_task_join(sender);
        qlrt_task_free(receiver);
        qlrt_task_free(sender);
        qlrt_chan_close(channel);
        qlrt_chan_free(channel);
    }
    assert_eq!(live_task_count(), baseline);
}

// ---------------------------------------------------------------------------
// 误用 trap 的子进程探针
// ---------------------------------------------------------------------------

/// 子进程探针入口：按环境变量分发到具体误用场景。trap 会 abort 整个进程，
/// 所以父测试只能断言"非 0 退出 + stderr 含诊断文本"。
#[test]
fn chan_probe_entry() {
    if std::env::var_os("QL_S4_PROBE_CHILD").is_none() {
        return;
    }
    let scenario = std::env::var("QL_S4_PROBE_SCENARIO").expect("probe scenario");
    match scenario.as_str() {
        "chan-free-open" => {
            let channel = unsafe { qlrt_chan_new(8, 1) };
            unsafe { qlrt_chan_free(channel) };
        }
        "chan-null" => {
            unsafe { qlrt_chan_recv(ptr::null_mut()) };
        }
        "chan-deadlock" => {
            let channel = unsafe { qlrt_chan_new(8, 0) };
            let received = AtomicI64::new(0);
            let state = Rendezvous {
                channel,
                received: &received,
            };
            let receiver = unsafe { spawn_with(receive_one, &state, 0) };
            // 根上下文 join 一个永远等不到发送者的接收者：同线程死锁必须带通道提示。
            unsafe { qlrt_task_join(receiver) };
        }
        "atomic-bad-order" => {
            let cell = unsafe { qlrt_atomic_alloc(8) };
            unsafe { qlrt_atomic_load_i64(cell, 2) }; // release 不对 load 开放
        }
        "atomic-bad-failure-order" => {
            let cell = unsafe { qlrt_atomic_alloc(8) };
            unsafe { qlrt_atomic_compare_exchange_i64(cell, 0, 1, SEQ_CST, 3) };
        }
        // fence 的非法序契约：ABI 边界 trap 成可读诊断，绝不让 std 的 panic
        // 穿出去（那会变成没有诊断的 abort）。9 与 -1 分别越上界/下界。
        "atomic-bad-fence-order" => {
            unsafe { qlrt_atomic_fence(9) };
        }
        "atomic-bad-fence-order-negative" => {
            unsafe { qlrt_atomic_fence(-1) };
        }
        "cross-thread-task" => {
            let counter = AtomicUsize::new(0);
            let task = unsafe { spawn_with(increment_counter, &counter, 0) };
            let handle = task as usize;
            let joined = std::thread::spawn(move || unsafe {
                qlrt_task_join(handle as *mut ql_runtime::fiber::QlTask);
            })
            .join();
            let _ = joined;
        }
        other => panic!("unknown S4 probe scenario {other}"),
    }
    panic!("S4 contract trap did not fire");
}

fn run_s4_probe(scenario: &str, expect: &str) {
    let exe = std::env::current_exe().expect("test executable path");
    let output = std::process::Command::new(exe)
        .arg("--exact")
        .arg("chan_probe_entry")
        .arg("--nocapture")
        .env("QL_S4_PROBE_CHILD", "1")
        .env("QL_S4_PROBE_SCENARIO", scenario)
        .output()
        .expect("spawn child probe");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "child probe {scenario} must terminate the process; stderr = {stderr}"
    );
    assert!(
        stderr.contains(expect),
        "child probe {scenario} diagnostic must contain {expect:?}; stderr = {stderr}"
    );
}

#[test]
fn chan_free_without_close_traps() {
    run_s4_probe("chan-free-open", "still open");
}

#[test]
fn null_channel_handle_traps() {
    run_s4_probe("chan-null", "null channel handle");
}

#[test]
fn non_blocking_channel_misuse_traps_with_diagnostic() {
    run_s4_probe("chan-deadlock", "waiting on channels");
}

#[test]
fn invalid_atomic_memory_order_traps() {
    run_s4_probe("atomic-bad-order", "memory order 2 is not valid for a load");
}

#[test]
fn invalid_compare_exchange_failure_order_traps() {
    run_s4_probe(
        "atomic-bad-failure-order",
        "failure memory order 3 is not valid for a compare-exchange",
    );
}

#[test]
fn invalid_fence_order_traps() {
    run_s4_probe("atomic-bad-fence-order", "memory order 9 for a fence");
}

/// 负序同样必须给出确定诊断（不静默降级、也不 panic）。
#[test]
fn negative_fence_order_traps() {
    run_s4_probe(
        "atomic-bad-fence-order-negative",
        "memory order -1 for a fence",
    );
}

#[test]
fn cross_thread_task_handle_traps() {
    run_s4_probe("cross-thread-task", "cross-thread use of fiber");
}
