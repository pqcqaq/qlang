// 直接句柄的别名转移：`let alias = task` 把消费责任整体转给 `alias`，原
// 句柄 `task` 从那行起就是「已消费/已移动」，不能再 join。旧 fixture 用先
// 消费别名、再消费原句柄的顺序触发移动诊断；S2 之后消费写成 `join()`，
// 诊断由 typeck 的仿射句柄表给出。

struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn helper() -> Wrap {
    let task = go worker();
    let alias = task;
    let first = alias.join();
    return task.join();
}

fn main() {}
