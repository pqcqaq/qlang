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
        tasks: [go worker(5), go worker(8)],
    }
    let slot = Slot { value: 0 }
    let alias = pending.tasks
    let first = alias[slot.value].join()
    pending.tasks[slot.value] = go worker(first + 4)
    let second = alias[slot.value].join()
    let tail = pending.tasks[1].join()
    return second + tail
}
