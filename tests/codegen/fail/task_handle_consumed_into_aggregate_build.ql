// 已消费句柄装进聚合字段：`task.join()` 之后 `TaskPair { left: task }` 又在读
// 同一个句柄，必须报「局部变量 `task` 已被移动」。聚合构造是句柄的合法去向
// （T-02 允许句柄放进结构体/数组），但前提是句柄仍然活着；这条覆盖「消费后
// 再装进聚合」的静默缺口。

struct Wrap {
    values: [Int; 0],
}

struct TaskPair {
    left: Task[Wrap],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn helper() -> Wrap {
    let task = go worker();
    let first = task.join();
    let pair = TaskPair { left: task };
    return pair.left.join();
}

fn main() {}
