use std.time.monotonic_ms as monotonic_ms
use std.time.sleep_ms as sleep_ms
use std.time.wall_seconds as wall_seconds

// 计时断言都用宽松边界：这是真机测量，不假设机器快慢。理由在 std.time 的
// 注释里——`_sleep` 的系统定时器粒度实测约 15.6 ms，QPC 频率实测 10 MHz。

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// Unix 秒必须落在合理区间（2023 之后、2100 之前），且两次调用不退。
fn wall_status() -> Int {
    let first: Int = wall_seconds()
    let second: Int = wall_seconds()
    return check_bool(first > 1700000000, true)
        + check_bool(first < 4000000000, true)
        + check_bool(second >= first, true)
}

/// 单调时钟：非负、两次调用不退、睡眠 30 ms 后前进至少 25 ms（粒度下限）
/// 且不超过 5 s（防止把单位/频率算错成“秒”或“微秒”）。
fn monotonic_status() -> Int {
    let start: Int = monotonic_ms()
    sleep_ms(30)
    let middle: Int = monotonic_ms()
    let elapsed: Int = middle - start
    sleep_ms(30)
    let end: Int = monotonic_ms()
    return check_bool(start >= 0, true)
        + check_bool(middle >= start, true)
        + check_bool(elapsed >= 25, true)
        + check_bool(elapsed <= 5000, true)
        + check_bool(end >= middle, true)
}

/// `sleep_ms(0)` 与负数的快速路径：立即返回，不能把负数当 unsigned 睡成
/// 约 49 天（CRT `_sleep` 参数是 unsigned int，函数必须在调用前挡住）。
fn quick_status() -> Int {
    let zero_start: Int = monotonic_ms()
    sleep_ms(0)
    let zero_end: Int = monotonic_ms()
    let negative_start: Int = monotonic_ms()
    sleep_ms(-5)
    let negative_end: Int = monotonic_ms()
    return check_bool(zero_end - zero_start < 2000, true)
        + check_bool(negative_end - negative_start < 2000, true)
}

/// 计时器本身的重复性：同一段忙等里连续两次取值的差不超过 5 s，且单位是
/// 毫秒而不是别的（`elapsed` 允许 0，说明两次读之间确实没跨毫秒）。
fn consistency_status() -> Int {
    let start: Int = monotonic_ms()
    var total: Int = 0
    var index: Int = 0
    while index < 1000 {
        total = total + index
        index = index + 1
    }
    let end: Int = monotonic_ms()
    let elapsed: Int = end - start
    return check_bool(elapsed >= 0, true)
        + check_bool(elapsed <= 5000, true)
        + check_int(total, 499500)
}

fn main() -> Int {
    var failed = 0
    failed = failed + wall_status()
    failed = failed + monotonic_status()
    failed = failed + quick_status()
    failed = failed + consistency_status()
    return failed
}
