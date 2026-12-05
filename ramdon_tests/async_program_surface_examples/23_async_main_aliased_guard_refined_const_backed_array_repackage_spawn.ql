struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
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
    let tasks = [alias[slot.value], go worker(13)]
    let running = tasks[0]
    let second = running.join()
    let extra = tasks[1].join()
    let tail = pending.tasks[1].join()
    return second + extra + tail
}
