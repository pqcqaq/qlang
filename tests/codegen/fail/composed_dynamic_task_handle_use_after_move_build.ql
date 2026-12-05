// `Task[T]` 是仿射句柄：一次全量移动之后，原句柄就不能再用。旧 fixture 用
// 旧异步表面在动态下标上消费同一个句柄；S2 之后该表面已从语言里删除，
// 等价写法是把句柄交给按值接收 `Task[T]` 的辅助函数——传参本身就是一次
// 消费，borrowck 仍会在第二次消费时抓到「局部变量已被移动」。
//
// 这里故意用动态下标 `slots[row]`：borrowck 无法静态确定到底动了哪个元素，
// 只能把整条 `tasks` 记成已移动，这正是本 fixture 要锁定的诊断。

struct Wrap {
    values: [Int; 0],
}

fn worker(value: Int) -> Wrap {
    return Wrap { values: [value; 0] };
}

// 按值接收句柄并在函数体内 join，调用点因此成为一次「消费」。
fn consume(task: Task[Wrap]) -> Wrap {
    return task.join();
}

fn helper(row: Int) -> Wrap {
    let tasks = [go worker(1), go worker(2)];
    let slots = [row, row];
    let first = consume(tasks[slots[row]]);
    return consume(tasks[slots[row]]);
}

fn main() {}
