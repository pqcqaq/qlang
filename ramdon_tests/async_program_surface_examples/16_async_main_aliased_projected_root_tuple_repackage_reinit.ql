struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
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
    let pair = (alias[slot.value], go worker(5))
    let second = pair[0].join()
    let extra = pair[1].join()
    let tail = pending.tasks[1].join()
    return second + extra + tail
}
