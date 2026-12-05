// 句柄创建后从未消费，也没有转移出函数：块退出时 typeck 的仿射句柄表必须
// 报「从未消费」。这覆盖 T-01 的另一半——句柄既不能丢，也不能忘。

struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn helper() -> Wrap {
    let task = go worker();
    return Wrap { values: [0; 0] };
}

fn main() {}
