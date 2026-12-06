package std.thread

// 受控阻塞工作线程（spawn_blocking），S4.0 ABI v1.3。
//
// S4 仍保持 M:1 协作式调度（规范 S-05）。这里的工作线程**不跑 fiber**：它只
// 执行宿主提供的阻塞操作，把完成事件投递回 owner 线程的唤醒队列；owner 在
// 没有可运行 fiber 且存在外部等待时阻塞 OS 事件而不是报死锁（规范 S-10）。
//
// 语言没有函数指针类型，QL 侧无法把任意函数交给工作线程；S4.0 暴露的唯一
// 用户可见原语是 `sleep`（工作线程睡眠，owner park，完成包跨线程唤醒）。
// 通用 thunk 形式（`spawn_blocking(fn)`）列在 S4.2/deferred。

extern "c" {
    fn qlrt_thread_sleep(millis: Int) -> Void
    fn qlrt_thread_workers() -> Int
}

/// 让出当前上下文到受控阻塞工作线程睡眠 `millis` 毫秒。
///
/// fiber 调用时 park（可被取消/唤醒），根上下文调用时阻塞根上下文；两种路径
/// 都不触发 `qlrt_task_park` 的根上下文 trap。睡眠期间其它 ready fiber 照常
/// 运行。
pub fn sleep(millis: Int) -> Void {
    qlrt_thread_sleep(millis)
}

/// 受控阻塞工作线程的数量（首次使用时惰性创建，2..=4，按机器并行度）。
pub fn workers() -> Int {
    return qlrt_thread_workers()
}
