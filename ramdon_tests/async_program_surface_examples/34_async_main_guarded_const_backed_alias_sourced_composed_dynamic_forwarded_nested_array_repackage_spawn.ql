struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
}

struct Bundle {
    tasks: [Task[Int]; 2],
}

struct Envelope {
    bundle: Bundle,
    tail: Task[Int],
}

const INDEX: Int = 0

fn worker(value: Int) -> Int {
    return value
}

fn forward(task: Task[Int]) -> Task[Int] {
    return task
}

fn main() -> Int {
    let row = INDEX
    let slots = [row, row]
    let alias_slots = slots
    var pending = Pending {
        tasks: [go worker(8), go worker(14)],
    }
    let alias = pending.tasks
    let slot = Slot { value: INDEX }
    if slot.value == 0 {
        let first = alias[alias_slots[row]].join()
        pending.tasks[slots[row]] = go worker(first + 12)
    }
    let env = Envelope {
        bundle: Bundle {
            tasks: [forward(alias[alias_slots[row]]), go worker(28)],
        },
        tail: pending.tasks[1],
    }
    let running = env.bundle.tasks[0]
    let second = running.join()
    let extra = env.bundle.tasks[1].join()
    let tail = env.tail.join()
    return second + extra + tail
}
