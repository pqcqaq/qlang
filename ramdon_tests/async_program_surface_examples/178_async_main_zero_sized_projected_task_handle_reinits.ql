struct Wrap {
    values: [Int; 0],
}

struct TaskPair {
    left: Task[Wrap],
    right: Task[Wrap],
}

fn worker() -> Wrap {
    return Wrap { values: [] }
}

fn score(value: Wrap) -> Int {
    return 1
}

fn main() -> Int {
    var tuple = (go worker(), go worker())
    let tuple_first = tuple[0].join()
    tuple[0] = go worker()
    let tuple_second = tuple[0].join()

    var array = [go worker(), go worker()]
    let array_first = array[0].join()
    array[0] = go worker()
    let array_second = array[0].join()

    var pair = TaskPair { left: go worker(), right: go worker() }
    let struct_first = pair.left.join()
    pair.left = go worker()
    let struct_second = pair.left.join()

    let flag = true
    var conditional = [go worker(), go worker()]
    if flag {
        let first = conditional[0].join()
        conditional[0] = go worker()
    }
    let conditional_value = conditional[0].join()

    return score(tuple_first)
        + score(tuple_second)
        + score(array_first)
        + score(array_second)
        + score(struct_first)
        + score(struct_second)
        + score(conditional_value)
}
