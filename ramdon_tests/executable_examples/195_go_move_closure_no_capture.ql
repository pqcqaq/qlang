// S2 `go` + callable：非捕获 `move` 闭包作为 `go` 的 callee。
// 任务帧里存 16B callable（代码指针 + 空环境指针），生成的 thunk 按
// env-first 调用约定发起点用；任务结束对空环境调用 free（no-op）。join 后
// 观测到 42。
//
// Exit codes: 42 on success, 1 if the spawned closure does not produce 42.
//
// S2 `go` over a callable value: a non-capturing `move` closure used as the
// `go` callee. The task frame stores the 16-byte callable (code pointer plus a
// null environment), the generated thunk calls it with the env-first
// convention, and the task frees the (null) environment once when it finishes.

fn main() -> Int {
    let handle = go (move () => 42)()
    let value: Int = handle.join()
    if value != 42 {
        return 1
    }
    return 42
}
