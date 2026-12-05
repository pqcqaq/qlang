// 动态下标消费 + 数组别名：`let alias = tasks` 把整个数组的所有权转给
// `alias`，因此第一次 `consume(alias[index])` 之后，再用 `tasks[index]`
// 取元素就是使用已移动的根局部变量。旧 fixture 的两次异步消费在这里
// 换成两次按值传参消费，诊断仍落在根局部变量 `tasks` 上。

struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn consume(task: Task[Wrap]) -> Wrap {
    return task.join();
}

fn helper(index: Int) -> Wrap {
    let tasks = [go worker(), go worker()];
    let alias = tasks;
    let first = consume(alias[index]);
    return consume(tasks[index]);
}

fn main() {}
