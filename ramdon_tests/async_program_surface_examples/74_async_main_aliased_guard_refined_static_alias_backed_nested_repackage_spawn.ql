use SLOT as INDEX_ALIAS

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

static SLOT: Slot = Slot { value: 0 }

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var pending = Pending {
        tasks: [go worker(9), go worker(15)],
    }
    let alias = pending.tasks
    if INDEX_ALIAS.value == 0 {
        let first = alias[INDEX_ALIAS.value].join()
        pending.tasks[0] = go worker(first + 6)
    }
    let env = Envelope {
        bundle: Bundle {
            left: alias[INDEX_ALIAS.value],
            right: go worker(12),
        },
        tail: pending.tasks[1],
    }
    let running = env.bundle.left
    let second = running.join()
    let extra = env.bundle.right.join()
    let tail = env.tail.join()
    return second + extra + tail
}
