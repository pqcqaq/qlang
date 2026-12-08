// 108：`cancel` 消费任务句柄。
//
// cancel 只设置协作取消标记，不 join、不阻塞；句柄用 cancel 消费掉之后
// 不需要再 join，程序不应崩溃或死锁。

fn work() -> Int {
    return 1
}

// 成功路径返回 42（可执行示例把退出码当作语义结果的约定）：只有真的走到
// `go` 建任务、`cancel` 消费句柄再正常结束才有 42；空 main 返回的 0 不会再被
// 当成成功。
fn main() -> Int {
    let handle = go work()
    handle.cancel()
    return 42
}
