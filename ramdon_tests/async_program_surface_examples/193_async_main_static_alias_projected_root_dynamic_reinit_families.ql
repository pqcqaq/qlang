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
    var direct_pending = Pending {
        tasks: [go worker(6), go worker(9)],
    }
    let direct_alias = direct_pending.tasks
    let direct_first = direct_alias[INDEX_ALIAS.value].join()
    direct_pending.tasks[0] = go worker(direct_first + 2)
    let direct_second = direct_alias[INDEX_ALIAS.value].join()
    let direct_tail = direct_pending.tasks[1].join()

    var guarded_pending = Pending {
        tasks: [go worker(8), go worker(13)],
    }
    let guarded_alias = guarded_pending.tasks
    if INDEX_ALIAS.value == 0 {
        let guarded_first = guarded_alias[INDEX_ALIAS.value].join()
        guarded_pending.tasks[0] = go worker(guarded_first + 4)
    }
    let guarded_second = guarded_alias[0].join()
    let guarded_tail = guarded_pending.tasks[1].join()

    return direct_second + direct_tail + guarded_second + guarded_tail
}
