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
    var pending = Pending {
        tasks: [go worker(10), go worker(16)],
    }
    let alias = pending.tasks
    if INDEX_ALIAS.value == 0 {
        let first = alias[INDEX_ALIAS.value].join()
        pending.tasks[0] = go worker(first + 8)
    }
    let env = Envelope {
        bundle: Bundle {
            tasks: [forward(alias[INDEX_ALIAS.value]), go worker(24)],
        },
        tail: pending.tasks[1],
    }
    let running = env.bundle.tasks[0]
    let second = running.join()
    let extra = env.bundle.tasks[1].join()
    let tail = env.tail.join()
    return second + extra + tail
}
