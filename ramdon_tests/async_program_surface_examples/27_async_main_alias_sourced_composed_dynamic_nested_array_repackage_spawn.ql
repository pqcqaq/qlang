struct Pending {
    tasks: [Task[Int]; 2],
}

struct Bundle {
    tasks: [Task[Int]; 2],
}

struct Envelope {
    bundle: Bundle,
    tail: Task[Int],
}

fn worker(value: Int) -> Int {
    return value
}

fn choose() -> Int {
    return 0
}

fn main() -> Int {
    let row = choose()
    let slots = [row, row]
    let alias_slots = slots
    var pending = Pending {
        tasks: [go worker(9), go worker(14)],
    }
    let alias = pending.tasks
    let first = alias[alias_slots[row]].join()
    pending.tasks[slots[row]] = go worker(first + 6)
    let env = Envelope {
        bundle: Bundle {
            tasks: [alias[alias_slots[row]], go worker(19)],
        },
        tail: pending.tasks[1],
    }
    let running = env.bundle.tasks[0]
    let second = running.join()
    let extra = env.bundle.tasks[1].join()
    let tail = env.tail.join()
    return second + extra + tail
}
