package std.time

// 时间读取的最小薄封装：wall / monotonic / sleep 三个直映射，不做计时器
// builder、不做 Stopwatch 类型、不做时长格式化（2026-12-07 方向收缩）。
//
// `monotonic_ms` 用 QueryPerformanceCounter 而不是 CRT `clock`：本工具链
// （x86_64-pc-windows-gnu）实测 `clock()` 返回的是**进程 CPU 时间**而不是
// 墙上时间——`_sleep(300)` 后 `clock()` 只前进 45，`_sleep(1000)` 后前进
// 239（2026-12-07 实测）。拿它当单调时钟会在“睡眠/阻塞”期间完全停走，
// 所以这里换成 Win32 QPC（实测频率 10 MHz，精度 100 ns），QPC 不可用时
// 降级到 `GetTickCount64`（毫秒粒度、开机以来单调、实测步长约 15.6 ms）。
//
// 没有依赖：返回值全是 Int，不产生裸指针、没有所有权转移，也没有错误类型。

extern "c" {
    fn time(handle: *mut Int) -> Int
    fn QueryPerformanceCounter(counter: *mut Int) -> Int
    fn QueryPerformanceFrequency(counter: *mut Int) -> Int
    fn GetTickCount64() -> Int
    fn _sleep(millis: Int) -> Void
}

/// 当前 Unix 时间（秒，UTC 纪元起算），直接取 CRT `time`。粒度是 1 秒；
/// 同一秒内重复调用可能得到同一个值。
pub fn wall_seconds() -> Int {
    let empty: *mut Int = none
    return time(empty)
}

/// 单调时钟（毫秒），用于测时长：两次调用之差是经过的毫秒数，不受系统
/// 墙上时间调整影响。实现是 QPC，**只保证单调性与大约毫秒精度，不保证
/// 从 0 开始**（QPC 的起点是开机以来的计数）；单次调用的分辨率是实测
/// 100 ns，换算到毫秒时向下取整。QPC 任一调用失败时退回 `GetTickCount64`。
pub fn monotonic_ms() -> Int {
    var frequency: Int = 0
    var counter: Int = 0
    let frequency_slot: *mut Int = unsafe {
        (&frequency) as *mut Int
    }
    let counter_slot: *mut Int = unsafe {
        (&counter) as *mut Int
    }
    let read: Int = QueryPerformanceFrequency(frequency_slot)
    let taken: Int = QueryPerformanceCounter(counter_slot)
    if read == 0 {
        return GetTickCount64()
    }
    if taken == 0 {
        return GetTickCount64()
    }
    if frequency <= 0 {
        return GetTickCount64()
    }
    // 先除后乘再补余数，避免 `counter * 1000` 在长时间运行后溢出 i64。
    let seconds: Int = counter / frequency
    let remainder: Int = counter % frequency
    var millis: Int = seconds * 1000
    if remainder > 0 {
        millis = millis + (remainder * 1000) / frequency
    }
    return millis
}

/// 睡眠至少 `millis` 毫秒，阻塞当前 OS 线程（`_sleep` 直映射）。
///
/// 精度：实测的系统定时器粒度约 15.6 ms，所以 `sleep_ms(1)` 实际睡
/// 12–15 ms、`sleep_ms(30)` 睡 33–43 ms；这里不忙等，也不保证“最多
/// millis”（只保证不早于）。
///
/// `millis <= 0` 立即返回：CRT `_sleep` 的参数是 **unsigned int**，负数
/// 会被解释成一个接近 49 天的超长睡眠，所以必须在调用前挡住。大于
/// `INT_MAX` 的值按 `INT_MAX` 处理（一次调用最多约 24.8 天）。
pub fn sleep_ms(millis: Int) -> Void {
    if millis <= 0 {
        return
    }
    let cap: Int = 2147483647
    var request: Int = millis
    if request > cap {
        request = cap
    }
    _sleep(request)
}
