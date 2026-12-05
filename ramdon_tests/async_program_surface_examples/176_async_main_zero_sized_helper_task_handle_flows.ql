struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [] }
}

fn other() -> Wrap {
    return Wrap { values: [] }
}

fn schedule() -> Task[Wrap] {
    return go worker()
}

fn forward(task: Task[Wrap]) -> Task[Wrap] {
    return task
}

fn score(value: Wrap) -> Int {
    return 1
}

fn main() -> Int {
    let direct = schedule().join()

    let bound = schedule()
    let bound_value = bound.join()

    let spawned = schedule()
    let spawned_value = spawned.join()

    let task = go other()
    let forwarded = forward(task)
    let forwarded_value = forwarded.join()

    let next = go worker()
    let running = forward(next)
    let running_value = running.join()

    return score(direct)
        + score(bound_value)
        + score(spawned_value)
        + score(forwarded_value)
        + score(running_value)
}
