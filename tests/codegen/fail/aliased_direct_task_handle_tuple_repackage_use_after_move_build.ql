// 句柄打包进元组后，用投影路径 `pair[1]` 消费两次。S2 的仿射诊断只跟
// 绑定名走：`let alias = task` 之后原句柄会立刻被记为已消费，所以旧 fixture
// 「先消费 task、再把 alias 重新打包」的顺序在新语法下已经无法产生诊断
// （这一诊断缺口记录在 report.md）。这里保留仍然可诊断的等价结构：句柄先
// 进入元组，再沿同一个投影路径消费两次，由 borrowck 报根局部变量已移动。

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
    let pair = (go worker(), go worker());
    let first = consume(pair[1]);
    return consume(pair[1]);
}

fn main() {}
