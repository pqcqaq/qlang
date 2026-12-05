struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
}

struct Bundle {
    left: Task[Int],
    right: Task[Int],
}

struct Envelope {
    bundle: Bundle,
    tail: Task[Int],
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var pending = Pending {
        tasks: [go worker(9), go worker(14)],
    }
    let slot = Slot { value: 0 }
    let alias = pending.tasks
    let first = alias[slot.value].join()
    pending.tasks[slot.value] = go worker(first + 4)
    let env = Envelope {
        bundle: Bundle {
            left: alias[slot.value],
            right: go worker(7),
        },
        tail: pending.tasks[1],
    }
    let running = env.bundle.left
    let second = running.join()
    let extra = env.bundle.right.join()
    let tail = env.tail.join()
    return second + extra + tail
}
