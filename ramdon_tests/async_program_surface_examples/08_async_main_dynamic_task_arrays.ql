struct Slot {
    value: Int,
}

struct Pending {
    tasks: [Task[Int]; 2],
    fallback: Task[Int],
}

fn worker(value: Int) -> Int {
    return value
}

fn choose() -> Int {
    return 0
}

fn main() -> Int {
    var index = 0

    var tasks = [go worker(1), go worker(2)]
    tasks[index] = go worker(3)
    let first = tasks[0].join()

    var precise = [go worker(4), go worker(5)]
    let slot = Slot { value: 0 }
    let second = precise[slot.value].join()
    precise[slot.value] = go worker(second + 1)
    let third = precise[slot.value].join()

    let pending = Pending {
        tasks: [go worker(6), go worker(7)],
        fallback: go worker(8),
    }
    let running = pending.tasks[index]
    let fourth = running.join()
    let fifth = pending.fallback.join()

    var projected = Pending {
        tasks: [go worker(9), go worker(10)],
        fallback: go worker(11),
    }
    let sixth = projected.tasks[slot.value].join()
    projected.tasks[slot.value] = go worker(sixth + 1)
    let seventh = projected.tasks[slot.value].join()

    let row = choose()
    var composed = [go worker(12), go worker(13)]
    let slots = [row, row]
    let alias = slots
    let eighth = composed[alias[row]].join()
    composed[slots[row]] = go worker(eighth + 1)
    let ninth = composed[alias[row]].join()

    return first
        + second
        + third
        + fourth
        + fifth
        + sixth
        + seventh
        + eighth
        + ninth
}
