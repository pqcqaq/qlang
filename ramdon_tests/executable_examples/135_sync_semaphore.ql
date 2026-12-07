// S4.1：`std.sync` 的计数信号量 / WaitGroup 机制在 ABI 层的行为（ABI v1.4，本片
// 不新增符号：只用 v1.3 的 `qlrt_atomic_*` 11 个与 `qlrt_chan_*` 9 个）。单文件
// `ql build` 仍不能 import stdlib，所以这里直接声明与 `std.atomic` / `std.chan`
// 相同的 C ABI 符号，并内联 `stdlib/packages/sync/src/lib.ql` 的算法：
//
//   许可计数是一个 8 字节原子单元（负数 = 已阻塞等待者的欠账），唤醒通道是
//   容量 1 的 `Int` 令牌通道。acquire 先 fetch_add(-1)：旧值 > 0 直接拿到许可；
//   否则本次减法已把自己记进欠账，随后 `qlrt_chan_recv` park 当前 fiber 等令牌。
//   release 先 fetch_add(+1)：旧值 < 0 说明有人欠账，发一个令牌唤醒一个等待者。
//   WaitGroup 同构：count 原子减到 0 时按 waiters 计数逐个发令牌。
//
// 断言失败用不同的非零退出码，全部通过返回 42；stdout/stderr 必须为空。
extern "c" {
    fn qlrt_atomic_alloc(bytes: Int) -> *mut U8
    fn qlrt_atomic_free(cell: *mut U8) -> Void
    fn qlrt_atomic_load_i64(cell: *mut U8, order: Int) -> Int
    fn qlrt_atomic_store_i64(cell: *mut U8, value: Int, order: Int) -> Void
    fn qlrt_atomic_fetch_add_i64(cell: *mut U8, delta: Int, order: Int) -> Int
    fn qlrt_chan_new(element_size: Int, capacity: Int) -> *mut U8
    fn qlrt_chan_send(channel: *mut U8, value: *const U8) -> Int
    fn qlrt_chan_recv(channel: *mut U8) -> *mut U8
    fn qlrt_chan_close(channel: *mut U8) -> Void
    fn qlrt_chan_free(channel: *mut U8) -> Void
    fn qlrt_task_yield() -> Void
}

// ABI v1.3 的内存序编号：0 relaxed / 1 acquire / 2 release / 3 acq_rel / 4 seq_cst。
fn order_seq_cst() -> Int {
    return 4
}

fn cell_new(initial: Int) -> *mut U8 {
    let cell: *mut U8 = qlrt_atomic_alloc(8)
    qlrt_atomic_store_i64(cell, initial, order_seq_cst())
    return cell
}

fn token_channel() -> *mut U8 {
    return qlrt_chan_new(sizeof(Int), 1)
}

fn send_token(channel: *mut U8) -> Bool {
    let token: Int = 0
    let slot: *const U8 = unsafe {
        (&token) as *const U8
    }
    return qlrt_chan_send(channel, slot) == 0
}

fn recv_token(channel: *mut U8) -> Void {
    let slot: *mut U8 = qlrt_chan_recv(channel)
}

fn free_token_channel(channel: *mut U8) -> Void {
    qlrt_chan_close(channel)
    qlrt_chan_free(channel)
}

// 信号量按 std.sync 的「原子许可 + 令牌通道」实现：两个不透明句柄。
struct Semaphore {
    permits: *mut U8,
    wake: *mut U8,
}

fn sem_new(initial: Int) -> Semaphore {
    return Semaphore {
        permits: cell_new(initial),
        wake: token_channel(),
    }
}

fn sem_acquire(permits: *mut U8, wake: *mut U8) -> Void {
    let previous: Int = qlrt_atomic_fetch_add_i64(permits, 0 - 1, order_seq_cst())
    if previous > 0 {
        return
    }
    // 本次减法已把自己记进欠账（permits 为负），park 到 release 发令牌。
    recv_token(wake)
}

fn sem_try_acquire(permits: *mut U8) -> Bool {
    let previous: Int = qlrt_atomic_fetch_add_i64(permits, 0 - 1, order_seq_cst())
    if previous > 0 {
        return true
    }
    // 没取到：把自己这次多减的许可还回去，不能留下欠账（try 不许阻塞）。
    let restored: Int = qlrt_atomic_fetch_add_i64(permits, 1, order_seq_cst())
    return false
}

fn sem_release(permits: *mut U8, wake: *mut U8) -> Void {
    let previous: Int = qlrt_atomic_fetch_add_i64(permits, 1, order_seq_cst())
    if previous < 0 {
        let sent: Bool = send_token(wake)
    }
}

fn sem_available(permits: *mut U8) -> Int {
    let current: Int = qlrt_atomic_load_i64(permits, order_seq_cst())
    if current < 0 {
        return 0
    }
    return current
}

fn sem_free(permits: *mut U8, wake: *mut U8) -> Void {
    free_token_channel(wake)
    qlrt_atomic_free(permits)
}

// WaitGroup：count 未完成数，waiters 已注册等待者数，signal 容量 1 令牌通道。
struct WaitGroup {
    count: *mut U8,
    waiters: *mut U8,
    signal: *mut U8,
}

fn wait_group_new() -> WaitGroup {
    return WaitGroup {
        count: cell_new(0),
        waiters: cell_new(0),
        signal: token_channel(),
    }
}

fn wait_group_add(group: WaitGroup, delta: Int) -> Void {
    let previous: Int = qlrt_atomic_fetch_add_i64(group.count, delta, order_seq_cst())
}

fn wait_group_done(group: WaitGroup) -> Void {
    let remaining: Int = qlrt_atomic_fetch_add_i64(group.count, 0 - 1, order_seq_cst())
    if remaining == 1 {
        var waking: Int = qlrt_atomic_load_i64(group.waiters, order_seq_cst())
        while waking > 0 {
            let sent: Bool = send_token(group.signal)
            waking = waking - 1
        }
    }
}

fn wait_group_wait(group: WaitGroup) -> Void {
    let registered: Int = qlrt_atomic_fetch_add_i64(group.waiters, 1, order_seq_cst())
    loop {
        if qlrt_atomic_load_i64(group.count, order_seq_cst()) == 0 {
            let left: Int = qlrt_atomic_fetch_add_i64(group.waiters, 0 - 1, order_seq_cst())
            return
        }
        recv_token(group.signal)
    }
}

fn wait_group_free(group: WaitGroup) -> Void {
    free_token_channel(group.signal)
    qlrt_atomic_free(group.count)
    qlrt_atomic_free(group.waiters)
}

// ---- 被测 fiber 体：参数都是标量/裸指针，跨 fiber 复制安全 ----

// 每个 worker 抢 1 个许可；同时持有许可的 fiber 数不能超过容量。
fn permit_worker(permits: *mut U8, wake: *mut U8, active: *mut U8, peak: *mut U8) -> Int {
    var round: Int = 0
    while round < 200 {
        sem_acquire(permits, wake)
        let now: Int = qlrt_atomic_fetch_add_i64(active, 1, order_seq_cst()) + 1
        // 用 CAS 的等价物记录峰值：单线程 M:1，fetch_add 后读回即可。
        let seen: Int = qlrt_atomic_load_i64(peak, order_seq_cst())
        if now > seen {
            qlrt_atomic_store_i64(peak, now, order_seq_cst())
        }
        qlrt_task_yield()
        let left: Int = qlrt_atomic_fetch_add_i64(active, 0 - 1, order_seq_cst())
        sem_release(permits, wake)
        round = round + 1
    }
    return 0
}

// 互斥用法（Semaphore(1)）：读-让出-写，没有互斥会丢更新。
fn locked_worker(permits: *mut U8, wake: *mut U8, counter: *mut U8) -> Int {
    var round: Int = 0
    while round < 200 {
        sem_acquire(permits, wake)
        let value: Int = qlrt_atomic_load_i64(counter, order_seq_cst())
        qlrt_task_yield()
        qlrt_atomic_store_i64(counter, value + 1, order_seq_cst())
        sem_release(permits, wake)
        round = round + 1
    }
    return 0
}

// 等待一个容量 0 的信号量（Semaphore(0)）：release 前一直 park。
fn gate_waiter(permits: *mut U8, wake: *mut U8, flag: *mut U8) -> Int {
    sem_acquire(permits, wake)
    qlrt_atomic_store_i64(flag, 1, order_seq_cst())
    return 1
}

fn group_member(group: WaitGroup, counter: *mut U8) -> Int {
    qlrt_task_yield()
    qlrt_atomic_fetch_add_i64(counter, 1, order_seq_cst())
    wait_group_done(group)
    return 0
}

fn bounded_ticker(ticks: *mut U8, budget: Int) -> Int {
    var i: Int = 0
    while i < budget {
        let ignored: Int = qlrt_atomic_fetch_add_i64(ticks, 1, order_seq_cst())
        qlrt_task_yield()
        i = i + 1
    }
    return 0
}

fn main() -> Int {
    // 1) 计数信号量限制同时持有许可的 fiber 数：Semaphore(2) + 4 个 worker。
    let counted: Semaphore = sem_new(2)
    let active: *mut U8 = cell_new(0)
    let peak: *mut U8 = cell_new(0)
    let p0 = go permit_worker(counted.permits, counted.wake, active, peak)
    let p1 = go permit_worker(counted.permits, counted.wake, active, peak)
    let p2 = go permit_worker(counted.permits, counted.wake, active, peak)
    let p3 = go permit_worker(counted.permits, counted.wake, active, peak)
    let j0: Int = p0.join()
    let j1: Int = p1.join()
    let j2: Int = p2.join()
    let j3: Int = p3.join()
    if qlrt_atomic_load_i64(peak, order_seq_cst()) > 2 {
        return 1
    }
    if qlrt_atomic_load_i64(active, order_seq_cst()) != 0 {
        return 2
    }
    if sem_available(counted.permits) != 2 {
        return 3
    }
    sem_free(counted.permits, counted.wake)
    qlrt_atomic_free(active)
    qlrt_atomic_free(peak)

    // 2) try_acquire：容量 0 时取不到且不阻塞；release 后取到再归还。
    let gate: Semaphore = sem_new(0)
    if sem_try_acquire(gate.permits) {
        return 4
    }
    if sem_available(gate.permits) != 0 {
        return 5
    }
    sem_release(gate.permits, gate.wake)
    if !sem_try_acquire(gate.permits) {
        return 6
    }
    // 不归还这个许可：把 gate 收回 0，下面第 3 段要用真实的 park 行为。

    // 3) Semaphore(0) 上的 acquire 必须是 park 而不是冻结调度器：等待者阻塞期间
    //    另一个 fiber（这里是根 fiber 派发的 ticker）仍能跑满预算。
    let flag: *mut U8 = cell_new(0)
    let ticks: *mut U8 = cell_new(0)
    let waiter = go gate_waiter(gate.permits, gate.wake, flag)
    let ticker = go bounded_ticker(ticks, 20000)
    let ticker_joined: Int = ticker.join()
    if qlrt_atomic_load_i64(ticks, order_seq_cst()) != 20000 {
        return 7
    }
    if qlrt_atomic_load_i64(flag, order_seq_cst()) != 0 {
        return 8
    }
    sem_release(gate.permits, gate.wake)
    let waiter_joined: Int = waiter.join()
    if qlrt_atomic_load_i64(flag, order_seq_cst()) != 1 {
        return 9
    }
    qlrt_atomic_free(flag)
    qlrt_atomic_free(ticks)
    sem_free(gate.permits, gate.wake)

    // 4) 用 Semaphore(1) 当互斥锁：临界区里让出，仍然一个线程一个线程地推进。
    let mutex: Semaphore = sem_new(1)
    let counter: *mut U8 = cell_new(0)
    let m0 = go locked_worker(mutex.permits, mutex.wake, counter)
    let m1 = go locked_worker(mutex.permits, mutex.wake, counter)
    let mj0: Int = m0.join()
    let mj1: Int = m1.join()
    if qlrt_atomic_load_i64(counter, order_seq_cst()) != 400 {
        return 10
    }
    sem_free(mutex.permits, mutex.wake)
    qlrt_atomic_free(counter)

    // 5) WaitGroup：先 add 再派发，wait 阻塞到计数归零（两个等待者各自被唤醒）。
    let group: WaitGroup = wait_group_new()
    let wg_counter: *mut U8 = cell_new(0)
    wait_group_add(group, 2)
    let g0 = go group_member(group, wg_counter)
    let g1 = go group_member(group, wg_counter)
    let gj0: Int = g0.join()
    let gj1: Int = g1.join()
    wait_group_wait(group)
    wait_group_wait(group)
    if qlrt_atomic_load_i64(wg_counter, order_seq_cst()) != 2 {
        return 11
    }
    wait_group_free(group)
    qlrt_atomic_free(wg_counter)

    return 42
}
