// 句柄作为结构体字段被消费两次：第一次把 `holder.task` 按值传给 `consume`
// 就把整个 `holder` 的该字段移走了，第二次再传同一个字段必须由 borrowck
// 报「局部变量 `holder` 已被移动」。这条覆盖投影路径（字段），与数组下标
// 版本互为对照。

struct Wrap {
    values: [Int; 0],
}

struct Holder {
    task: Task[Wrap],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn consume(task: Task[Wrap]) -> Wrap {
    return task.join();
}

fn helper() -> Wrap {
    let holder = Holder { task: go worker() };
    let first = consume(holder.task);
    return consume(holder.task);
}

fn main() {}
