// 108：`cancel` 消费任务句柄。
//
// cancel 只设置协作取消标记，不 join、不阻塞；句柄用 cancel 消费掉之后
// 不需要再 join，程序不应崩溃或死锁。

fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    handle.cancel()
    return 0
}
