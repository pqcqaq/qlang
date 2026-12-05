// 数组元素被消费两次：`consume(tasks[0])` 已经把 `tasks` 的第 0 个元素
// 按值移走，再取 `tasks[0]` 必须报「局部变量 `tasks` 已被移动」。字面量
// 下标可以精确到元素路径，因此诊断点名 `tasks` 而不是「可能已移动」。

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
    let tasks = [go worker(), go worker()];
    let first = consume(tasks[0]);
    return consume(tasks[0]);
}

fn main() {}
