// S1.5 IR 黄金样例：语句式 `go` 挂到显式 `scope` nursery。
//
// 语句式 `go f(...);` 的结果被丢弃，任务由 qlrt_scope_spawn 挂到最近的
// nursery，`scope` 退出时由 qlrt_scope_exit 统一 join。IR 中应能看到
// 根 nursery 与显式 scope 各一次 enter/exit 配对。

fn mark(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let value = scope {
        go mark(1);
        go mark(2);
        11
    }
    return value
}
