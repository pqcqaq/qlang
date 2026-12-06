// join 之后重新绑定再消费：`task.join()` 已经消费句柄，随后 `let alias = task`
// 又是一次按值读，必须报「局部变量 `task` 已被移动」。这是 S2 句柄仿射性里
// 容易被漏掉的一种写法——重新绑定看起来像「换个名字继续用」，实际是第二次
// 使用同一个已消费句柄。

struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [0; 0] };
}

fn helper() -> Wrap {
    let task = go worker();
    let first = task.join();
    let alias = task;
    return alias.join();
}

fn main() {}
