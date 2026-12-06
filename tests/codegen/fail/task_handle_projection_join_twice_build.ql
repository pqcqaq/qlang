// 结构体字段投影上的重复消费：第一次 `holder.task.join()` 就把 `holder.task`
// 这条路径消费掉了，第二次 join 必须由 borrowck 的移动状态报
// 「局部变量 `holder` 已被移动」。T-01/T-03 要求句柄恰好消费一次，消费必须
// 沿字段投影路径记录，而不是只看直接局部。

struct Wrap {
    values: [Int; 0],
}

struct Holder {
    task: Task[Wrap],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn helper() -> Wrap {
    let holder = Holder { task: go worker() };
    let first = holder.task.join();
    return holder.task.join();
}

fn main() {}
