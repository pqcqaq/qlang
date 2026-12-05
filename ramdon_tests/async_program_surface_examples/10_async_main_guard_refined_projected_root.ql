struct Slot {
    value: Int,
}

struct Pending {
    tasks: [Task[Int]; 2],
}

fn worker(value: Int) -> Int {
    return value
}

fn guard_refined(index: Int) -> Int {
    var tasks = [go worker(10), go worker(20)]
    if index == 0 {
        let first = tasks[index].join()
        tasks[0] = go worker(first + 5)
    }
    let refreshed = tasks[0].join()
    let tail = tasks[1].join()
    return refreshed + tail
}

fn main() -> Int {
    var pending = Pending {
        tasks: [go worker(3), go worker(4)],
    }
    let slot = Slot { value: 0 }
    let first = pending.tasks[slot.value].join()
    pending.tasks[slot.value] = go worker(first + 7)
    let refreshed = pending.tasks[slot.value].join()
    let helper_total = guard_refined(0)
    let tail = pending.tasks[1].join()
    return helper_total + refreshed + tail
}
