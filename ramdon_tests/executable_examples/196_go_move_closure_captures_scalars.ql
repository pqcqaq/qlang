// S2 `go` + callable：捕获两个 copy-like 标量（Int）的 `move` 闭包。
// E-04：捕获值在 spawn 点按值复制进任务 env，任务帧因此只持有 16B callable
// 与捕获副本，绝不共享调用者栈；任务结束释放一次闭包环境。join 后观测到
// 40 + 2 = 42（结果只取决于复制进来的捕获值，与调度时序无关）。
//
// Exit codes: 42 on success, 1 if the captured scalars do not survive the copy.
//
// S2 `go` over a capturing `move` closure: two copy-like scalars (Int) are
// copied into the task environment at the spawn point, so the task never
// shares the caller's stack frame; the environment is released exactly once
// when the task ends. Joining observes 40 + 2 = 42.

fn main() -> Int {
    let base: Int = 40
    let offset: Int = 2
    let handle = go (move () => base + offset)()
    let value: Int = handle.join()
    if value != 42 {
        return 1
    }
    return 42
}
