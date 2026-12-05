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
        tasks: [go worker(7), go worker(11)],
    }
    let slot = Slot { value: 0 }
    let alias = pending.tasks
    if slot.value == 0 {
        let first = alias[slot.value].join()
        pending.tasks[0] = go worker(first + 3)
    }
    let second = alias[0].join()
    let tail = pending.tasks[1].join()
    return second + tail
}
