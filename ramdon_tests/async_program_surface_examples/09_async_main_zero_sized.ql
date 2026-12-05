struct Wrap {
    values: [Int; 0],
}

struct Slot {
    value: Int,
}

struct TaskPair {
    left: Task[Wrap],
    right: Task[Wrap],
}

fn worker() -> Wrap {
    return Wrap { values: [] }
}

fn outer() -> Task[Wrap] {
    return go worker()
}

fn take_zero(values: [Int; 0], wrap: Wrap, nested: [[Int; 0]; 1]) -> Wrap {
    return wrap
}

fn score(value: Wrap) -> Int {
    return 1
}

fn main() -> Int {
    let zero = take_zero([], Wrap { values: [] }, [[]])

    let next = outer()
    let nested = next.join()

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

    var tasks = [go worker(), go worker()]
    let slot = Slot { value: 0 }
    let dynamic_first = tasks[slot.value].join()
    tasks[slot.value] = go worker()
    let dynamic_second = tasks[slot.value].join()

    return score(zero)
        + score(nested)
        + score(tuple_first)
        + score(tuple_second)
        + score(array_first)
        + score(array_second)
        + score(struct_first)
        + score(struct_second)
        + score(dynamic_first)
        + score(dynamic_second)
}
