// 同一个 `Task[T]` 句柄被 join 两次：第一次 join 已经消费句柄，第二次必须
// 由 typeck 的仿射句柄表报「已消费或已移动」。这是 S2 新语法下最直接的
// 重复消费形态，旧语法版本没有对应的独立 fixture。

struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn helper() -> Wrap {
    let task = go worker();
    let first = task.join();
    return task.join();
}

fn main() {}
