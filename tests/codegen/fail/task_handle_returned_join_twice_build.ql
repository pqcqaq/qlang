// 跨函数转发后重复消费：`pass(task)` 按值接走句柄、`pass` 把句柄作为返回值
// 交还，返回值绑定到 `returned` 后它与原句柄是同一条所有权链。第一次
// `returned.join()` 之后第二次 join 必须由 borrowck 报「局部变量已被移动」。
// 这覆盖跨函数返回值/归还路径，而不是只跟踪 `go` 直接产生的局部。

struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn pass(task: Task[Wrap]) -> Task[Wrap] {
    return task;
}

fn helper() -> Wrap {
    let task = go worker();
    let returned = pass(task);
    let first = returned.join();
    return returned.join();
}

fn main() {}
