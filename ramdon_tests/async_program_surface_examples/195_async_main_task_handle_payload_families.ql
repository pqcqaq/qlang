struct Pending {
    task: Task[Int],
    value: Int,
}

fn worker(value: Int) -> Int {
    return value
}

fn outer_task(value: Int) -> Task[Int] {
    return go worker(value)
}

fn tuple_payload(base: Int) -> (Task[Int], Task[Int]) {
    return (go worker(base), go worker(base + 1))
}

fn array_payload(base: Int) -> [Task[Int]; 2] {
    return [go worker(base), go worker(base + 1)]
}

fn nested_payload(base: Int) -> [Pending; 2] {
    return [
        Pending { task: go worker(base), value: base + 10 },
        Pending { task: go worker(base + 1), value: base + 11 },
    ]
}

fn main() -> Int {
    let next = outer_task(1)
    let first = next.join()

    let pair = tuple_payload(2)
    let second = pair[0].join()
    let pair_running = pair[1]
    let third = pair_running.join()

    let tasks = array_payload(4)
    let fourth = tasks[0].join()
    let array_running = tasks[1]
    let fifth = array_running.join()

    let pending = nested_payload(6)
    let sixth = pending[0].task.join()
    let nested_running = pending[1].task
    let seventh = nested_running.join()

    return first
        + second
        + third
        + fourth
        + fifth
        + sixth
        + seventh
        + pending[0].value
        + pending[1].value
}
