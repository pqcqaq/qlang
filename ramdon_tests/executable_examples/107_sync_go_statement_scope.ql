// 107：语句式 `go f();` 挂到显式 `scope` nursery。
//
// 语句式 go 的结果被丢弃，不需要句柄；`scope` 退出时自动 join 所有挂上去的
// 任务（C-06/C-07），块的尾值仍然是 scope 表达式的值。

fn mark(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let value = scope {
        go mark(1);
        go mark(2);
        7
    }
    return value
}
