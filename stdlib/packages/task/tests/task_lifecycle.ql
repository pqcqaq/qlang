// std.task 的生命周期补强测试：yield、cancelled、cancel、detach、try_join。
//
// 现有 spawn_blocking.ql 只覆盖受控阻塞作业；这里按 T-04/S-05/S-06 的承诺补
// 协作让出、协作取消标记、后台 detach 与两种 try_join 分支。所有观察都用
// "先起观察者、再起探针、join 探针"的 FIFO 顺序做确定性同步：go 不是调度点，
// join 是，因此队列里先入队的任务一定先跑，不存在 sleep 型竞态。

use std.atomic.AtomicInt as AtomicInt
use std.option.Option as Option
use std.task.cancelled as cancelled
use std.task.detach as detach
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

fn one() -> Int {
    return 1
}

fn two() -> Int {
    return 2
}

/// 让自己被调度一次的探针任务：返回 3。
fn probe() -> Int {
    yield_now()
    return 3
}

/// 在动作里让出一次再返回 5，用来证明 yield 不破坏返回值。
fn yield_worker() -> Int {
    yield_now()
    return 5
}

/// 取消观察者：任务第一次被调度时读取消标记，写 1（已取消）/2（未取消）。
fn cancel_watcher(flag: AtomicInt) -> Int {
    if cancelled() {
        flag.store(1)
        return 1
    }
    flag.store(2)
    return 2
}

/// detach 观察者：被后台化之后仍然要跑，跑完把 7 写进标记。
fn detach_worker(flag: AtomicInt) -> Int {
    flag.store(7)
    return 7
}

/// 普通 fiber 里读不到取消标记。
fn normal_cancelled() -> Bool {
    return cancelled()
}

/// yield 在 fiber 里是安全的调度点，返回值不变。
fn yield_status() -> Int {
    let handle = go yield_worker()
    return check_int(handle.join(), 5)
}

/// cancel 只设置协作标记并 detach（S-06：它不是调度点），任务照常被调度，
/// 第一次运行时 cancelled() 必须已经是 true。
fn cancel_status() -> Int {
    let flag: AtomicInt = AtomicInt.new(0)
    let watcher = go cancel_watcher(flag)
    watcher.cancel()
    // 队列里还有 watcher；起一个探针并 join 它，join 是调度点，因而 watcher
    // 一定先跑完并写入观察值。
    let marker = go probe()
    var failed = check_int(marker.join(), 3)
    failed = failed + check_int(flag.load(), 1)
    flag.free()
    return failed
}

/// detach 把句柄交给运行时：任务仍然会被调度、执行完，句柄不能也不该再 join。
fn detach_status() -> Int {
    let flag: AtomicInt = AtomicInt.new(0)
    let worker = go detach_worker(flag)
    detach(worker)
    let marker = go probe()
    var failed = check_int(marker.join(), 3)
    failed = failed + check_int(flag.load(), 7)
    flag.free()
    return failed
}

/// try_join 的"已完成"分支：先 join 第一个句柄让 FIFO 跑完第二个任务，
/// 此时第二个句柄已结束，try_join 读回结果并释放句柄（Some(2)）。
fn try_join_finished_status() -> Int {
    let first = go one()
    let second = go two()
    let first_value: Int = first.join()
    let joined: Option[Int] = second.try_join()
    let second_value: Int = match joined {
        Option.Some(value) => value,
        Option.None => 0 - 1,
    }
    return check_int(first_value, 1) + check_int(second_value, 2)
}

/// try_join 的"未完成"分支：刚 go 出来、还在队列里的句柄非阻塞地转后台，
/// 返回 None，父任务继续往下走。
fn try_join_pending_status() -> Int {
    let pending = go one()
    let joined: Option[Int] = pending.try_join()
    return check_bool(match joined {
        Option.Some(_) => false,
        Option.None => true,
    }, true)
}

fn main() -> Int {
    // 根上下文不是 fiber（task self 为 null），cancelled() 按约定返回 false。
    var failed = check_bool(cancelled(), false)
    let normal = go normal_cancelled()
    failed = failed + check_bool(normal.join(), false)
    failed = failed + yield_status()
    failed = failed + cancel_status()
    failed = failed + detach_status()
    failed = failed + try_join_finished_status()
    failed = failed + try_join_pending_status()
    return failed
}
