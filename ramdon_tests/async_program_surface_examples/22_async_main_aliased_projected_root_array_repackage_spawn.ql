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
    pending.tasks[slot.value] = go worker(first + 4)
    let tasks = [alias[slot.value], go worker(10)]
    let running = tasks[0]
    let second = running.join()
    let extra = tasks[1].join()
    let tail = pending.tasks[1].join()
    return second + extra + tail
}
