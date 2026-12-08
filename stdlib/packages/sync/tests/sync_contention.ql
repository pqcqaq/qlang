// std.sync 的争用补强测试：多个等待者的 Mutex、被阻塞等待者的 Semaphore，
// 以及"动作中途让出"的 Once（并发首次执行恰好一次）。
//
// 现有 smoke.ql 只覆盖单个竞争者；这里补多等待者与阻塞观察点，断言值都与
// 唤醒顺序无关（计数器求总和），只依赖"就绪队列 FIFO + yield/join 是调度点"
// 这两条 S-05/S-06 承诺，不是 sleep 型竞态。

use std.atomic.AtomicInt as AtomicInt
use std.sync.Mutex as Mutex
use std.sync.Once as Once
use std.sync.Semaphore as Semaphore
use std.task.yield as yield_now

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// Mutex 的竞争者：拿到锁后把共享计数加 1（原子加，顺序无关），再解锁。
fn mutex_worker(mutex: Mutex, counter: AtomicInt) -> Int {
    mutex.lock()
    let previous: Int = counter.fetch_add(1)
    mutex.unlock()
    return 1
}

/// Semaphore 的等待者：阻塞到拿到许可，返回 1 供 join 求和。
fn sem_waiter(gate: Semaphore) -> Int {
    gate.acquire()
    return 1
}

/// Once 的动作：在动作内部主动让出，让并发的第二个调用者真的堵在入口上，
/// 从而走到"等第一个完成后返回 false"的分支。
fn yielding_mark() -> Void {
    yield_now()
    return
}

/// Once 的并发调用者：返回本次 do 是否真的执行了动作。
fn once_caller(once: Once) -> Bool {
    return once.do(yielding_mark)
}

/// 三个等待者：主上下文持锁时它们全部阻塞在 lock 上，计数保持 0；解锁后
/// 逐个拿锁，每个恰好加 1，最终总和与计数都必须是 3。
fn mutex_contention_status() -> Int {
    let mutex: Mutex = Mutex.new()
    let counter: AtomicInt = AtomicInt.new(0)
    var failed = 0
    mutex.lock()
    let first = go mutex_worker(mutex, counter)
    let second = go mutex_worker(mutex, counter)
    let third = go mutex_worker(mutex, counter)
    // yield 让三个竞争者各自跑到 lock 上阻塞。
    yield_now()
    failed = failed + check_int(counter.load(), 0)
    mutex.unlock()
    failed = failed + check_int(first.join() + second.join() + third.join(), 3)
    failed = failed + check_int(counter.load(), 3)
    // 锁回到空闲：还能再 lock/unlock。
    mutex.lock()
    mutex.unlock()
    mutex.free()
    counter.free()
    return failed
}

/// 两个许可等待者：确认它们阻塞时 available() 报 0、try_acquire 不抢走欠账的
/// 许可；两次 release 后两个等待者都被唤醒，许可数回到 0。
fn semaphore_waiters_status() -> Int {
    let gate: Semaphore = Semaphore.new(0)
    let first = go sem_waiter(gate)
    let second = go sem_waiter(gate)
    yield_now()
    var failed = check_int(gate.available(), 0)
    failed = failed + check_bool(gate.try_acquire(), false)
    gate.release()
    gate.release()
    failed = failed + check_int(first.join() + second.join(), 2)
    failed = failed + check_int(gate.available(), 0)
    gate.free()
    return failed
}

/// Once 并发首次执行：第一个调用者进入动作后让出，第二个调用者此时必须阻塞
/// 在 Once 入口上；第一个完成后第二个返回 false（没有执行动作）。恰好一次
/// 的证据是"两次调用里正好一次 true"。
fn once_concurrent_status() -> Int {
    let once: Once = Once.new()
    var failed = check_bool(once.status(), false)
    let caller = go once_caller(once)
    // 让 caller 进入 do() 并把状态推进到"动作执行中"（它在动作里让出）。
    yield_now()
    failed = failed + check_bool(once.do(yielding_mark), false)
    failed = failed + check_bool(caller.join(), true)
    failed = failed + check_bool(once.status(), true)
    // 完成之后再来一次也走快路径。
    failed = failed + check_bool(once.do(yielding_mark), false)
    once.free()
    return failed
}

fn main() -> Int {
    return mutex_contention_status()
        + semaphore_waiters_status()
        + once_concurrent_status()
}
