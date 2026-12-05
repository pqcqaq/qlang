// 句柄先按值传给 `consume`（调用参数即一次消费），之后再 join 原句柄。
// 这里应同时命中两层诊断：typeck 的「已消费或已移动」，以及 borrowck 的
// 「局部变量已被移动」（移动发生在按值传参处）。两层都记录，避免以后只
// 保留其中一层时静默丢诊断。

struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn consume(task: Task[Wrap]) -> Wrap {
    return task.join();
}

fn helper() -> Wrap {
    let task = go worker();
    let first = consume(task);
    return task.join();
}

fn main() {}
