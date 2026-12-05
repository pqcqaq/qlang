// 先消费数组的一个元素，再把同名根的另一个（已随别名移动的）元素重新打包
// 进元组：borrowck 应在打包处沿 `alias` 追到根 `tasks` 的移动记录。旧
// fixture 用两处异步消费表达同一结构；S2 之后统一用 `join()` 与按值传参
// 消费。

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
    let first = consume(tasks[index]);
    let pair = (alias[index], go worker());
    return consume(pair[0]);
}

fn main() {}
