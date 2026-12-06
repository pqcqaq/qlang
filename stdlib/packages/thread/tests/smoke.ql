use std.thread.sleep as sleep
use std.thread.workers as workers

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

/// fiber 里 sleep：fiber 阻塞在受控 worker 上，根上下文 join 时不能触发死锁 trap
/// （规范 S-10：外部等待不算死锁）。
fn sleep_in_fiber() -> Int {
    sleep(2)
    return 7
}

fn main() -> Int {
    var failed = 0

    failed = failed + check_bool(workers() >= 2, true)

    // 根上下文直接睡：阻塞的是根，不是 before 的 park trap。
    sleep(1)
    sleep(0)
    failed = failed + check_int(workers(), workers())

    let handle = go sleep_in_fiber()
    failed = failed + check_int(handle.join(), 7)

    return failed
}
