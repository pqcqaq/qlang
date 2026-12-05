use make_pending as schedule

struct Pending {
    tasks: (Task[Int], Task[Int]),
}

fn worker(value: Int) -> Int {
    return value
}

fn make_pending(base: Int) -> Pending {
    return Pending { tasks: (go worker(base), go worker(base + 2)) }
}

fn main() -> Int {
    let pending = schedule(base: 20)
    var total = 0
    for __task in pending.tasks { let value = __task.join();
        total = total + value
    }
    return total
}
