// 与 composed 版本同一类错误，但消费用的下标数组先经过一次 `let alias = slots`
// 的别名绑定：borrowck 必须沿着别名找到根局部变量 `tasks` 的移动记录，而不是
// 只看别名本身。S2 之后旧异步表面已删除，消费动作改由按值接收 `Task[T]` 的
// 辅助函数完成。

struct Wrap {
    values: [Int; 0],
}

fn worker(value: Int) -> Wrap {
    return Wrap { values: [value; 0] };
}

fn consume(task: Task[Wrap]) -> Wrap {
    return task.join();
}

fn helper(row: Int) -> Wrap {
    let tasks = [go worker(1), go worker(2)];
    let slots = [row, row];
    let alias = slots;
    let first = consume(tasks[alias[row]]);
    return consume(tasks[slots[row]]);
}

fn main() {}
