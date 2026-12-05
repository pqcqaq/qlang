struct TaskPair {
    left: Task[Int],
    right: Task[Int],
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var tuple = (go worker(1), go worker(2))
    let tuple_first = tuple[0].join()
    let tuple_running = tuple[1]
    let tuple_spawned = tuple_running.join()
    tuple[0] = go worker(7)
    let tuple_second = tuple[0].join()

    var array = [go worker(3), go worker(4)]
    let array_first = array[0].join()
    let array_running = array[1]
    let array_spawned = array_running.join()
    array[0] = go worker(8)
    let array_second = array[0].join()

    var pair = TaskPair { left: go worker(5), right: go worker(6) }
    let struct_first = pair.left.join()
    let struct_running = pair.right
    let struct_spawned = struct_running.join()
    pair.left = go worker(9)
    let struct_second = pair.left.join()

    return tuple_first
        + tuple_spawned
        + tuple_second
        + array_first
        + array_spawned
        + array_second
        + struct_first
        + struct_spawned
        + struct_second
}
