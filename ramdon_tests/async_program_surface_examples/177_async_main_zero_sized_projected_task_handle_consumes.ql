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
    let tuple = (go worker(), go worker())
    let tuple_first = tuple[0].join()
    let tuple_running = tuple[1]
    let tuple_second = tuple_running.join()

    let array = [go worker(), go worker()]
    let array_first = array[0].join()
    let array_running = array[1]
    let array_second = array_running.join()

    let pair = TaskPair { left: go worker(), right: go worker() }
    let struct_first = pair.left.join()
    let struct_running = pair.right
    let struct_second = struct_running.join()

    return score(tuple_first)
        + score(tuple_second)
        + score(array_first)
        + score(array_second)
        + score(struct_first)
        + score(struct_second)
}
