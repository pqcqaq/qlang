struct Wrap {
    values: [Int; 0],
}

struct Pending {
    first: Task[Wrap],
    second: Task[Wrap],
}

fn worker() -> Wrap {
    return Wrap { values: [] }
}

fn schedule() -> Task[Wrap] {
    let task = go worker()
    return task
}

fn outer_task() -> Task[Wrap] {
    return go worker()
}

fn outer_pending() -> Pending {
    return Pending { first: go worker(), second: go worker() }
}

fn score(value: Wrap) -> Int {
    return 1
}

fn main() -> Int {
    let first = schedule().join()
    let second = schedule().join()

    let next = outer_task()
    let third = next.join()

    let pending = outer_pending()
    let fourth = pending.first.join()
    let fifth = pending.second.join()

    return score(first)
        + score(second)
        + score(third)
        + score(fourth)
        + score(fifth)
}
