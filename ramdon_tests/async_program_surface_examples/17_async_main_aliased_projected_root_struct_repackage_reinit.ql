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
    pending.tasks[slot.value] = go worker(first + 3)
    let bundle = Bundle {
        left: alias[slot.value],
        right: go worker(6),
    }
    let second = bundle.left.join()
    let extra = bundle.right.join()
    let tail = pending.tasks[1].join()
    return second + extra + tail
}
