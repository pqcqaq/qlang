struct Pending {
    first: Task[Int],
    second: Task[Int],
}

fn worker(value: Int) -> Int {
    return value
}

fn schedule(value: Int) -> Task[Int] {
    let task = go worker(value)
    return task
}

fn outer_task(value: Int) -> Task[Int] {
    return go worker(value)
}

fn outer_pending(base: Int) -> Pending {
    return Pending { first: go worker(base), second: go worker(base + 1) }
}

fn main() -> Int {
    let first = schedule(1).join()

    let second_running = schedule(2)
    let second = second_running.join()

    let third_task = outer_task(3)
    let third = third_task.join()

    let fourth_task = outer_task(4)
    let fourth_running = fourth_task
    let fourth = fourth_running.join()

    let pending = outer_pending(5)
    let fifth = pending.first.join()
    let sixth_running = pending.second
    let sixth = sixth_running.join()

    return first + second + third + fourth + fifth + sixth
}
