// 投影根常量下标：结构体字段 `pending.tasks[INDEX]` 被消费之后，再用字面量
// 下标 `pending.tasks[0]` 消费同一个字段里的句柄。两个下标在编译期相等，
// 因此是对根局部变量 `pending` 的第二次全量移动。旧 fixture 用两次异步
// 消费表达，S2 之后改为按值传参给 `consume`。

struct Wrap {
    values: [Int; 0],
}

struct Pending {
    tasks: [Task[Wrap]; 2],
}

const INDEX: Int = 0;

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn consume(task: Task[Wrap]) -> Wrap {
    return task.join();
}

fn helper() -> Wrap {
    let pending = Pending {
        tasks: [go worker(), go worker()],
    };
    let first = consume(pending.tasks[INDEX]);
    return consume(pending.tasks[0]);
}

fn main() {}
