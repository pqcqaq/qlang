// S1.5 IR 黄金样例：`cancel` + 嵌套 `scope`。
//
// 句柄式任务用 cancel 消费，显式 scope 可以嵌套；每个 nursery 各自
// enter/exit，退出顺序是后进先出（LIFO）。IR 应包含 qlrt_task_cancel
// 与成对的 qlrt_scope_enter / qlrt_scope_exit。

fn work() -> Int {
    return 3
}

fn main() -> Int {
    let outer = scope {
        go work();
        let inner = scope {
            go work();
            5
        }
        inner
    }
    let handle = go work()
    handle.cancel()
    return outer
}
