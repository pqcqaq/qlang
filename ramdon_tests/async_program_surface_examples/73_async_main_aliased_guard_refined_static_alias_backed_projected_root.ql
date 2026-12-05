use SLOT as INDEX_ALIAS

struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
}

static SLOT: Slot = Slot { value: 0 }

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var pending = Pending {
        tasks: [go worker(11), go worker(17)],
    }
    let alias = pending.tasks
    if INDEX_ALIAS.value == 0 {
        let first = alias[INDEX_ALIAS.value].join()
        pending.tasks[0] = go worker(first + 7)
    }
    let second = alias[0].join()
    let tail = pending.tasks[1].join()
    return second + tail
}
