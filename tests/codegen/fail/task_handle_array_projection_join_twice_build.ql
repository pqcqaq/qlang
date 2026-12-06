// 数组静态下标投影上的重复消费：`tasks[0].join()` 消费的是 `tasks` 的第 0
// 个元素路径，第二次取同一下标必须报「局部变量 `tasks` 已被移动」。字面量
// 下标可以精确到元素路径，所以诊断点名 `tasks` 而不是「可能已移动」。

struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn helper() -> Wrap {
    let tasks = [go worker(), go worker()];
    let first = tasks[0].join();
    return tasks[0].join();
}

fn main() {}
