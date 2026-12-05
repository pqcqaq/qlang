// 动态下标写回：某个元素被消费之后，再用动态下标给同一个数组的（可能是
// 同一个）位置重新赋一个 `go` 句柄。因为下标是运行时值，borrowck 只能得出
// 「可能已移动」，于是第二次消费报 `may have been moved on another
// control-flow path`。旧 fixture 用异步消费表达，S2 之后改成按值传参。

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
    var tasks = [go worker(), go worker()];
    let first = consume(tasks[0]);
    tasks[index] = go worker();
    return consume(tasks[0]);
}

fn main() {}
