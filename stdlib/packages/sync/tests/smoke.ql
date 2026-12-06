use std.atomic.AtomicInt as AtomicInt
use std.sync.Mutex as Mutex
use std.sync.Once as Once
use std.sync.Semaphore as Semaphore
use std.sync.WaitGroup as WaitGroup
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

fn mark() -> Void {
    return
}

/// WaitGroup 的工作 fiber：done 一次后退场，返回 1 供 join 求和。
fn worker_done(group: WaitGroup) -> Int {
    group.done()
    return 1
}

/// WaitGroup 的等待 fiber：wait 返回后返回 7，用于证明被唤醒。
fn waiter_seven(group: WaitGroup) -> Int {
    group.wait()
    return 7
}

/// Semaphore 的工作 fiber：阻塞 acquire 后报告当时仍可见的许可数，再 release。
fn sem_worker(sem: Semaphore) -> Int {
    sem.acquire()
    let level: Int = sem.available()
    sem.release()
    return level
}

/// Mutex 的工作 fiber：加锁后把共享原子计数加 1，再解锁。
fn mutex_worker(mutex: Mutex, counter: AtomicInt) -> Int {
    mutex.lock()
    let previous: Int = counter.fetch_add(1)
    mutex.unlock()
    return 1
}

/// Once 的并发调用者：返回本次 do 是否真的执行了 action。
fn once_do(once: Once) -> Bool {
    return once.do(mark)
}

fn main() -> Int {
    var failed = 0

    // ---- WaitGroup：add 先于 go，wait 等全部 done，join 收尾 ----
    let group: WaitGroup = WaitGroup.new()
    group.add(3)
    let first = go worker_done(group)
    let second = go worker_done(group)
    let third = go worker_done(group)
    group.wait()
    failed = failed + check_int(first.join() + second.join() + third.join(), 3)
    // wait 返回后复用：计数已归零，可以再开一轮（Go 允许的用法）。
    group.add(1)
    let again = go worker_done(group)
    group.wait()
    failed = failed + check_int(again.join(), 1)
    group.free()

    // ---- WaitGroup：两个 fiber 同时 wait，done 到 0 时逐一广播（不漏唤醒）----
    let broadcast: WaitGroup = WaitGroup.new()
    broadcast.add(2)
    let left = go waiter_seven(broadcast)
    let right = go waiter_seven(broadcast)
    yield_now()
    broadcast.done()
    broadcast.done()
    failed = failed + check_int(left.join() + right.join(), 14)
    broadcast.free()

    // ---- Semaphore：许可计数、非阻塞 try_acquire ----
    let sem: Semaphore = Semaphore.new(2)
    failed = failed + check_int(sem.available(), 2)
    sem.acquire()
    failed = failed + check_int(sem.available(), 1)
    sem.acquire()
    failed = failed + check_int(sem.available(), 0)
    failed = failed + check_bool(sem.try_acquire(), false)
    sem.release()
    failed = failed + check_int(sem.available(), 1)
    failed = failed + check_bool(sem.try_acquire(), true)
    failed = failed + check_int(sem.available(), 0)
    sem.release()
    sem.release()
    failed = failed + check_int(sem.available(), 2)
    sem.free()

    // ---- Semaphore：initial == 0 合法，acquire 阻塞到 release ----
    let gate: Semaphore = Semaphore.new(0)
    failed = failed + check_int(gate.available(), 0)
    let blocked = go sem_worker(gate)
    yield_now()
    // 工作 fiber 已在 acquire 上阻塞，主上下文释放在前它仍拿不到许可。
    failed = failed + check_int(gate.available(), 0)
    gate.release()
    // 工作 fiber acquire 后看到 0（release 的许可立刻被它消费），release 归还后 1。
    failed = failed + check_int(blocked.join(), 0)
    failed = failed + check_int(gate.available(), 1)
    gate.free()

    // ---- Mutex：手工 lock/unlock 的互斥（没有 RAII guard）----
    let mutex: Mutex = Mutex.new()
    let counter: AtomicInt = AtomicInt.new(0)
    mutex.lock()
    let contender = go mutex_worker(mutex, counter)
    yield_now()
    // 主上下文持锁期间，工作 fiber 阻塞在 lock 上，计数保持 0。
    failed = failed + check_int(counter.load(), 0)
    mutex.unlock()
    failed = failed + check_int(contender.join(), 1)
    failed = failed + check_int(counter.load(), 1)
    // 解锁后可再次加锁（锁回到空闲）。
    mutex.lock()
    mutex.unlock()
    mutex.free()
    counter.free()

    // ---- Once：动作只执行一次；后续调用返回 false，status 反映完成 ----
    let once: Once = Once.new()
    failed = failed + check_bool(once.status(), false)
    failed = failed + check_bool(once.do(mark), true)
    failed = failed + check_bool(once.status(), true)
    failed = failed + check_bool(once.do(mark), false)
    // 已完成之后，另一 fiber 的并发调用也走快路径返回 false。
    let after = go once_do(once)
    failed = failed + check_bool(after.join(), false)
    once.free()

    return failed
}
