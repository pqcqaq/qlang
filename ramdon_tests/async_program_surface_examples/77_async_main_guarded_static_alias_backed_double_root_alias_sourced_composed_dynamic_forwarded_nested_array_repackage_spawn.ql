use SLOT as INDEX_ALIAS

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

static SLOT: Slot = Slot { value: 0 }

fn worker(value: Int) -> Int {
    return value
}

fn forward(task: Task[Int]) -> Task[Int] {
    return task
}

fn main() -> Int {
    let row = INDEX_ALIAS.value
    let slots = [row, row]
    let alias_slots = slots
    var pending = Pending {
        tasks: [go worker(11), go worker(17)],
    }
    let root = pending.tasks
    let alias = root
    if INDEX_ALIAS.value == 0 {
        let first = alias[alias_slots[row]].join()
        pending.tasks[slots[row]] = go worker(first + 12)
    }
    let env = Envelope {
        bundle: Bundle {
            tasks: [forward(alias[alias_slots[row]]), go worker(29)],
        },
        tail: pending.tasks[1],
    }
    let running = env.bundle.tasks[0]
    let second = running.join()
    let extra = env.bundle.tasks[1].join()
    let tail = env.tail.join()
    return second + extra + tail
}
