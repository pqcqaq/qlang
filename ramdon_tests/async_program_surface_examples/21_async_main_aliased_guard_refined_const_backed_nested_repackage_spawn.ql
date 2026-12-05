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

const INDEX: Int = 0

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var pending = Pending {
        tasks: [go worker(8), go worker(14)],
    }
    let alias = pending.tasks
    let slot = Slot { value: INDEX }
    if slot.value == 0 {
        let first = alias[slot.value].join()
        pending.tasks[0] = go worker(first + 5)
    }
    let env = Envelope {
        bundle: Bundle {
            left: alias[slot.value],
            right: go worker(11),
        },
        tail: pending.tasks[1],
    }
    let running = env.bundle.left
    let second = running.join()
    let extra = env.bundle.right.join()
    let tail = env.tail.join()
    return second + extra + tail
}
